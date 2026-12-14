use rand::RngCore;
use sha2::{Digest, Sha256};
use std::io::IsTerminal;
use std::path::Path;
use subtle::ConstantTimeEq;

pub fn hash_token_hex(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    let digest = hasher.finalize();
    to_hex(&digest)
}

pub fn generate_token_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    to_hex(&bytes)
}

pub fn load_stored_hash(path: &Path) -> Result<String, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read token hash at {}: {e}", path.display()))?;
    let trimmed = content.trim().to_ascii_lowercase();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Stored token hash is malformed".to_string());
    }
    Ok(trimmed)
}

pub fn verify_bearer(auth_header: Option<&str>, expected_hash_hex: &str) -> bool {
    let Some(raw) = auth_header else {
        return false;
    };
    let Some(token) = raw.strip_prefix("Bearer ").map(str::trim) else {
        return false;
    };
    if token.is_empty() {
        return false;
    }
    let candidate_hash = hash_token_hex(token);
    candidate_hash
        .as_bytes()
        .ct_eq(expected_hash_hex.as_bytes())
        .into()
}

pub fn write_new_token_interactive(path: &Path, force_overwrite: bool) -> Result<(), String> {
    if !std::io::stdout().is_terminal() {
        return Err(
            "Refusing to print app token to a non-interactive terminal. Run this command directly in your terminal."
                .to_string(),
        );
    }
    if path.exists() && !force_overwrite {
        return Err(format!(
            "Token hash already exists at {}. Use `rotate-token` to replace it.",
            path.display()
        ));
    }
    let token = generate_token_hex();
    let hash = hash_token_hex(&token);
    write_hash_file(path, &hash)?;
    println!("APP_TOKEN (shown once — save it now): {token}");
    Ok(())
}

pub fn write_hash_file(path: &Path, hash_hex: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create data dir: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    std::fs::write(path, format!("{hash_hex}\n")).map_err(|e| format!("write token hash: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod token hash: {e}"))?;
    }
    Ok(())
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

pub fn hash_passphrase_argon2(passphrase: &str) -> Result<String, String> {
    use argon2::{
        Argon2,
        password_hash::{PasswordHasher, SaltString},
    };
    if passphrase.trim().is_empty() {
        return Err("Passphrase cannot be empty".to_string());
    }
    let mut salt_bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut salt_bytes);
    let salt =
        SaltString::encode_b64(&salt_bytes).map_err(|e| format!("Argon2id salt error: {e}"))?;
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(passphrase.as_bytes(), &salt)
        .map_err(|e| format!("Argon2id hash error: {e}"))?;
    Ok(hash.to_string())
}

pub fn verify_passphrase_argon2(passphrase: &str, stored_phc: &str) -> bool {
    use argon2::{
        Argon2,
        password_hash::{PasswordHash, PasswordVerifier},
    };
    let Ok(parsed) = PasswordHash::new(stored_phc.trim()) else {
        return false;
    };
    Argon2::default()
        .verify_password(passphrase.as_bytes(), &parsed)
        .is_ok()
}

pub fn load_passphrase_hash(path: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read passphrase hash {}: {e}", path.display()))?;
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return Err(format!("passphrase hash file {} is empty", path.display()));
    }
    Ok(trimmed)
}

pub fn write_passphrase_interactive(
    path: &Path,
    passphrase_opt: Option<&str>,
) -> Result<(), String> {
    let passphrase = if let Some(p) = passphrase_opt {
        p.to_string()
    } else if let Ok(p) = std::env::var("ARIVU_PASSPHRASE") {
        p
    } else {
        eprint!("Enter new Web UI passphrase: ");
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| format!("read passphrase: {e}"))?;
        line.trim_end_matches(&['\r', '\n'][..]).to_string()
    };
    if passphrase.len() < 6 {
        return Err("Passphrase must be at least 6 characters".to_string());
    }
    let phc = hash_passphrase_argon2(&passphrase)?;
    write_hash_file(path, &phc)?;
    eprintln!("Web UI passphrase hash saved to {}", path.display());
    Ok(())
}

pub fn generate_totp_secret_base32() -> String {
    use totp_rs::Secret;
    Secret::generate_secret().to_encoded().to_string()
}

pub fn build_totp(secret_base32: &str, account: &str) -> Result<totp_rs::TOTP, String> {
    use totp_rs::{Algorithm, Secret, TOTP};
    let secret_bytes = Secret::Encoded(secret_base32.trim().to_string())
        .to_bytes()
        .map_err(|e| format!("Invalid TOTP secret: {e}"))?;
    TOTP::new(
        Algorithm::SHA1,
        6,
        1,
        30,
        secret_bytes,
        Some("Arivu".to_string()),
        account.to_string(),
    )
    .map_err(|e| format!("TOTP init error: {e}"))
}

pub fn verify_totp_code(secret_base32: &str, code: &str) -> bool {
    let trimmed = code.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(totp) = build_totp(secret_base32, "arivu") else {
        return false;
    };
    totp.check_current(trimmed).unwrap_or(false)
}

pub fn totp_qr_base64(secret_base32: &str, account: &str) -> Result<String, String> {
    let totp = build_totp(secret_base32, account)?;
    totp.get_qr_base64()
        .map_err(|e| format!("TOTP QR error: {e}"))
}

pub fn write_totp_secret(path: &Path, secret_base32: &str) -> Result<(), String> {
    write_hash_file(path, secret_base32.trim())
}

pub fn load_totp_secret(path: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read TOTP secret {}: {e}", path.display()))?;
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return Err(format!("TOTP secret file {} is empty", path.display()));
    }
    Ok(trimmed)
}

pub fn reset_web_auth(passphrase_path: &Path, totp_path: &Path) -> Result<(), String> {
    for path in [passphrase_path, totp_path] {
        if path.exists() {
            std::fs::remove_file(path)
                .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
            eprintln!("Removed {}", path.display());
        }
    }
    eprintln!("Web UI auth reset. Restart the server to generate a new one-time setup code.");
    Ok(())
}
