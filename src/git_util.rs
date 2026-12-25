use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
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

pub fn current_head_sha(repo_path: &Path) -> Option<String> {
    let output = Command::new("git")
        .args(["-c", "safe.directory=*", "rev-parse", "HEAD"])
        .current_dir(repo_path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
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

fn validate_relative_components(rel_path: &str) -> Result<(), String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return Err("Relative path cannot be empty".to_string());
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        return Err(format!("Absolute paths are not allowed: {}", rel_path));
    }
    for comp in p.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Path traversal is not allowed: {}", rel_path));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(())
}

pub fn resolve_safe_read_path(root: &Path, rel_path: &str) -> Result<PathBuf, String> {
    validate_relative_components(rel_path)?;
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Invalid root {}: {}", root.display(), e))?;
    let joined = canon_root.join(rel_path);
    let canon_target = fs::canonicalize(&joined)
        .map_err(|e| format!("File does not exist or cannot be resolved ({}): {}", rel_path, e))?;
    if !canon_target.starts_with(&canon_root) {
        return Err(format!(
            "Security error: '{}' escapes authorized root '{}'",
            rel_path,
            canon_root.display()
        ));
    }
    Ok(canon_target)
}

pub fn resolve_safe_write_path(root: &Path, rel_path: &str) -> Result<PathBuf, String> {
    validate_relative_components(rel_path)?;
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Invalid root {}: {}", root.display(), e))?;
    let joined = canon_root.join(rel_path);

    if let Ok(meta) = fs::symlink_metadata(&joined) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Security error: refusing to write through symlink '{}'",
                rel_path
            ));
        }
        let canon_target = fs::canonicalize(&joined)
            .map_err(|e| format!("Cannot resolve target {}: {}", rel_path, e))?;
        if !canon_target.starts_with(&canon_root) {
            return Err(format!(
                "Security error: '{}' escapes authorized root",
                rel_path
            ));
        }
        return Ok(canon_target);
    }

    let mut ancestor = joined.parent();
    while let Some(dir) = ancestor {
        if dir.exists() {
            let canon_anc = fs::canonicalize(dir)
                .map_err(|e| format!("Cannot resolve parent dir: {}", e))?;
            if !canon_anc.starts_with(&canon_root) {
                return Err(format!(
                    "Security error: parent of '{}' escapes authorized root",
                    rel_path
                ));
            }
            return Ok(joined);
        }
        ancestor = dir.parent();
    }

    Err(format!("No valid ancestor directory for '{}'", rel_path))
}

#[derive(Clone)]
enum GlobTok {
    Star,
    Any,
    Char(char),
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

fn parse_glob_tokens(pat: &str) -> Vec<GlobTok> {
    let chars: Vec<char> = pat.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                toks.push(GlobTok::Star);
                i += 1;
            }
            '?' => {
                toks.push(GlobTok::Any);
                i += 1;
            }
            '[' => {
                if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == ']') {
                    let end = i + 1 + rel_end;
                    let mut inner = &chars[i + 1..end];
                    let negated = if inner.first().is_some_and(|&c| c == '!' || c == '^') {
                        inner = &inner[1..];
                        true
                    } else {
                        false
                    };
                    let mut ranges = Vec::new();
                    let mut j = 0;
                    while j < inner.len() {
                        if j + 2 < inner.len() && inner[j + 1] == '-' {
                            ranges.push((inner[j], inner[j + 2]));
                            j += 3;
                        } else {
                            ranges.push((inner[j], inner[j]));
                            j += 1;
                        }
                    }
                    toks.push(GlobTok::Class { negated, ranges });
                    i = end + 1;
                } else {
                    toks.push(GlobTok::Char('['));
                    i += 1;
                }
            }
            c => {
                toks.push(GlobTok::Char(c));
                i += 1;
            }
        }
    }
    toks
}

fn glob_segment_match(pat: &str, seg: &str) -> bool {
    let p = parse_glob_tokens(pat);
    let s: Vec<char> = seg.chars().collect();
    let mut dp = vec![vec![false; s.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if matches!(p[i - 1], GlobTok::Star) {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=s.len() {
            match &p[i - 1] {
                GlobTok::Star => {
                    dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
                }
                GlobTok::Any => {
                    dp[i][j] = dp[i - 1][j - 1];
                }
                GlobTok::Char(c) => {
                    if *c == s[j - 1] {
                        dp[i][j] = dp[i - 1][j - 1];
                    }
                }
                GlobTok::Class { negated, ranges } => {
                    let ch = s[j - 1];
                    let in_range = ranges.iter().any(|&(lo, hi)| ch >= lo && ch <= hi);
                    if in_range != *negated {
                        dp[i][j] = dp[i - 1][j - 1];
                    }
                }
            }
        }
    }
    dp[p.len()][s.len()]
}

pub fn glob_matches(pattern: &str, rel_path: &str) -> bool {
    let pat_clean = pattern
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string();
    let rel_clean = rel_path
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string();
    let p_segs: Vec<&str> = pat_clean.split('/').filter(|s| !s.is_empty()).collect();
    let r_segs: Vec<&str> = rel_clean.split('/').filter(|s| !s.is_empty()).collect();

    fn match_segs(p: &[&str], r: &[&str]) -> bool {
        if p.is_empty() {
            return r.is_empty();
        }
        if p[0] == "**" {
            return match_segs(&p[1..], r) || (!r.is_empty() && match_segs(p, &r[1..]));
        }
        if r.is_empty() {
            return false;
        }
        glob_segment_match(p[0], r[0]) && match_segs(&p[1..], &r[1..])
    }

    match_segs(&p_segs, &r_segs)
}

pub fn format_utc_rfc3339_micros(ts: jiff::Timestamp) -> String {
    let raw = ts.to_string();
    let no_z = raw.strip_suffix('Z').unwrap_or(&raw);
    let secs = no_z.split('.').next().unwrap_or(no_z);
    let micros = (ts.subsec_nanosecond().max(0)) / 1_000;
    format!("{}.{:06}Z", secs, micros)
}

pub fn now_utc_rfc3339() -> String {
    format_utc_rfc3339_micros(jiff::Timestamp::now())
}

pub fn validate_rfc3339_timestamp(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Timestamp RFC 3339 no puede estar vacío".to_string());
    }
    trimmed
        .parse::<jiff::Timestamp>()
        .map(|_| trimmed.to_string())
        .map_err(|e| format!("Timestamp RFC 3339 inválido '{}': {}", trimmed, e))
}

#[cfg(test)]
mod timestamp_tests {
    use super::*;

    #[test]
    fn fixed_micros_preserves_zero_fraction_and_lexicographic_order() {
        let exact_sec: jiff::Timestamp = "2026-12-25T18:00:00Z".parse().unwrap();
        let later_same_sec: jiff::Timestamp = "2026-12-25T18:00:00.999999Z".parse().unwrap();
        let s1 = format_utc_rfc3339_micros(exact_sec);
        let s2 = format_utc_rfc3339_micros(later_same_sec);
        assert_eq!(s1, "2026-12-25T18:00:00.000000Z");
        assert_eq!(s2, "2026-12-25T18:00:00.999999Z");
        assert!(s1 < s2, "fixed 6-digit UTC must sort lexicographically");
    }
}

