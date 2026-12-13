use crate::git_util::sha256_file;
use crate::models::ProjectProfile;
use serde::Serialize;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct ScannedFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub role_hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PanoramicReport {
    pub analyzer: String,
    pub manifests: Vec<String>,
    pub entry_points: Vec<String>,
    pub test_files: Vec<String>,
    pub total_scanned_files: usize,
    pub omitted_entries: usize,
    pub unresolved: Vec<String>,
    pub files: Vec<ScannedFile>,
}

fn should_skip_dir(name: &str, excludes: &[String]) -> bool {
    excludes.iter().any(|ex| ex == name)
}

fn role_hint_for(rel: &str) -> &'static str {
    let lower = rel.to_lowercase();
    if lower.contains("test") || lower.ends_with("_test.rs") || lower.ends_with(".test.ts") || lower.ends_with(".spec.ts") {
        "test"
    } else if lower.ends_with("main.rs")
        || lower.ends_with("lib.rs")
        || lower.ends_with("index.ts")
        || lower.ends_with("index.js")
        || lower.ends_with("app.py")
        || lower.ends_with("main.py")
        || lower.ends_with("main.go")
    {
        "entry_point"
    } else if lower.ends_with(".md") {
        "documentation"
    } else if lower.ends_with("cargo.toml")
        || lower.ends_with("package.json")
        || lower.ends_with("pyproject.toml")
        || lower.ends_with("go.mod")
        || lower.ends_with("dockerfile")
    {
        "manifest"
    } else {
        "source_or_config"
    }
}

pub fn run_panoramic_scan(
    profile: &ProjectProfile,
    max_files: usize,
    include_tests: bool,
) -> Result<PanoramicReport, String> {
    let repo_root = Path::new(&profile.repo_path);
    let mut files = Vec::new();
    let mut entry_points = Vec::new();
    let mut test_files = Vec::new();
    let mut omitted_entries = 0usize;
    let mut unresolved = Vec::new();

    let walker = WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if should_skip_dir(&name, &profile.exclude_globs) {
                return false;
            }
            true
        });

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                unresolved.push(format!("walk_error: {}", err));
                continue;
            }
        };

        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path();
        let rel = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();

        // Skip generated twin .md files during source scan
        if rel.ends_with(".md") {
            let base = rel.trim_end_matches(".md");
            if repo_root.join(base).exists() {
                omitted_entries += 1;
                continue;
            }
        }

        let hint = role_hint_for(&rel);
        if hint == "test" {
            test_files.push(rel.clone());
            if !include_tests {
                omitted_entries += 1;
                continue;
            }
        }
        if hint == "entry_point" {
            entry_points.push(rel.clone());
        }

        if files.len() >= max_files {
            omitted_entries += 1;
            continue;
        }

        let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let hash = match sha256_file(path) {
            Ok(h) => h,
            Err(e) => {
                unresolved.push(format!("hash_error {}: {}", rel, e));
                continue;
            }
        };

        files.push(ScannedFile {
            path: rel,
            bytes,
            sha256: hash,
            role_hint: hint.to_string(),
        });
    }

    Ok(PanoramicReport {
        analyzer: "fs_scanner_v1".to_string(),
        manifests: profile.detected_manifests.clone(),
        entry_points,
        test_files,
        total_scanned_files: files.len(),
        omitted_entries,
        unresolved,
        files,
    })
}

#[derive(Debug, Clone)]
pub struct AstEnumeration {
    pub files: Vec<String>,
    pub omitted_ast: usize,
    pub truncated: bool,
    pub unresolved: Vec<String>,
}

pub fn is_ast_supported_extension(rel_path: &str) -> bool {
    Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "rs" | "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" | "go"
            )
        })
        .unwrap_or(false)
}

pub fn enumerate_ast_candidates(
    profile: &ProjectProfile,
    seed_files: &[String],
    max_ast_files: usize,
) -> Result<AstEnumeration, String> {
    use std::collections::HashSet;

    let repo_root = Path::new(&profile.repo_path);
    let mut files: Vec<String> = seed_files.to_vec();
    files.sort();
    files.dedup();
    let mut omitted_ast = 0usize;
    let mut truncated = false;
    if files.len() > max_ast_files {
        omitted_ast += files.len() - max_ast_files;
        files.truncate(max_ast_files);
        truncated = true;
    }
    let mut seen: HashSet<String> = files.iter().cloned().collect();
    let mut unresolved = Vec::new();

    let walker = WalkDir::new(repo_root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !should_skip_dir(&name, &profile.exclude_globs)
        });

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                unresolved.push(format!("walk_error: {}", err));
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        if !is_ast_supported_extension(&rel) || seen.contains(&rel) {
            continue;
        }
        if files.len() >= max_ast_files {
            truncated = true;
            omitted_ast += 1;
        } else if seen.insert(rel.clone()) {
            files.push(rel);
        }
    }

    Ok(AstEnumeration {
        files,
        omitted_ast,
        truncated,
        unresolved,
    })
}

