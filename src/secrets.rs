use regex::Regex;
use std::sync::LazyLock;

struct SecretRule {
    label: &'static str,
    pattern: Regex,
}

static RULES: LazyLock<Vec<SecretRule>> = LazyLock::new(|| {
    vec![
        SecretRule {
            label: "password assignment",
            pattern: Regex::new(r"(?i)\b(password|passwd|passphrase)\s*[:=]\s*\S+").unwrap(),
        },
        SecretRule {
            label: "secret or API key assignment",
            pattern: Regex::new(r"(?i)\b(api[_-]?key|secret[_-]?key|client[_-]?secret|access[_-]?token|auth[_-]?token|private[_-]?key)\s*[:=]\s*\S{6,}").unwrap(),
        },
        SecretRule {
            label: "OpenAI/Anthropic/GitHub/AWS/Google/Slack token",
            pattern: Regex::new(r"\b(sk-[A-Za-z0-9_-]{20,}|sk-ant-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}|xox[baprs]-[0-9A-Za-z-]{10,})\b").unwrap(),
        },
        SecretRule {
            label: "PEM private key block",
            pattern: Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----").unwrap(),
        },
        SecretRule {
            label: "JWT token",
            pattern: Regex::new(r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b").unwrap(),
        },
        SecretRule {
            label: "Bearer token",
            pattern: Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._-]{16,}").unwrap(),
        },
        SecretRule {
            label: "US SSN",
            pattern: Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").unwrap(),
        },
        SecretRule {
            label: "Indian PAN",
            pattern: Regex::new(r"\b[A-Z]{5}\d{4}[A-Z]\b").unwrap(),
        },
        SecretRule {
            label: "Aadhaar-like 12-digit ID",
            pattern: Regex::new(r"\b\d{4}[\s-]\d{4}[\s-]\d{4}\b").unwrap(),
        },
        SecretRule {
            label: "labeled national ID or passport",
            pattern: Regex::new(r"(?i)\b(ssn|national[_ ]id|passport(\s+no|\s+number)?)\s*[:=#]\s*[A-Z0-9-]{6,}").unwrap(),
        },
    ]
});

static CARD_CANDIDATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:\d[ -]*?){13,19}\b").unwrap());

fn passes_luhn(digits: &str) -> bool {
    let nums: Vec<u32> = digits.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&nums.len()) {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for &d in nums.iter().rev() {
        let mut val = d;
        if double {
            val *= 2;
            if val > 9 {
                val -= 9;
            }
        }
        sum += val;
        double = !double;
    }
    sum.is_multiple_of(10)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretFinding {
    pub line: usize,
    pub rule: &'static str,
}

pub fn find_secrets_with_lines(text: &str) -> Vec<SecretFinding> {
    let mut findings = Vec::new();
    let line_of =
        |offset: usize| -> usize { text[..offset].bytes().filter(|&b| b == b'\n').count() + 1 };
    for rule in RULES.iter() {
        for m in rule.pattern.find_iter(text) {
            findings.push(SecretFinding {
                line: line_of(m.start()),
                rule: rule.label,
            });
        }
    }
    for m in CARD_CANDIDATE.find_iter(text) {
        let digits: String = m.as_str().chars().filter(|c| c.is_ascii_digit()).collect();
        if passes_luhn(&digits) {
            findings.push(SecretFinding {
                line: line_of(m.start()),
                rule: "payment card number",
            });
        }
    }
    findings.sort_by_key(|f| (f.line, f.rule));
    findings.dedup();
    findings
}

pub fn check_text_for_secrets(text: &str) -> Option<&'static str> {
    for rule in RULES.iter() {
        for m in rule.pattern.find_iter(text) {
            if !m.as_str().contains("[MASKED:") {
                return Some(rule.label);
            }
        }
    }
    for m in CARD_CANDIDATE.find_iter(text) {
        let digits: String = m.as_str().chars().filter(|c| c.is_ascii_digit()).collect();
        if passes_luhn(&digits) {
            return Some("payment card number");
        }
    }
    None
}

