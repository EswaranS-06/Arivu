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
    sum % 10 == 0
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
        if rule.pattern.is_match(text) {
            return Some(rule.label);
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
