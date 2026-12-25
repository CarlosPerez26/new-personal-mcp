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
    pub primary_role: String,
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
    #[serde(skip_serializing)]
    pub omitted_by_limit: usize,
    #[serde(skip_serializing)]
    pub max_files_limit: usize,
}

pub fn primary_role_for(rel: &str) -> &'static str {
    let lower = rel.to_lowercase();
    let file_name = Path::new(&lower)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if matches!(
        file_name,
        "cargo.toml"
            | "package.json"
            | "pyproject.toml"
            | "go.mod"
            | "dockerfile"
            | "requirements.txt"
            | "pom.xml"
            | "build.gradle"
            | "makefile"
    ) {
        "manifest"
    } else if file_name == "tsconfig.json"
        || (file_name.starts_with("tsconfig.") && file_name.ends_with(".json"))
        || file_name.starts_with("vite.config.")
        || file_name.starts_with("svelte.config.")
        || file_name.starts_with("tailwind.config.")
        || file_name.starts_with("postcss.config.")
        || file_name.starts_with(".eslintrc")
        || file_name.starts_with("eslint.config.")
        || file_name.starts_with(".prettierrc")
        || file_name.starts_with("prettier.config.")
        || matches!(file_name, "biome.json" | "rustfmt.toml" | "clippy.toml")
    {
        "config"
    } else if lower.ends_with(".db") || lower.ends_with(".sqlite") || lower.ends_with(".sqlite3") {
        "persistence_artifact"
    } else if matches!(
        file_name,
        "index.html"
            | "main.rs"
            | "lib.rs"
            | "index.ts"
            | "index.js"
            | "main.ts"
            | "main.js"
            | "app.py"
            | "main.py"
            | "main.go"
    ) {
        "entry_point"
    } else {
        "source"
    }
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
    let mut omitted_by_limit = 0usize;
    let mut unresolved = Vec::new();

    let policy = crate::profile::ScopePolicy::from_profile(profile);

    let walker = WalkDir::new(repo_root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !policy.should_prune_dir(repo_root, e));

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

        if policy.should_omit_file(&rel, crate::profile::ScanOperation::Panoramic) {
            omitted_entries += 1;
            continue;
        }

        // Skip generated twin .md files during source scan
        if rel.ends_with(".md") {
            let base = rel.trim_end_matches(".md");
            if repo_root.join(base).exists() {
                omitted_entries += 1;
                continue;
            }
        }

        let hint = role_hint_for(&rel);
        let primary_role = primary_role_for(&rel);
        if hint == "test" {
            test_files.push(rel.clone());
            if !include_tests {
                omitted_entries += 1;
                continue;
            }
        }
        if primary_role == "entry_point" {
            entry_points.push(rel.clone());
        }

        if files.len() >= max_files {
            omitted_entries += 1;
            omitted_by_limit += 1;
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
            primary_role: primary_role.to_string(),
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
        omitted_by_limit,
        max_files_limit: max_files,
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
    let policy = crate::profile::ScopePolicy::from_profile(profile);
    let mut files: Vec<String> = seed_files
        .iter()
        .filter(|sf| !policy.should_omit_file(sf, crate::profile::ScanOperation::AstIndex))
        .cloned()
        .collect();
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
        .filter_entry(|e| !policy.should_prune_dir(repo_root, e));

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
        if policy.should_omit_file(&rel, crate::profile::ScanOperation::AstIndex) {
            continue;
        }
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

#[derive(Debug, Clone, Serialize)]
pub struct SystemSurfaceArtifact {
    pub path: String,
    pub primary_role: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSurfaceObservation {
    pub kind: String,
    pub file_path: String,
    pub line: usize,
    pub symbol_or_value: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSurfaceReport {
    pub complete: bool,
    pub truncated: bool,
    pub omitted_files: usize,
    pub truncation_warning: Option<String>,
    pub artifacts: Vec<SystemSurfaceArtifact>,
    pub observations: Vec<SystemSurfaceObservation>,
}

fn extract_ident_after<'a>(s: &'a str, marker: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let trimmed = after.trim_start();
        let ident = if trimmed.starts_with('"') || trimmed.starts_with('\'') || trimmed.starts_with('[') {
            let inner = trimmed
                .trim_start_matches('[')
                .trim_start_matches('"')
                .trim_start_matches('\'');
            let end = inner
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(inner.len());
            &inner[..end]
        } else {
            let end = trimmed
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(trimmed.len());
            &trimmed[..end]
        };
        if !ident.is_empty() {
            out.push(ident);
        }
        rest = after;
    }
    out
}

fn extract_quoted_path_in_line(line: &str) -> Option<String> {
    for quote in ['\'', '"'] {
        let mut rest = line;
        while let Some(start) = rest.find(quote) {
            let after = &rest[start + 1..];
            if let Some(end) = after.find(quote) {
                let candidate = &after[..end];
                if candidate.starts_with('/') {
                    return Some(candidate.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    None
}

fn find_line_for_key(content: &str, key: &str) -> usize {
    let quoted = format!("\"{}\"", key);
    for (idx, line) in content.lines().enumerate() {
        if line.contains(&quoted) || line.trim_start().starts_with(key) {
            return idx + 1;
        }
    }
    1
}

pub fn extract_system_surface(repo_root: &Path, report: &PanoramicReport) -> SystemSurfaceReport {
    let artifacts: Vec<SystemSurfaceArtifact> = report
        .files
        .iter()
        .map(|f| SystemSurfaceArtifact {
            path: f.path.clone(),
            primary_role: f.primary_role.clone(),
            sha256: f.sha256.clone(),
            bytes: f.bytes,
        })
        .collect();

    let mut observations = Vec::new();

    for f in &report.files {
        let full = repo_root.join(&f.path);
        let Ok(content) = std::fs::read_to_string(&full) else {
            continue;
        };

        // 1. runtime_dependency from manifests
        let file_name = Path::new(&f.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if file_name == "package.json" {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                for section in ["dependencies", "devDependencies"] {
                    if let Some(obj) = val.get(section).and_then(|v| v.as_object()) {
                        for (dep, ver) in obj {
                            let ver_str = ver.as_str().unwrap_or("");
                            observations.push(SystemSurfaceObservation {
                                kind: "runtime_dependency".into(),
                                file_path: f.path.clone(),
                                line: find_line_for_key(&content, dep),
                                symbol_or_value: dep.clone(),
                                detail: format!("{} ({})", ver_str, section),
                            });
                        }
                    }
                }
            }
        } else if file_name == "Cargo.toml" {
            let mut in_deps = false;
            let mut dep_section = "";
            for (idx, line) in content.lines().enumerate() {
                let t = line.trim();
                if t.starts_with('[') {
                    in_deps = t == "[dependencies]" || t == "[dev-dependencies]";
                    dep_section = t.trim_matches(|c| c == '[' || c == ']');
                    continue;
                }
                if in_deps && !t.is_empty() && !t.starts_with('#') {
                    if let Some((k, v)) = t.split_once('=') {
                        observations.push(SystemSurfaceObservation {
                            kind: "runtime_dependency".into(),
                            file_path: f.path.clone(),
                            line: idx + 1,
                            symbol_or_value: k.trim().to_string(),
                            detail: format!("{} ({})", v.trim(), dep_section),
                        });
                    }
                }
            }
        } else if file_name == "go.mod" {
            let mut in_req = false;
            for (idx, line) in content.lines().enumerate() {
                let t = line.trim();
                if t.starts_with("require (") {
                    in_req = true;
                    continue;
                }
                if in_req && t == ")" {
                    in_req = false;
                    continue;
                }
                if in_req || t.starts_with("require ") {
                    let clean = t.trim_start_matches("require ").trim();
                    let parts: Vec<&str> = clean.split_whitespace().collect();
                    if parts.len() >= 2 {
                        observations.push(SystemSurfaceObservation {
                            kind: "runtime_dependency".into(),
                            file_path: f.path.clone(),
                            line: idx + 1,
                            symbol_or_value: parts[0].to_string(),
                            detail: parts[1].to_string(),
                        });
                    }
                }
            }
        }

        if f.primary_role == "persistence_artifact"
            || f.primary_role == "manifest"
            || f.primary_role == "config"
        {
            continue;
        }

        // 2. Line-by-line surface observations for source / entry_point files
        for (idx, line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
                continue;
            }

            // env_var
            for marker in [
                "process.env.",
                "process.env[",
                "import.meta.env.",
                "std::env::var(",
                "std::env::var_os(",
                "env!(",
                "option_env!(",
                "os.Getenv(",
                "os.LookupEnv(",
                "os.getenv(",
                "os.environ.get(",
            ] {
                for ident in extract_ident_after(line, marker) {
                    observations.push(SystemSurfaceObservation {
                        kind: "env_var".into(),
                        file_path: f.path.clone(),
                        line: line_no,
                        symbol_or_value: ident.to_string(),
                        detail: trimmed.to_string(),
                    });
                }
            }

            // http_endpoint
            let is_http_route = line.contains(".get(")
                || line.contains(".post(")
                || line.contains(".put(")
                || line.contains(".delete(")
                || line.contains(".patch(")
                || line.contains(".route(")
                || line.contains("req.url")
                || line.contains("url.pathname")
                || line.contains("http.HandleFunc(");
            if is_http_route {
                if let Some(route_path) = extract_quoted_path_in_line(line) {
                    observations.push(SystemSurfaceObservation {
                        kind: "http_endpoint".into(),
                        file_path: f.path.clone(),
                        line: line_no,
                        symbol_or_value: route_path,
                        detail: trimmed.to_string(),
                    });
                }
            }

            // persistence_target
            for p_marker in [
                "DatabaseSync(",
                "SqliteConnection::open(",
                "Connection::open(",
                "sqlite3.connect(",
                "sql.Open(",
            ] {
                if line.contains(p_marker) {
                    observations.push(SystemSurfaceObservation {
                        kind: "persistence_target".into(),
                        file_path: f.path.clone(),
                        line: line_no,
                        symbol_or_value: p_marker.trim_end_matches('(').to_string(),
                        detail: trimmed.to_string(),
                    });
                }
            }

            // io_boundary (excluding SQLite persistence drivers)
            for io_marker in [
                "readFileSync(",
                "readFile(",
                "writeFileSync(",
                "writeFile(",
                "std::fs::",
                "fs::read",
                "fs::write",
                "Command::new(",
                "child_process",
                "http.createServer(",
                "Server::http(",
                "fetch(",
                "reqwest::",
            ] {
                if line.contains(io_marker) {
                    observations.push(SystemSurfaceObservation {
                        kind: "io_boundary".into(),
                        file_path: f.path.clone(),
                        line: line_no,
                        symbol_or_value: io_marker.trim_end_matches('(').to_string(),
                        detail: trimmed.to_string(),
                    });
                }
            }
        }
    }

    let truncated = report.omitted_by_limit > 0;
    let truncation_warning = if truncated {
        Some(format!(
            "Inventario de superficie incompleto: se alcanzó max_files ({}) y se omitieron {} archivo(s). No debe interpretarse como enumeración exhaustiva.",
            report.max_files_limit, report.omitted_by_limit
        ))
    } else {
        None
    };

    SystemSurfaceReport {
        complete: !truncated,
        truncated,
        omitted_files: report.omitted_by_limit,
        truncation_warning,
        artifacts,
        observations,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TestGapEntry {
    pub file_path: String,
    pub status: String,
    pub static_links: Vec<String>,
    pub reported_executions: Vec<serde_json::Value>,
    pub artifact_backed_executions: Vec<serde_json::Value>,
    pub unlinked_declared_executions: Vec<serde_json::Value>,
    pub proof_disclaimer: String,
}

fn resolve_relative_ts_import(from_file: &str, spec: &str, known_files: &std::collections::HashSet<String>) -> Option<String> {
    if !spec.starts_with('.') {
        return None;
    }
    let base_dir = Path::new(from_file).parent().unwrap_or_else(|| Path::new(""));
    let joined = base_dir.join(spec);
    let mut parts: Vec<String> = Vec::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(s) => {
                parts.push(s.to_string_lossy().to_string());
            }
            _ => {}
        }
    }
    let norm = parts.join("/");
    let candidates = [
        norm.clone(),
        format!("{}.ts", norm),
        format!("{}.tsx", norm),
        format!("{}.js", norm),
        format!("{}.jsx", norm),
        format!("{}/index.ts", norm),
        format!("{}/index.js", norm),
    ];
    for c in candidates {
        if known_files.contains(&c) {
            return Some(c);
        }
    }
    None
}

/// Extrae especificadores de importación/require en una sola línea (Bloque 3B).
///
/// Alcance soportado:
/// - `import ... from '...'` en una sola línea (incluyendo alias de símbolo: `import { a as b } from './mod'`).
/// - Imports laterales (`import './setup';`).
/// - Llamadas `require('...')` en una sola línea.
///
/// Límites conocidos (fuera de alcance en 3B; no implementa resolución general de módulos):
/// - Imports multilínea (`import {\n  a\n} from './mod'`).
/// - Alias de ruta no relativos (`@/...`, `#...`, `tsconfig.json` `paths`).
/// - `import(...)` dinámicos y reexportaciones `export ... from '...'`.
fn extract_import_specifiers(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if !(t.starts_with("import ") || t.contains("require(")) {
            continue;
        }
        for q in ['\'', '"'] {
            if let Some(s) = t.rfind(q) {
                let before = &t[..s];
                if let Some(start) = before.rfind(q) {
                    let spec = &before[start + 1..];
                    if !spec.is_empty() {
                        out.push(spec.to_string());
                        break;
                    }
                }
            }
        }
    }
    out
}

pub fn compute_test_gaps(
    repo_root: &Path,
    report: &PanoramicReport,
    store: &crate::storage::KnowledgeStore,
) -> Vec<TestGapEntry> {
    use std::collections::{HashMap, HashSet};

    let known_files: HashSet<String> = report.files.iter().map(|f| f.path.clone()).collect();
    let test_set: HashSet<String> = report.test_files.iter().cloned().collect();

    // 1. Static links from test_files -> target modules
    let mut static_links_map: HashMap<String, Vec<String>> = HashMap::new();
    for tf in &report.test_files {
        let full = repo_root.join(tf);
        if let Ok(content) = std::fs::read_to_string(&full) {
            for spec in extract_import_specifiers(&content) {
                if let Some(resolved) = resolve_relative_ts_import(tf, &spec, &known_files) {
                    static_links_map.entry(resolved).or_default().push(tf.clone());
                }
            }
        }
        if let Ok(rep) = crate::blocks::extract_file_blocks(repo_root, tf) {
            for sr in &rep.static_references {
                if let Some((target_file, _)) = sr.to_ref.split_once("::") {
                    if known_files.contains(target_file) && !test_set.contains(target_file) {
                        static_links_map
                            .entry(target_file.to_string())
                            .or_default()
                            .push(tf.clone());
                    }
                }
            }
        }
    }
    for v in static_links_map.values_mut() {
        v.sort();
        v.dedup();
    }

    // 2. verification_evidence_refs from SQLite (logic_specs, failure_modes, state_machines)
    let head_sha = crate::git_util::current_head_sha(repo_root);
    let mut reported_map: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    let mut artifact_map: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    let mut unlinked_declared_map: HashMap<String, Vec<serde_json::Value>> = HashMap::new();

    for table in ["logic_specs", "failure_modes", "state_machines"] {
        let sql = format!(
            "SELECT id, symbol_identity, verification_evidence_refs_json FROM {} WHERE status = 'verified' AND verification_evidence_refs_json IS NOT NULL",
            table
        );
        if let Ok(mut stmt) = store.conn.prepare(&sql) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (spec_id, sym_id, refs_json) in rows.flatten() {
                    let Ok(refs) = serde_json::from_str::<Vec<serde_json::Value>>(&refs_json) else {
                        continue;
                    };
                    let mut target_files: HashSet<String> = HashSet::new();
                    if let Some((fp, _)) = sym_id.split_once("::") {
                        target_files.insert(fp.to_string());
                    }
                    if let Ok(mut se_stmt) = store.conn.prepare(
                        "SELECT DISTINCT e.file_path FROM spec_evidence se JOIN evidence e ON e.id = se.evidence_id WHERE se.spec_id = ?1",
                    ) {
                        if let Ok(se_rows) = se_stmt.query_map(rusqlite::params![spec_id], |r| r.get::<_, String>(0)) {
                            for fp in se_rows.flatten() {
                                target_files.insert(fp);
                            }
                        }
                    }

                    for r in refs {
                        let observed_ok = r["observed_result"].as_str() == Some("passed");
                        let commit_ok = match (&head_sha, r["commit_sha"].as_str()) {
                            (Some(hs), Some(cs)) => cs == hs || (cs.len() >= 7 && hs.starts_with(cs)),
                            (None, Some("no-git")) => true,
                            _ => false,
                        };
                        if !observed_ok || !commit_ok {
                            continue;
                        }
                        let declared_test_file = r["test_file"].as_str().unwrap_or("");
                        let prov_kind = r["provenance_kind"].as_str().unwrap_or("");
                        let art_ok = if prov_kind == "artifact_backed" {
                            match (r["artifact_path"].as_str(), r["artifact_sha256"].as_str()) {
                                (Some(ap), Some(exp)) => {
                                    crate::git_util::resolve_safe_read_path(repo_root, ap)
                                        .and_then(|p| crate::git_util::sha256_file(&p))
                                        .map(|actual| actual.eq_ignore_ascii_case(exp))
                                        .unwrap_or(false)
                                }
                                _ => false,
                            }
                        } else {
                            false
                        };

                        for tf in &target_files {
                            let structural_linked = static_links_map
                                .get(tf)
                                .map(|links| links.iter().any(|l| l == declared_test_file))
                                .unwrap_or(false);

                            if !structural_linked {
                                let mut unlinked_entry = r.clone();
                                if let Some(obj) = unlinked_entry.as_object_mut() {
                                    obj.insert("execution_declared".into(), serde_json::json!(true));
                                    obj.insert("structural_relation_observed".into(), serde_json::json!(false));
                                    obj.insert("semantic_correspondence_verified".into(), serde_json::json!(false));
                                    obj.insert(
                                        "attribution_note".into(),
                                        serde_json::json!("test_file no presenta relación estructural observada con este archivo objetivo; no se atribuye cobertura ni ejecución."),
                                    );
                                }
                                unlinked_declared_map.entry(tf.clone()).or_default().push(unlinked_entry);
                                continue;
                            }

                            match prov_kind {
                                "artifact_backed" if art_ok => {
                                    let mut entry = r.clone();
                                    if let Some(obj) = entry.as_object_mut() {
                                        obj.insert("execution_declared".into(), serde_json::json!(true));
                                        obj.insert("structural_relation_observed".into(), serde_json::json!(true));
                                        obj.insert("artifact_integrity_verified".into(), serde_json::json!(true));
                                        obj.insert("semantic_correspondence_verified".into(), serde_json::json!(false));
                                    }
                                    artifact_map.entry(tf.clone()).or_default().push(entry);
                                }
                                "agent_reported" => {
                                    let mut entry = r.clone();
                                    if let Some(obj) = entry.as_object_mut() {
                                        obj.insert("execution_declared".into(), serde_json::json!(true));
                                        obj.insert("structural_relation_observed".into(), serde_json::json!(true));
                                        obj.insert("semantic_correspondence_verified".into(), serde_json::json!(false));
                                    }
                                    reported_map.entry(tf.clone()).or_default().push(entry);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Explicit untested_confirmed claims
    let mut untested_confirmed_files: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = store.conn.prepare(
        "SELECT DISTINCT e.file_path
         FROM claims c
         JOIN claim_evidence ce ON ce.claim_id = c.id
         JOIN evidence e ON e.id = ce.evidence_id
         WHERE c.dimension = 'untested_confirmed' AND c.status IN ('analyzed', 'verified')",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for fp in rows.flatten() {
                untested_confirmed_files.insert(fp);
            }
        }
    }

    // 4. Assemble TestGapEntry for each non-test source/entry_point file
    let mut gaps = Vec::new();
    for f in &report.files {
        if test_set.contains(&f.path) {
            continue;
        }
        if !matches!(f.primary_role.as_str(), "source" | "entry_point") {
            continue;
        }
        let lower = f.path.to_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".html") {
            continue;
        }

        let static_links = static_links_map.remove(&f.path).unwrap_or_default();
        let reported_executions = reported_map.remove(&f.path).unwrap_or_default();
        let artifact_backed_executions = artifact_map.remove(&f.path).unwrap_or_default();
        let unlinked_declared_executions = unlinked_declared_map.remove(&f.path).unwrap_or_default();

        let (status, disclaimer) = if !artifact_backed_executions.is_empty() {
            (
                "test_execution_artifact_backed",
                "Ejecución declarada con relación estructural observada y artefacto SHA-256 verificado en disco en el commit HEAD vigente; no demuestra cobertura funcional ni correspondencia semántica con el aspecto verificado.",
            )
        } else if !reported_executions.is_empty() {
            (
                "test_execution_reported",
                "Ejecución declarada por el agente con relación estructural observada en el commit HEAD vigente; no es una ejecución observada por el motor ni demuestra cobertura funcional o correspondencia semántica.",
            )
        } else if !static_links.is_empty() {
            (
                "test_link_observed",
                "Vínculo estático observado desde archivo(s) de pruebas; demuestra referencia estructural, no cobertura funcional ni ejecución.",
            )
        } else if untested_confirmed_files.contains(&f.path) {
            (
                "untested_confirmed",
                "Ausencia de pruebas confirmada explícitamente mediante registro o reporte.",
            )
        } else {
            (
                "no_test_evidence_observed",
                "No se detectó enlace estático ni evidencia de ejecución estructuralmente vinculada; esto no demuestra ausencia de pruebas (p. ej. E2E externos).",
            )
        };

        gaps.push(TestGapEntry {
            file_path: f.path.clone(),
            status: status.to_string(),
            static_links,
            reported_executions,
            artifact_backed_executions,
            unlinked_declared_executions,
            proof_disclaimer: disclaimer.to_string(),
        });
    }

    gaps
}