pub fn validate_no_secrets(title: &str, tags: &[String], markdown: &str) -> Result<(), String> {
    if let Some(kind) = check_text_for_secrets(title) {
        return Err(format!("Rejected: title appears to contain a {kind}"));
    }
    for tag in tags {
        if let Some(kind) = check_text_for_secrets(tag) {
            return Err(format!("Rejected: tag appears to contain a {kind}"));
        }
    }
    if let Some(kind) = check_text_for_secrets(markdown) {
        return Err(format!("Rejected: content appears to contain a {kind}"));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaskResult {
    pub text: String,
    pub masked_count: usize,
    pub masked_types: Vec<String>,
}

static PEM_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
        .unwrap()
});
static PASS_ASSIGN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(password|passwd|passphrase)(\s*[:=]\s*)(\S+)").unwrap());
static KEY_ASSIGN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(api[_-]?key|secret[_-]?key|client[_-]?secret|access[_-]?token|auth[_-]?token|private[_-]?key)(\s*[:=]\s*)(\S{6,})").unwrap()
});
static PROVIDER_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(sk-[A-Za-z0-9_-]{20,}|sk-ant-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}|xox[baprs]-[0-9A-Za-z-]{10,})\b").unwrap()
});
static JWT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b").unwrap()
});
static BEARER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\bBearer\s+)([A-Za-z0-9._-]{16,})").unwrap());
static SSN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").unwrap());
static PAN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z]{5}\d{4}[A-Z]\b").unwrap());
static AADHAAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d{4}[\s-]\d{4}[\s-]\d{4}\b").unwrap());
static LABELED_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(ssn|national[_ ]id|passport(?:\s+no|\s+number)?)(\s*[:=#]\s*)([A-Z0-9-]{6,})",
    )
    .unwrap()
});

