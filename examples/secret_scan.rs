use second_brain::secrets::validate_no_secrets;
use std::path::Path;

fn main() {
    let dir_arg = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "./examples/sample_notes".to_string());
    let root = Path::new(&dir_arg);
    let mut files = Vec::new();
    collect_md(root, &mut files);
    files.sort();

    let mut flagged = 0usize;
    for path in &files {
        let rel = path.strip_prefix(root).unwrap_or(path);
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim();
        let content = std::fs::read_to_string(path).unwrap_or_default();
        if let Err(reason) = validate_no_secrets(title, &[], &content) {
            flagged += 1;
            println!("FLAGGED: {} ({})", rel.display(), reason);
        }
    }
    println!("TOTAL_SCANNED={} TOTAL_FLAGGED={}", files.len(), flagged);
}

fn collect_md(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_md(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("md") {
                out.push(p);
            }
        }
    }
}
