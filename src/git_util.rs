use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;

pub fn current_git_ref(repo_path: &Path) -> String {
    let output = Command::new("git")
        .args(["-c", "safe.directory=*", "rev-parse", "--short", "HEAD"])
        .current_dir(repo_path)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.is_empty() {
                "no-git".to_string()
            } else {
                s
            }
        }
        _ => "no-git".to_string(),
    }
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let result = hasher.finalize();
    result.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("Failed to open {}: {}", path.display(), e))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    Ok(sha256_bytes(&buf))
}

pub fn sha256_line_range(path: &Path, start: u64, end: u64) -> Result<String, String> {
    let content = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() || start == 0 || start > end {
        return Ok(sha256_bytes(content.as_bytes()));
    }
    let s_idx = (start as usize).saturating_sub(1).min(lines.len());
    let e_idx = (end as usize).min(lines.len());
    let slice = lines[s_idx..e_idx].join("\n");
    Ok(sha256_bytes(slice.as_bytes()))
}

pub fn ensure_line_in_file(path: &Path, line: &str) -> Result<bool, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create dir {}: {}", parent.display(), e))?;
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    if existing.lines().any(|l| l.trim() == line.trim()) {
        return Ok(false);
    }
    let mut new_content = existing;
    if !new_content.is_empty() && !new_content.ends_with('\n') {
        new_content.push('\n');
    }
    new_content.push_str(line);
    new_content.push('\n');
    fs::write(path, new_content)
        .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(true)
}