pub fn mask_secrets(text: &str) -> Result<MaskResult, String> {
    let mut out = text.to_string();
    let mut count = 0usize;
    let mut types: Vec<String> = Vec::new();
    let mut record = |kind: &str, n: usize| {
        if n > 0 {
            count += n;
            if !types.iter().any(|t| t == kind) {
                types.push(kind.to_string());
            }
        }
    };

    // 1. PEM private key blocks (whole block)
    let pem_hits = PEM_BLOCK_RE.find_iter(&out).count();
    if pem_hits > 0 {
        out = PEM_BLOCK_RE
            .replace_all(&out, "[MASKED:private_key]")
            .into_owned();
        record("private_key", pem_hits);
    }

    // 2. Password assignments (value only)
    let pass_hits = PASS_ASSIGN_RE.find_iter(&out).count();
    if pass_hits > 0 {
        out = PASS_ASSIGN_RE
            .replace_all(&out, "${1}${2}[MASKED:password]")
            .into_owned();
        record("password", pass_hits);
    }

    // 3. Secret / API key assignments (value only)
    let key_hits = KEY_ASSIGN_RE.find_iter(&out).count();
    if key_hits > 0 {
        out = KEY_ASSIGN_RE
            .replace_all(&out, "${1}${2}[MASKED:api_key]")
            .into_owned();
        record("api_key", key_hits);
    }

    // 4. Provider tokens
    let tok_hits = PROVIDER_TOKEN_RE.find_iter(&out).count();
    if tok_hits > 0 {
        out = PROVIDER_TOKEN_RE
            .replace_all(&out, "[MASKED:token]")
            .into_owned();
        record("token", tok_hits);
    }

    // 5. JWT
    let jwt_hits = JWT_RE.find_iter(&out).count();
    if jwt_hits > 0 {
        out = JWT_RE.replace_all(&out, "[MASKED:jwt]").into_owned();
        record("jwt", jwt_hits);
    }

    // 6. Bearer
    let bearer_hits = BEARER_RE.find_iter(&out).count();
    if bearer_hits > 0 {
        out = BEARER_RE
            .replace_all(&out, "${1}[MASKED:bearer]")
            .into_owned();
        record("bearer", bearer_hits);
    }

    // 7. Labeled national ID / passport (value only)
    let lid_hits = LABELED_ID_RE.find_iter(&out).count();
    if lid_hits > 0 {
        out = LABELED_ID_RE
            .replace_all(&out, "${1}${2}[MASKED:national_id]")
            .into_owned();
        record("national_id", lid_hits);
    }

    // 8. SSN, PAN, Aadhaar
    let ssn_hits = SSN_RE.find_iter(&out).count();
    if ssn_hits > 0 {
        out = SSN_RE.replace_all(&out, "[MASKED:ssn]").into_owned();
        record("ssn", ssn_hits);
    }
    let pan_hits = PAN_RE.find_iter(&out).count();
    if pan_hits > 0 {
        out = PAN_RE.replace_all(&out, "[MASKED:pan]").into_owned();
        record("pan", pan_hits);
    }
    let aadhaar_hits = AADHAAR_RE.find_iter(&out).count();
    if aadhaar_hits > 0 {
        out = AADHAAR_RE
            .replace_all(&out, "[MASKED:national_id]")
            .into_owned();
        record("national_id", aadhaar_hits);
    }

    // 9. Luhn payment card numbers
    let mut card_hits = 0usize;
    let mut rebuilt = String::with_capacity(out.len());
    let mut last = 0usize;
    for m in CARD_CANDIDATE.find_iter(&out) {
        let digits: String = m.as_str().chars().filter(|c| c.is_ascii_digit()).collect();
        if passes_luhn(&digits) {
            rebuilt.push_str(&out[last..m.start()]);
            rebuilt.push_str("[MASKED:card]");
            last = m.end();
            card_hits += 1;
        }
    }
    if card_hits > 0 {
        rebuilt.push_str(&out[last..]);
        out = rebuilt;
        record("card", card_hits);
    }

    // Fail closed: re-scan after masking
    if let Some(kind) = check_text_for_secrets(&out) {
        return Err(format!(
            "Rejected: content still appears to contain a {kind} after masking"
        ));
    }

    Ok(MaskResult {
        text: out,
        masked_count: count,
        masked_types: types,
    })
}

#[derive(Clone, Debug)]
pub struct MaskedNote {
    pub title: String,
    pub tags: Vec<String>,
    pub markdown: String,
    pub source: Option<String>,
    pub masked_count: usize,
    pub masked_types: Vec<String>,
}

pub fn mask_and_validate_note(
    title: &str,
    tags: &[String],
    markdown: &str,
    source: Option<&str>,
) -> Result<MaskedNote, String> {
    let mut total_count = 0usize;
    let mut types: Vec<String> = Vec::new();
    let mut merge = |res: MaskResult| -> String {
        total_count += res.masked_count;
        for t in res.masked_types {
            if !types.contains(&t) {
                types.push(t);
            }
        }
        res.text
    };

    let m_title = merge(mask_secrets(title)?);
    let mut m_tags = Vec::with_capacity(tags.len());
    for t in tags {
        m_tags.push(merge(mask_secrets(t)?));
    }
    let m_md = merge(mask_secrets(markdown)?);
    let m_src = match source {
        Some(s) => Some(merge(mask_secrets(s)?)),
        None => None,
    };

    validate_no_secrets(&m_title, &m_tags, &m_md)?;
    if let Some(ref s) = m_src
        && let Some(kind) = check_text_for_secrets(s)
    {
        return Err(format!(
            "Rejected: source still appears to contain a {kind}"
        ));
    }

    Ok(MaskedNote {
        title: m_title,
        tags: m_tags,
        markdown: m_md,
        source: m_src,
        masked_count: total_count,
        masked_types: types,
    })
}
