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
