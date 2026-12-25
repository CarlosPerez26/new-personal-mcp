use crate::engine::extract_file_blocks_cached;
use crate::git_util::{current_git_ref, sha256_bytes};
use crate::models::{NextStep, ToolEnvelope};
use crate::profile::load_profile_for_repo;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct UsageSite {
    pub file_path: String,
    pub line: usize,
    pub import_ref: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChecksumDetail {
    pub artifact: String,
    pub checksum: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyEntry {
    pub ecosystem: String,
    pub name: String,
    pub declared_requirement: Option<String>,
    pub checksum_observed: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checksum_details: Vec<ChecksumDetail>,
    pub resolved_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_line: Option<usize>,
    pub dependency_kind: String,
    pub source_file: String,
    pub line_start: usize,
    pub line_end: usize,
    pub file_sha256: String,
    pub lockfile_inventory_status: String,
    pub usage_reachability_status: String,
    pub usage_sites: Vec<UsageSite>,
    pub dependency_edges: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub directives: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManifestUnitReport {
    pub unit_dir: String,
    pub ecosystem: String,
    pub manifest_file: Option<String>,
    pub lockfiles_detected: Vec<String>,
    pub lockfile_inventory_status: String,
    pub unsupported_lockfiles_detected: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyInventoryReport {
    pub lockfile_inventory_status: String,
    pub manifest_units: Vec<ManifestUnitReport>,
    pub unsupported_lockfiles_detected: Vec<String>,
    pub dependencies: Vec<DependencyEntry>,
}

struct CollectedImports {
    rust_imports: HashMap<String, Vec<UsageSite>>,
    npm_imports: HashMap<String, Vec<UsageSite>>,
    go_imports: Vec<(String, UsageSite)>,
    extraction_errors: HashMap<String, Vec<String>>,
    walk_warnings: BTreeSet<String>,
}

fn reachability_for_direct(
    sites: &[UsageSite],
    ecosystem: &str,
    imports: &CollectedImports,
) -> &'static str {
    if !sites.is_empty() {
        "direct_import_observed"
    } else if imports
        .extraction_errors
        .get(ecosystem)
        .is_some_and(|errs| !errs.is_empty())
    {
        "unknown"
    } else {
        "no_static_import_observed"
    }
}

fn normalize_rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn find_key_line(text: &str, key: &str) -> usize {
    let quoted = format!("\"{}\"", key);
    for (idx, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.contains(&quoted) || t.starts_with(&format!("{} ", key)) || t.starts_with(&format!("{}=", key)) {
            return idx + 1;
        }
    }
    1
}

fn normalize_npm_import(spec: &str) -> Option<String> {
    let s = spec.trim();
    if s.is_empty() || s.starts_with('.') || s.starts_with('/') || s.starts_with("node:") {
        return None;
    }
    if let Some(rest) = s.strip_prefix('@') {
        let mut parts = rest.splitn(3, '/');
        let scope = parts.next()?;
        let pkg = parts.next()?;
        Some(format!("@{}/{}", scope, pkg))
    } else {
        let pkg = s.split('/').next()?;
        Some(pkg.to_string())
    }
}

fn normalize_rust_import_root(spec: &str) -> Option<String> {
    let s = spec.trim();
    if s.is_empty() {
        return None;
    }
    let root = s.split("::").next().unwrap_or(s).trim();
    if root.is_empty() || matches!(root, "crate" | "self" | "super" | "std" | "core" | "alloc") {
        return None;
    }
    Some(root.to_string())
}

fn collect_source_imports(repo_root: &Path) -> CollectedImports {
    let mut rust_imports: HashMap<String, Vec<UsageSite>> = HashMap::new();
    let mut npm_imports: HashMap<String, Vec<UsageSite>> = HashMap::new();
    let mut go_imports: Vec<(String, UsageSite)> = Vec::new();
    let mut extraction_errors: HashMap<String, Vec<String>> = HashMap::new();
    let mut walk_warnings: BTreeSet<String> = BTreeSet::new();

    for res in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                ".git" | ".personal-mcp" | "node_modules" | "target" | "dist" | "build"
            )
        })
    {
        let entry = match res {
            Ok(e) => e,
            Err(err) => {
                let p = err
                    .path()
                    .map(|p| normalize_rel(repo_root, p))
                    .unwrap_or_else(|| "<unknown>".to_string());
                walk_warnings.insert(format!("Error de recorrido en '{}': {}", p, err));
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = normalize_rel(repo_root, entry.path());
        let ext = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let eco = match ext.as_str() {
            "rs" => "crates.io",
            "go" => "Go",
            "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => "npm",
            _ => continue,
        };
        match extract_file_blocks_cached(repo_root, &rel) {
            Ok(rep) => {
                if matches!(
                    rep.reference_extraction_status.as_str(),
                    "not_supported_for_references" | "partial_with_unresolved"
                ) {
                    let msg = format!(
                        "Extracción AST incompleta en '{}' ({})",
                        rel, rep.reference_extraction_status
                    );
                    extraction_errors.entry(eco.to_string()).or_default().push(msg);
                }
                for sr in &rep.static_references {
                    if sr.semantic_type != "imports" {
                        continue;
                    }
                    let site = UsageSite {
                        file_path: rel.clone(),
                        line: sr.line,
                        import_ref: sr.to_ref.clone(),
                    };
                    if ext == "rs" {
                        if let Some(root) = normalize_rust_import_root(&sr.to_ref) {
                            rust_imports.entry(root).or_default().push(site);
                        }
                    } else if ext == "go" {
                        go_imports.push((sr.to_ref.clone(), site));
                    } else if let Some(pkg) = normalize_npm_import(&sr.to_ref) {
                        npm_imports.entry(pkg).or_default().push(site);
                    }
                }
            }
            Err(e) => {
                let msg = format!("Error de extracción AST en '{}': {}", rel, e);
                walk_warnings.insert(msg.clone());
                extraction_errors.entry(eco.to_string()).or_default().push(msg);
            }
        }
    }

    CollectedImports {
        rust_imports,
        npm_imports,
        go_imports,
        extraction_errors,
        walk_warnings,
    }
}

#[derive(Clone, Default)]
struct CargoDepSpec {
    declared_req: Option<String>,
    kind: String,
    import_names: BTreeSet<String>,
    local_path: Option<String>,
    base_dir: PathBuf,
    manifest_file: String,
    manifest_sha256: String,
    line: usize,
}

#[derive(Default)]
struct CargoManifestData {
    package_name: Option<String>,
    package_version: Option<String>,
    lib_name: Option<String>,
    workspace_members: Vec<String>,
    workspace_excludes: Vec<String>,
    workspace_package_version: Option<String>,
    workspace_deps: HashMap<String, (Option<String>, Option<String>, Option<String>)>,
    deps: BTreeMap<String, Vec<CargoDepSpec>>,
    has_target_deps: bool,
    is_workspace_root: bool,
}

fn parse_cargo_dep_table(
    tbl: &toml::map::Map<String, toml::Value>,
    kind: &str,
    ws_deps: &HashMap<String, (Option<String>, Option<String>, Option<String>)>,
    raw_text: &str,
    base_dir: &Path,
    manifest_file: &str,
    manifest_sha256: &str,
    out: &mut BTreeMap<String, Vec<CargoDepSpec>>,
) {
    for (key, val) in tbl {
        let line = find_key_line(raw_text, key);
        match val {
            toml::Value::String(ver) => {
                let mut import_names = BTreeSet::new();
                import_names.insert(key.replace('-', "_"));
                out.entry(key.clone()).or_default().push(CargoDepSpec {
                    declared_req: Some(ver.clone()),
                    kind: kind.to_string(),
                    import_names,
                    local_path: None,
                    base_dir: base_dir.to_path_buf(),
                    manifest_file: manifest_file.to_string(),
                    manifest_sha256: manifest_sha256.to_string(),
                    line,
                });
            }
            toml::Value::Table(t) => {
                let is_ws = t.get("workspace").and_then(|v| v.as_bool()).unwrap_or(false);
                let ws_info = if is_ws { ws_deps.get(key) } else { None };
                let real_pkg = t
                    .get("package")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| ws_info.and_then(|w| w.1.clone()))
                    .unwrap_or_else(|| key.clone());
                let req = t
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| ws_info.and_then(|w| w.0.clone()));
                let local_path = t
                    .get("path")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| ws_info.and_then(|w| w.2.clone()));

                let mut import_names = BTreeSet::new();
                if t.contains_key("package") || ws_info.and_then(|w| w.1.as_ref()).is_some() {
                    import_names.insert(key.replace('-', "_"));
                    import_names.insert(key.clone());
                } else {
                    import_names.insert(real_pkg.replace('-', "_"));
                }

                out.entry(real_pkg.clone()).or_default().push(CargoDepSpec {
                    declared_req: req,
                    kind: kind.to_string(),
                    import_names,
                    local_path,
                    base_dir: base_dir.to_path_buf(),
                    manifest_file: manifest_file.to_string(),
                    manifest_sha256: manifest_sha256.to_string(),
                    line,
                });
            }
            _ => {}
        }
    }
}

fn parse_cargo_toml(
    content: &str,
    base_dir: &Path,
    manifest_file: &str,
    manifest_sha256: &str,
    inherited_ws_deps: Option<&HashMap<String, (Option<String>, Option<String>, Option<String>)>>,
    inherited_ws_pkg_version: Option<&str>,
) -> Result<CargoManifestData, String> {
    let val: toml::Value =
        toml::from_str(content).map_err(|e| format!("TOML inválido en Cargo.toml: {}", e))?;
    let root = val
        .as_table()
        .ok_or_else(|| "Cargo.toml no es una tabla TOML válida".to_string())?;

    let mut data = CargoManifestData::default();
    if let Some(ws) = root.get("workspace").and_then(|v| v.as_table()) {
        data.is_workspace_root = true;
        if let Some(members) = ws.get("members").and_then(|v| v.as_array()) {
            for m in members {
                if let Some(ms) = m.as_str() {
                    data.workspace_members.push(ms.to_string());
                }
            }
        }
        if let Some(excludes) = ws.get("exclude").and_then(|v| v.as_array()) {
            for e in excludes {
                if let Some(es) = e.as_str() {
                    data.workspace_excludes.push(es.to_string());
                }
            }
        }
        if let Some(ws_pkg) = ws.get("package").and_then(|v| v.as_table()) {
            data.workspace_package_version = ws_pkg
                .get("version")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
        if let Some(wdeps) = ws.get("dependencies").and_then(|v| v.as_table()) {
            for (k, v) in wdeps {
                match v {
                    toml::Value::String(ver) => {
                        data.workspace_deps.insert(k.clone(), (Some(ver.clone()), None, None));
                    }
                    toml::Value::Table(t) => {
                        let ver = t.get("version").and_then(|x| x.as_str()).map(|s| s.to_string());
                        let pkg = t.get("package").and_then(|x| x.as_str()).map(|s| s.to_string());
                        let lp = t.get("path").and_then(|x| x.as_str()).map(|s| s.to_string());
                        data.workspace_deps.insert(k.clone(), (ver, pkg, lp));
                    }
                    _ => {}
                }
            }
        }
    }

    let ws_pkg_ver = inherited_ws_pkg_version.or(data.workspace_package_version.as_deref());
    if let Some(pkg) = root.get("package").and_then(|v| v.as_table()) {
        data.package_name = pkg.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
        data.package_version = match pkg.get("version") {
            Some(toml::Value::String(s)) => Some(s.clone()),
            Some(toml::Value::Table(t))
                if t.get("workspace").and_then(|v| v.as_bool()) == Some(true) =>
            {
                ws_pkg_ver.map(|s| s.to_string())
            }
            _ => None,
        };
    }
    if let Some(lib) = root.get("lib").and_then(|v| v.as_table()) {
        data.lib_name = lib.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
    }

    if let Some(target_tbl) = root.get("target").and_then(|v| v.as_table()) {
        if !target_tbl.is_empty() {
            data.has_target_deps = true;
        }
    }

    let ws_ref = inherited_ws_deps.unwrap_or(&data.workspace_deps);
    if let Some(t) = root.get("dependencies").and_then(|v| v.as_table()) {
        parse_cargo_dep_table(
            t,
            "direct",
            ws_ref,
            content,
            base_dir,
            manifest_file,
            manifest_sha256,
            &mut data.deps,
        );
    }
    if let Some(t) = root.get("dev-dependencies").and_then(|v| v.as_table()) {
        parse_cargo_dep_table(
            t,
            "dev",
            ws_ref,
            content,
            base_dir,
            manifest_file,
            manifest_sha256,
            &mut data.deps,
        );
    }
    if let Some(t) = root.get("build-dependencies").and_then(|v| v.as_table()) {
        parse_cargo_dep_table(
            t,
            "build",
            ws_ref,
            content,
            base_dir,
            manifest_file,
            manifest_sha256,
            &mut data.deps,
        );
    }

    Ok(data)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct CargoPkgId {
    name: String,
    version: String,
    source: Option<String>,
}

struct CargoLockPkg {
    id: CargoPkgId,
    checksum: Option<String>,
    dep_specs: Vec<String>,
    line_start: usize,
    line_end: usize,
}

fn parse_cargo_lock(content: &str) -> Result<Vec<CargoLockPkg>, String> {
    if content.trim().is_empty() {
        return Err("Cargo.lock está vacío".to_string());
    }
    let val: toml::Value =
        toml::from_str(content).map_err(|e| format!("TOML inválido en Cargo.lock: {}", e))?;
    let root = val
        .as_table()
        .ok_or_else(|| "Cargo.lock no es una tabla TOML válida".to_string())?;
    let pkg_arr = root
        .get("package")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Cargo.lock no contiene entradas [[package]]".to_string())?;

    // Collect [[package]] line ranges in order
    let mut pkg_lines: Vec<(usize, usize)> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        if line.trim() == "[[package]]" {
            starts.push(idx + 1);
        }
    }
    let total_lines = content.lines().count().max(1);
    for (i, &s) in starts.iter().enumerate() {
        let e = starts
            .get(i + 1)
            .map(|ns| ns.saturating_sub(1).max(s))
            .unwrap_or(total_lines);
        pkg_lines.push((s, e));
    }

    let mut pkgs = Vec::with_capacity(pkg_arr.len());
    for (i, pv) in pkg_arr.iter().enumerate() {
        let pt = pv
            .as_table()
            .ok_or_else(|| format!("Entrada [[package]] #{} inválida en Cargo.lock", i))?;
        let name = pt
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Entrada [[package]] #{} sin 'name' en Cargo.lock", i))?
            .to_string();
        let version = pt
            .get("version")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Entrada [[package]] '{}' sin 'version' en Cargo.lock", name))?
            .to_string();
        let source = pt
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let checksum = pt
            .get("checksum")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let mut dep_specs = Vec::new();
        if let Some(deps) = pt.get("dependencies").and_then(|v| v.as_array()) {
            for d in deps {
                if let Some(ds) = d.as_str() {
                    dep_specs.push(ds.to_string());
                }
            }
        }
        let (line_start, line_end) = pkg_lines.get(i).copied().unwrap_or((1, 1));
        pkgs.push(CargoLockPkg {
            id: CargoPkgId {
                name,
                version,
                source,
            },
            checksum,
            dep_specs,
            line_start,
            line_end,
        });
    }
    Ok(pkgs)
}

fn resolve_cargo_dep_spec(spec: &str, all_ids: &[CargoPkgId]) -> Vec<CargoPkgId> {
    // Format in Cargo.lock: "name", "name version", or "name version (source)"
    let mut parts = spec.splitn(3, ' ');
    let name = parts.next().unwrap_or("").trim();
    let ver = parts.next().map(|s| s.trim());
    let src = parts
        .next()
        .map(|s| s.trim().trim_start_matches('(').trim_end_matches(')'));

    all_ids
        .iter()
        .filter(|id| {
            id.name == name
                && ver.is_none_or(|v| id.version == v)
                && src.is_none_or(|s| id.source.as_deref() == Some(s))
        })
        .cloned()
        .collect()
}

fn cargo_version_matches_req(version: &str, req: &str) -> bool {
    let r = req.trim();
    if r.is_empty() || r == "*" {
        return true;
    }
    let Ok(v) = semver::Version::parse(version.trim()) else {
        return false;
    };
    let Ok(vr) = semver::VersionReq::parse(r) else {
        return false;
    };
    vr.matches(&v)
}

fn resolve_local_cargo_lib_name(base_dir: &Path, rel_path: &str) -> Option<String> {
    let sub_dir = base_dir.join(rel_path);
    let sub_toml = sub_dir.join("Cargo.toml");
    let content = fs::read_to_string(&sub_toml).ok()?;
    parse_cargo_toml(&content, &sub_dir, rel_path, "", None, None)
        .ok()?
        .lib_name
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

fn cargo_glob_segment_match(pat: &str, seg: &str) -> bool {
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

fn cargo_glob_matches(pattern: &str, rel_path: &str) -> bool {
    let pat_clean = pattern.trim_start_matches("./").trim_end_matches('/');
    let rel_clean = rel_path.trim_start_matches("./").trim_end_matches('/');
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
        cargo_glob_segment_match(p[0], r[0]) && match_segs(&p[1..], &r[1..])
    }

    match_segs(&p_segs, &r_segs)
}

fn is_workspace_excluded(rel: &str, excludes: &[String]) -> bool {
    let rel_clean = rel.trim_start_matches("./").trim_end_matches('/');
    excludes.iter().any(|ex| {
        let ex_clean = ex.trim_start_matches("./").trim_end_matches('/');
        rel_clean == ex_clean
            || rel_clean.starts_with(&format!("{}/", ex_clean))
            || cargo_glob_matches(ex_clean, rel_clean)
    })
}

fn normalize_lexical_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            _ => out.push(comp),
        }
    }
    out
}

fn expand_cargo_workspace_members(
    unit_dir_abs: &Path,
    members: &[String],
    excludes: &[String],
    notes: &mut Vec<String>,
    warnings_out: &mut Vec<String>,
) -> (Vec<PathBuf>, bool) {
    let mut out: BTreeSet<PathBuf> = BTreeSet::new();
    let mut walk_failed = false;
    let has_glob = members
        .iter()
        .any(|m| m.contains('*') || m.contains('?') || m.contains('['));

    let mut discovered_dirs: Vec<(String, PathBuf)> = Vec::new();
    if has_glob {
        let walker = WalkDir::new(unit_dir_abs).follow_links(false).into_iter();
        for entry_res in walker.filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !(e.file_type().is_dir() && (name == "target" || name == ".git" || name == "node_modules"))
        }) {
            match entry_res {
                Ok(entry) if entry.file_type().is_file() && entry.file_name() == "Cargo.toml" => {
                    if let Some(parent) = entry.path().parent() {
                        if parent != unit_dir_abs {
                            let rel = parent
                                .strip_prefix(unit_dir_abs)
                                .unwrap_or(parent)
                                .to_string_lossy()
                                .replace('\\', "/");
                            discovered_dirs.push((rel, parent.to_path_buf()));
                        }
                    }
                }
                Err(e) => {
                    walk_failed = true;
                    let msg = format!("Error recorriendo workspace.members glob: {}", e);
                    notes.push(msg.clone());
                    warnings_out.push(msg);
                }
                _ => {}
            }
        }
        discovered_dirs.sort_by(|a, b| a.0.cmp(&b.0));
    }

    for pat in members {
        let pat_clean = pat.trim_start_matches("./").trim_end_matches('/');
        if pat.contains('*') || pat.contains('?') || pat.contains('[') {
            for (rel, abs) in &discovered_dirs {
                if cargo_glob_matches(pat_clean, rel) && !is_workspace_excluded(rel, excludes) {
                    out.insert(abs.clone());
                }
            }
        } else if !is_workspace_excluded(pat_clean, excludes) {
            out.insert(normalize_lexical_path(&unit_dir_abs.join(pat)));
        }
    }

    (out.into_iter().collect(), walk_failed)
}

fn process_rust_unit(
    repo_root: &Path,
    unit_dir_abs: &Path,
    unit_dir_rel: &str,
    imports: &CollectedImports,
    units_out: &mut Vec<ManifestUnitReport>,
    deps_out: &mut Vec<DependencyEntry>,
    warnings_out: &mut Vec<String>,
) {
    let toml_path = unit_dir_abs.join("Cargo.toml");
    let lock_path = unit_dir_abs.join("Cargo.lock");
    let has_toml = toml_path.is_file();
    let has_lock = lock_path.is_file();
    if !has_toml && !has_lock {
        return;
    }

    let toml_rel = normalize_rel(repo_root, &toml_path);
    let lock_rel = normalize_rel(repo_root, &lock_path);

    let toml_bytes = fs::read(&toml_path).unwrap_or_default();
    let toml_sha = sha256_bytes(&toml_bytes);
    let mut notes = Vec::new();
    let mut parse_failed = false;

    let mut manifest = if has_toml {
        match parse_cargo_toml(
            &String::from_utf8_lossy(&toml_bytes),
            unit_dir_abs,
            &toml_rel,
            &toml_sha,
            None,
            None,
        ) {
            Ok(m) => m,
            Err(e) => {
                parse_failed = true;
                notes.push(e.clone());
                warnings_out.push(format!("{}: {}", toml_rel, e));
                CargoManifestData::default()
            }
        }
    } else {
        CargoManifestData::default()
    };

    if manifest.has_target_deps {
        let msg = format!(
            "{}: contiene [target.<cfg>.dependencies] no evaluadas en 4A v1; cobertura por plataforma parcial",
            toml_rel
        );
        notes.push(msg.clone());
        warnings_out.push(msg);
    }

    // Merge workspace members' dependencies (expanding globs, inheriting [workspace.dependencies] / [workspace.package].version,
    // and discovering implicit internal path dependencies when this unit is a [workspace] root)
    let mut workspace_member_ids: HashSet<CargoPkgId> = HashSet::new();
    let (expanded_members, walk_failed) = expand_cargo_workspace_members(
        unit_dir_abs,
        &manifest.workspace_members,
        &manifest.workspace_excludes,
        &mut notes,
        warnings_out,
    );
    if walk_failed {
        parse_failed = true;
    }

    let unit_dir_norm = normalize_lexical_path(unit_dir_abs);
    let mut member_queue: VecDeque<(PathBuf, bool)> = expanded_members
        .into_iter()
        .map(|d| (d, true))
        .collect();
    let mut visited_member_dirs: HashSet<PathBuf> = HashSet::new();
    visited_member_dirs.insert(unit_dir_norm.clone());

    if manifest.is_workspace_root {
        for specs in manifest.deps.values() {
            for spec in specs {
                if let Some(lp) = &spec.local_path {
                    let cand = normalize_lexical_path(&spec.base_dir.join(lp));
                    if cand.starts_with(&unit_dir_norm) && cand != unit_dir_norm {
                        let rel = cand
                            .strip_prefix(&unit_dir_norm)
                            .unwrap_or(&cand)
                            .to_string_lossy()
                            .replace('\\', "/");
                        if !is_workspace_excluded(&rel, &manifest.workspace_excludes) {
                            member_queue.push_back((cand, false));
                        }
                    }
                }
            }
        }
    }

    while let Some((m_dir_raw, is_explicit)) = member_queue.pop_front() {
        let m_dir = normalize_lexical_path(&m_dir_raw);
        if !visited_member_dirs.insert(m_dir.clone()) {
            continue;
        }
        let m_toml = m_dir.join("Cargo.toml");
        if !is_explicit && !m_toml.is_file() {
            continue;
        }
        let m_toml_rel = normalize_rel(repo_root, &m_toml);
        match fs::read(&m_toml) {
            Ok(m_bytes) => {
                let m_sha = sha256_bytes(&m_bytes);
                let m_text = String::from_utf8_lossy(&m_bytes);
                match parse_cargo_toml(
                    &m_text,
                    &m_dir,
                    &m_toml_rel,
                    &m_sha,
                    Some(&manifest.workspace_deps),
                    manifest.workspace_package_version.as_deref(),
                ) {
                    Ok(m_data) => {
                        // Do not incorporate a nested [workspace] into the outer workspace
                        if !is_explicit && m_data.is_workspace_root {
                            continue;
                        }
                        if m_data.has_target_deps {
                            let msg = format!(
                                "{}: contiene [target.<cfg>.dependencies] no evaluadas en 4A v1; cobertura por plataforma parcial",
                                m_toml_rel
                            );
                            notes.push(msg.clone());
                            warnings_out.push(msg);
                        }
                        if let (Some(pn), Some(pv)) = (&m_data.package_name, &m_data.package_version) {
                            workspace_member_ids.insert(CargoPkgId {
                                name: pn.clone(),
                                version: pv.clone(),
                                source: None,
                            });
                        }
                        if manifest.is_workspace_root {
                            for specs in m_data.deps.values() {
                                for spec in specs {
                                    if let Some(lp) = &spec.local_path {
                                        let cand = normalize_lexical_path(&spec.base_dir.join(lp));
                                        if cand.starts_with(&unit_dir_norm) && cand != unit_dir_norm {
                                            let rel = cand
                                                .strip_prefix(&unit_dir_norm)
                                                .unwrap_or(&cand)
                                                .to_string_lossy()
                                                .replace('\\', "/");
                                            if !is_workspace_excluded(&rel, &manifest.workspace_excludes) {
                                                member_queue.push_back((cand, false));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        for (dep_name, specs) in m_data.deps {
                            manifest.deps.entry(dep_name).or_default().extend(specs);
                        }
                    }
                    Err(e) => {
                        parse_failed = true;
                        let msg = format!("{}: {}", m_toml_rel, e);
                        notes.push(msg.clone());
                        warnings_out.push(msg);
                    }
                }
            }
            Err(e) => {
                parse_failed = true;
                let msg = format!("No se pudo leer {}: {}", m_toml_rel, e);
                notes.push(msg.clone());
                warnings_out.push(msg);
            }
        }
    }
    if let (Some(pn), Some(pv)) = (&manifest.package_name, &manifest.package_version) {
        workspace_member_ids.insert(CargoPkgId {
            name: pn.clone(),
            version: pv.clone(),
            source: None,
        });
    }
    let is_workspace_member_id = |id: &CargoPkgId| -> bool {
        id.source.is_none() && workspace_member_ids.contains(id)
    };

    let mut lockfiles_detected = Vec::new();
    if has_lock {
        lockfiles_detected.push(lock_rel.clone());
    }

    let mut lock_pkgs_opt: Option<Vec<CargoLockPkg>> = None;
    if has_lock {
        match fs::read(&lock_path) {
            Ok(lock_bytes) => match parse_cargo_lock(&String::from_utf8_lossy(&lock_bytes)) {
                Ok(pkgs) => {
                    lock_pkgs_opt = Some(pkgs);
                }
                Err(e) => {
                    parse_failed = true;
                    notes.push(e.clone());
                    warnings_out.push(format!("{}: {}", lock_rel, e));
                }
            },
            Err(e) => {
                parse_failed = true;
                let msg = format!("No se pudo leer {}: {}", lock_rel, e);
                notes.push(msg.clone());
                warnings_out.push(msg);
            }
        }
    }

    let unit_status = if parse_failed {
        "partial_manifest_only".to_string()
    } else if has_lock && lock_pkgs_opt.is_some() {
        "pinned_in_lockfile".to_string()
    } else {
        "manifest_only_unpinned".to_string()
    };

    units_out.push(ManifestUnitReport {
        unit_dir: unit_dir_rel.to_string(),
        ecosystem: "crates.io".to_string(),
        manifest_file: if has_toml { Some(toml_rel.clone()) } else { None },
        lockfiles_detected,
        lockfile_inventory_status: unit_status.clone(),
        unsupported_lockfiles_detected: vec![],
        notes,
    });

    let Some(lock_pkgs) = lock_pkgs_opt else {
        for (pkg, specs) in manifest.deps {
            for spec in specs {
                let mut import_names = spec.import_names;
                if let Some(lp) = &spec.local_path {
                    if let Some(lib_name) = resolve_local_cargo_lib_name(&spec.base_dir, lp) {
                        import_names.insert(lib_name);
                    }
                }
                let mut sites = Vec::new();
                for iname in &import_names {
                    if let Some(found) = imports.rust_imports.get(iname) {
                        sites.extend(found.clone());
                    }
                }
                let reach = reachability_for_direct(&sites, "crates.io", imports);
                let src_file = if spec.manifest_file.is_empty() {
                    toml_rel.clone()
                } else {
                    spec.manifest_file
                };
                let src_sha = if spec.manifest_sha256.is_empty() {
                    toml_sha.clone()
                } else {
                    spec.manifest_sha256
                };
                deps_out.push(DependencyEntry {
                    ecosystem: "crates.io".to_string(),
                    name: pkg.clone(),
                    declared_requirement: spec.declared_req,
                    checksum_observed: None,
                    checksum_details: vec![],
                    resolved_version: None,
                    source: None,
                    install_path: None,
                    declared_in: Some(src_file.clone()),
                    declared_line: Some(spec.line),
                    dependency_kind: spec.kind,
                    source_file: src_file,
                    line_start: spec.line,
                    line_end: spec.line,
                    file_sha256: src_sha,
                    lockfile_inventory_status: unit_status.clone(),
                    usage_reachability_status: reach.to_string(),
                    usage_sites: sites,
                    dependency_edges: vec![],
                    directives: vec![],
                    deprecated: None,
                });
            }
        }
        return;
    };

    let lock_bytes = fs::read(&lock_path).unwrap_or_default();
    let lock_sha = sha256_bytes(&lock_bytes);

    let all_ids: Vec<CargoPkgId> = lock_pkgs.iter().map(|p| p.id.clone()).collect();
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for id in &all_ids {
        *name_counts.entry(id.name.clone()).or_insert(0) += 1;
    }

    let mut parent_edges_by_id: HashMap<CargoPkgId, BTreeSet<String>> = HashMap::new();
    let mut children_by_id: HashMap<CargoPkgId, Vec<CargoPkgId>> = HashMap::new();
    let mut root_member_direct_ids: HashSet<CargoPkgId> = HashSet::new();
    let mut has_root_lock_entry = false;

    for p in &lock_pkgs {
        let is_ws_member = is_workspace_member_id(&p.id);
        if is_ws_member {
            has_root_lock_entry = true;
        }
        for spec in &p.dep_specs {
            let resolved_children = resolve_cargo_dep_spec(spec, &all_ids);
            for child_id in resolved_children {
                if is_ws_member && manifest.deps.contains_key(&child_id.name) {
                    root_member_direct_ids.insert(child_id.clone());
                }
                children_by_id
                    .entry(p.id.clone())
                    .or_default()
                    .push(child_id.clone());
                let edge_label = if name_counts.get(&child_id.name).copied().unwrap_or(0) > 1
                    || name_counts.get(&p.id.name).copied().unwrap_or(0) > 1
                {
                    format!("{}@{} -> {}@{}", p.id.name, p.id.version, child_id.name, child_id.version)
                } else {
                    format!("{} -> {}", p.id.name, child_id.name)
                };
                parent_edges_by_id
                    .entry(child_id)
                    .or_default()
                    .insert(edge_label);
            }
        }
    }

    // Determine exact set of direct CargoPkgIds (disambiguating multiple versions/sources of the same crate)
    let mut direct_ids: HashSet<CargoPkgId> = HashSet::new();
    for id in &all_ids {
        let has_local_path_dep = manifest
            .deps
            .get(&id.name)
            .is_some_and(|specs| specs.iter().any(|s| s.local_path.is_some()));
        if is_workspace_member_id(id) && !has_local_path_dep {
            continue;
        }
        if let Some(specs) = manifest.deps.get(&id.name) {
            let is_direct = if has_root_lock_entry && !root_member_direct_ids.is_empty() {
                root_member_direct_ids.contains(id)
            } else {
                specs.iter().any(|spec| {
                    spec.declared_req
                        .as_deref()
                        .is_none_or(|r| cargo_version_matches_req(&id.version, r))
                        && spec.local_path.as_ref().is_none_or(|_| id.source.is_none())
                })
            };
            if is_direct {
                direct_ids.insert(id.clone());
            }
        }
    }

    let mut transitive_ids: HashSet<CargoPkgId> = HashSet::new();
    let mut queue: VecDeque<CargoPkgId> = VecDeque::new();
    for id in &direct_ids {
        if let Some(children) = children_by_id.get(id) {
            for c in children {
                if !direct_ids.contains(c) && transitive_ids.insert(c.clone()) {
                    queue.push_back(c.clone());
                }
            }
        }
    }
    while let Some(cur) = queue.pop_front() {
        if let Some(children) = children_by_id.get(&cur) {
            for c in children {
                if !direct_ids.contains(c) && transitive_ids.insert(c.clone()) {
                    queue.push_back(c.clone());
                }
            }
        }
    }

    for p in lock_pkgs {
        if is_workspace_member_id(&p.id) && !direct_ids.contains(&p.id) {
            continue;
        }
        let edges: Vec<String> = parent_edges_by_id
            .get(&p.id)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();

        if direct_ids.contains(&p.id) {
            let all_specs = manifest.deps.get(&p.id.name).cloned().unwrap_or_default();
            let matching_specs: Vec<CargoDepSpec> = all_specs
                .iter()
                .filter(|spec| {
                    spec.declared_req
                        .as_deref()
                        .is_none_or(|r| cargo_version_matches_req(&p.id.version, r))
                        && spec.local_path.as_ref().is_none_or(|_| p.id.source.is_none())
                })
                .cloned()
                .collect();
            let specs_to_emit = if !matching_specs.is_empty() {
                matching_specs
            } else if !all_specs.is_empty() {
                all_specs
            } else {
                vec![CargoDepSpec::default()]
            };

            for spec in specs_to_emit {
                let mut import_names = spec.import_names;
                if let Some(lp) = &spec.local_path {
                    if let Some(lib_name) = resolve_local_cargo_lib_name(&spec.base_dir, lp) {
                        import_names.insert(lib_name);
                    }
                }
                let mut sites = Vec::new();
                for iname in &import_names {
                    if let Some(found) = imports.rust_imports.get(iname) {
                        sites.extend(found.clone());
                    }
                }
                let reach = reachability_for_direct(&sites, "crates.io", imports);
                deps_out.push(DependencyEntry {
                    ecosystem: "crates.io".to_string(),
                    name: p.id.name.clone(),
                    declared_requirement: spec.declared_req,
                    checksum_observed: p.checksum.clone(),
                    checksum_details: vec![],
                    resolved_version: Some(p.id.version.clone()),
                    source: p.id.source.clone(),
                    install_path: None,
                    declared_in: if spec.manifest_file.is_empty() {
                        None
                    } else {
                        Some(spec.manifest_file)
                    },
                    declared_line: if spec.line == 0 { None } else { Some(spec.line) },
                    dependency_kind: spec.kind,
                    source_file: lock_rel.clone(),
                    line_start: p.line_start,
                    line_end: p.line_end,
                    file_sha256: lock_sha.clone(),
                    lockfile_inventory_status: unit_status.clone(),
                    usage_reachability_status: reach.to_string(),
                    usage_sites: sites,
                    dependency_edges: edges.clone(),
                    directives: vec![],
                    deprecated: None,
                });
            }
        } else {
            let kind = if transitive_ids.contains(&p.id) {
                "transitive"
            } else {
                "unknown"
            };
            deps_out.push(DependencyEntry {
                ecosystem: "crates.io".to_string(),
                name: p.id.name,
                declared_requirement: None,
                checksum_observed: p.checksum,
                checksum_details: vec![],
                resolved_version: Some(p.id.version),
                source: p.id.source,
                install_path: None,
                declared_in: None,
                declared_line: None,
                dependency_kind: kind.to_string(),
                source_file: lock_rel.clone(),
                line_start: p.line_start,
                line_end: p.line_end,
                file_sha256: lock_sha.clone(),
                lockfile_inventory_status: unit_status.clone(),
                usage_reachability_status: "transitive_or_indirect".to_string(),
                usage_sites: vec![],
                dependency_edges: edges,
                directives: vec![],
                deprecated: None,
            });
        }
    }
}

struct NpmLockNode {
    install_path: String,
    name: String,
    version: String,
    integrity: Option<String>,
    deprecated: Option<String>,
    kind: String,
    line: usize,
}

fn parse_npm_deprecated(val: &Value) -> Option<String> {
    match val.get("deprecated") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(Value::Bool(true)) => Some("deprecated".to_string()),
        _ => None,
    }
}

fn collect_npm_v1_deps(
    deps: &serde_json::Map<String, Value>,
    prefix: &str,
    lock_text: &str,
    out: &mut Vec<NpmLockNode>,
) {
    for (name, val) in deps {
        let install_path = if prefix.is_empty() {
            format!("node_modules/{}", name)
        } else {
            format!("{}/node_modules/{}", prefix, name)
        };
        if let Some(ver) = val.get("version").and_then(|v| v.as_str()) {
            let integrity = val
                .get("integrity")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let deprecated = parse_npm_deprecated(val);
            let kind = if val.get("optional").and_then(|v| v.as_bool()).unwrap_or(false) {
                "optional"
            } else if val.get("peer").and_then(|v| v.as_bool()).unwrap_or(false) {
                "peer"
            } else if val.get("dev").and_then(|v| v.as_bool()).unwrap_or(false) {
                "dev"
            } else {
                "transitive"
            };
            out.push(NpmLockNode {
                install_path: install_path.clone(),
                name: name.clone(),
                version: ver.to_string(),
                integrity,
                deprecated,
                kind: kind.to_string(),
                line: find_key_line(lock_text, name),
            });
        }
        if let Some(sub) = val.get("dependencies").and_then(|v| v.as_object()) {
            collect_npm_v1_deps(sub, &install_path, lock_text, out);
        }
    }
}

fn process_npm_unit(
    repo_root: &Path,
    unit_dir_abs: &Path,
    unit_dir_rel: &str,
    imports: &CollectedImports,
    units_out: &mut Vec<ManifestUnitReport>,
    deps_out: &mut Vec<DependencyEntry>,
    warnings_out: &mut Vec<String>,
) {
    let pkg_json_path = unit_dir_abs.join("package.json");
    let pkg_lock_path = unit_dir_abs.join("package-lock.json");
    let yarn_lock_path = unit_dir_abs.join("yarn.lock");
    let pnpm_lock_path = unit_dir_abs.join("pnpm-lock.yaml");

    let has_pkg = pkg_json_path.is_file();
    let has_pkg_lock = pkg_lock_path.is_file();
    let has_yarn = yarn_lock_path.is_file();
    let has_pnpm = pnpm_lock_path.is_file();

    if !has_pkg && !has_pkg_lock && !has_yarn && !has_pnpm {
        return;
    }

    let mut lockfiles_detected = Vec::new();
    let mut unsupported_lockfiles = Vec::new();
    if has_pkg_lock {
        lockfiles_detected.push(normalize_rel(repo_root, &pkg_lock_path));
    }
    if has_yarn {
        let r = normalize_rel(repo_root, &yarn_lock_path);
        lockfiles_detected.push(r.clone());
        unsupported_lockfiles.push(r);
    }
    if has_pnpm {
        let r = normalize_rel(repo_root, &pnpm_lock_path);
        lockfiles_detected.push(r.clone());
        unsupported_lockfiles.push(r);
    }

    let mut notes = Vec::new();
    let pkg_rel = normalize_rel(repo_root, &pkg_json_path);
    let pkg_bytes = fs::read(&pkg_json_path).unwrap_or_default();
    let pkg_sha = sha256_bytes(&pkg_bytes);
    let pkg_text = String::from_utf8_lossy(&pkg_bytes);
    let mut pkg_parse_err = false;
    let pkg_val: Value = if has_pkg {
        match serde_json::from_slice(&pkg_bytes) {
            Ok(v) => v,
            Err(e) => {
                pkg_parse_err = true;
                let msg = format!("JSON inválido en {}: {}", pkg_rel, e);
                notes.push(msg.clone());
                warnings_out.push(msg);
                json!({})
            }
        }
    } else {
        json!({})
    };

    let mut direct_reqs: BTreeMap<String, (String, String, usize)> = BTreeMap::new();
    for (field, kind) in [
        ("dependencies", "direct"),
        ("devDependencies", "dev"),
        ("optionalDependencies", "optional"),
        ("peerDependencies", "peer"),
    ] {
        if let Some(obj) = pkg_val.get(field).and_then(|v| v.as_object()) {
            for (k, v) in obj {
                let lno = find_key_line(&pkg_text, k);
                direct_reqs
                    .entry(k.clone())
                    .or_insert_with(|| (v.as_str().unwrap_or("*").to_string(), kind.to_string(), lno));
            }
        }
    }

    let lock_rel = normalize_rel(repo_root, &pkg_lock_path);
    let lock_bytes = if has_pkg_lock {
        fs::read(&pkg_lock_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let lock_sha = sha256_bytes(&lock_bytes);
    let lock_text = String::from_utf8_lossy(&lock_bytes);

    let mut lock_nodes: Vec<NpmLockNode> = Vec::new();
    let mut lock_parse_err = false;
    let mut lock_version_unsupported = false;

    if has_pkg_lock {
        match serde_json::from_slice::<Value>(&lock_bytes) {
            Ok(lv) => {
                let lver = lv.get("lockfileVersion").and_then(|v| v.as_u64());
                if !matches!(lver, Some(1) | Some(2) | Some(3)) {
                    lock_version_unsupported = true;
                    let msg = format!(
                        "lockfileVersion no soportada en {}: {:?}",
                        lock_rel, lver
                    );
                    notes.push(msg.clone());
                    warnings_out.push(msg);
                } else if let Some(pkgs) = lv.get("packages").and_then(|v| v.as_object()) {
                    for (k, entry) in pkgs {
                        if k.is_empty() {
                            continue;
                        }
                        let name = k.rsplit("node_modules/").next().unwrap_or(k).to_string();
                        if let Some(ver) = entry.get("version").and_then(|v| v.as_str()) {
                            let integrity = entry
                                .get("integrity")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            let deprecated = parse_npm_deprecated(entry);
                            let kind = if entry.get("optional").and_then(|v| v.as_bool()).unwrap_or(false) {
                                "optional"
                            } else if entry.get("peer").and_then(|v| v.as_bool()).unwrap_or(false) {
                                "peer"
                            } else if entry.get("dev").and_then(|v| v.as_bool()).unwrap_or(false) {
                                "dev"
                            } else {
                                "transitive"
                            };
                            lock_nodes.push(NpmLockNode {
                                install_path: k.clone(),
                                name,
                                version: ver.to_string(),
                                integrity,
                                deprecated,
                                kind: kind.to_string(),
                                line: find_key_line(&lock_text, k),
                            });
                        }
                    }
                } else if let Some(deps) = lv.get("dependencies").and_then(|v| v.as_object()) {
                    collect_npm_v1_deps(deps, "", &lock_text, &mut lock_nodes);
                } else {
                    lock_parse_err = true;
                    let msg = format!("{} no contiene 'packages' ni 'dependencies'", lock_rel);
                    notes.push(msg.clone());
                    warnings_out.push(msg);
                }
            }
            Err(e) => {
                lock_parse_err = true;
                let msg = format!("JSON inválido en {}: {}", lock_rel, e);
                notes.push(msg.clone());
                warnings_out.push(msg);
            }
        }
    }

    let unit_status = if lockfiles_detected.len() > 1 {
        notes.push(format!(
            "Lockfiles competidores detectados ({}); señal de ambigüedad sin asumir cuál gobierna.",
            lockfiles_detected.join(", ")
        ));
        "ambiguous_multiple_lockfiles".to_string()
    } else if lock_version_unsupported || (!has_pkg_lock && (has_yarn || has_pnpm)) {
        "unsupported_lockfile_format".to_string()
    } else if lock_parse_err || pkg_parse_err {
        "partial_manifest_only".to_string()
    } else if has_pkg_lock {
        "pinned_in_lockfile".to_string()
    } else {
        "manifest_only_unpinned".to_string()
    };

    units_out.push(ManifestUnitReport {
        unit_dir: unit_dir_rel.to_string(),
        ecosystem: "npm".to_string(),
        manifest_file: if has_pkg { Some(pkg_rel.clone()) } else { None },
        lockfiles_detected,
        lockfile_inventory_status: unit_status.clone(),
        unsupported_lockfiles_detected: unsupported_lockfiles,
        notes,
    });

    let allow_resolved = unit_status == "pinned_in_lockfile";
    let mut emitted_top_direct: HashSet<String> = HashSet::new();

    for node in lock_nodes {
        let is_top_level = node.install_path == format!("node_modules/{}", node.name);
        let direct_info = if is_top_level {
            direct_reqs.get(&node.name).cloned()
        } else {
            None
        };
        if direct_info.is_some() {
            emitted_top_direct.insert(node.name.clone());
        }
        let (declared_req, kind, reach, sites) = if let Some((req, dk, _)) = direct_info {
            let sites = imports.npm_imports.get(&node.name).cloned().unwrap_or_default();
            let reach = reachability_for_direct(&sites, "npm", imports);
            (Some(req), dk, reach, sites)
        } else {
            (None, node.kind, "transitive_or_indirect", vec![])
        };

        deps_out.push(DependencyEntry {
            ecosystem: "npm".to_string(),
            name: node.name,
            declared_requirement: declared_req,
            checksum_observed: node.integrity,
            checksum_details: vec![],
            resolved_version: if allow_resolved { Some(node.version) } else { None },
            source: None,
            install_path: Some(node.install_path),
            declared_in: None,
            declared_line: None,
            dependency_kind: kind,
            source_file: lock_rel.clone(),
            line_start: node.line,
            line_end: node.line,
            file_sha256: lock_sha.clone(),
            lockfile_inventory_status: unit_status.clone(),
            usage_reachability_status: reach.to_string(),
            usage_sites: sites,
            dependency_edges: vec![],
            directives: vec![],
            deprecated: node.deprecated,
        });
    }

    for (name, (req, kind, lno)) in direct_reqs {
        if emitted_top_direct.contains(&name) {
            continue;
        }
        let sites = imports.npm_imports.get(&name).cloned().unwrap_or_default();
        let reach = reachability_for_direct(&sites, "npm", imports);
        deps_out.push(DependencyEntry {
            ecosystem: "npm".to_string(),
            name,
            declared_requirement: Some(req),
            checksum_observed: None,
            checksum_details: vec![],
            resolved_version: None,
            source: None,
            install_path: None,
            declared_in: Some(pkg_rel.clone()),
            declared_line: Some(lno),
            dependency_kind: kind,
            source_file: pkg_rel.clone(),
            line_start: lno,
            line_end: lno,
            file_sha256: pkg_sha.clone(),
            lockfile_inventory_status: unit_status.clone(),
            usage_reachability_status: reach.to_string(),
            usage_sites: sites,
            dependency_edges: vec![],
            directives: vec![],
            deprecated: None,
        });
    }
}

fn process_go_unit(
    repo_root: &Path,
    unit_dir_abs: &Path,
    unit_dir_rel: &str,
    has_go_work: bool,
    imports: &CollectedImports,
    units_out: &mut Vec<ManifestUnitReport>,
    deps_out: &mut Vec<DependencyEntry>,
) {
    let mod_path = unit_dir_abs.join("go.mod");
    let sum_path = unit_dir_abs.join("go.sum");
    if !mod_path.is_file() {
        return;
    }

    let mod_rel = normalize_rel(repo_root, &mod_path);
    let sum_rel = normalize_rel(repo_root, &sum_path);
    let has_sum = sum_path.is_file();

    let mod_bytes = fs::read(&mod_path).unwrap_or_default();
    let mod_sha = sha256_bytes(&mod_bytes);
    let mod_text = String::from_utf8_lossy(&mod_bytes);

    let mut sum_checksums: HashMap<(String, String), Vec<ChecksumDetail>> = HashMap::new();
    if has_sum {
        if let Ok(sum_text) = fs::read_to_string(&sum_path) {
            for line in sum_text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 {
                    let mod_name = parts[0].to_string();
                    let raw_ver = parts[1];
                    let (ver, artifact) = if let Some(stripped) = raw_ver.strip_suffix("/go.mod") {
                        (stripped.to_string(), "go.mod".to_string())
                    } else {
                        (raw_ver.to_string(), "module".to_string())
                    };
                    let h = parts[2].to_string();
                    let entry = sum_checksums.entry((mod_name, ver)).or_default();
                    if !entry.iter().any(|d| d.artifact == artifact && d.checksum == h) {
                        entry.push(ChecksumDetail {
                            artifact,
                            checksum: h,
                        });
                    }
                }
            }
        }
    }

    let mut requires: Vec<(String, String, bool, usize)> = Vec::new();
    let mut excludes: Vec<String> = Vec::new();
    let mut replaces: Vec<(String, Option<String>, String)> = Vec::new();
    let mut block = "";

    for (idx, raw_line) in mod_text.lines().enumerate() {
        let line_no = idx + 1;
        let is_indirect = raw_line.contains("// indirect");
        let code = raw_line.split("//").next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        if code == ")" {
            block = "";
            continue;
        }
        if code.starts_with("require (") {
            block = "require";
            continue;
        }
        if code.starts_with("exclude (") {
            block = "exclude";
            continue;
        }
        if code.starts_with("replace (") {
            block = "replace";
            continue;
        }

        let parse_req_line =
            |s: &str, lno: usize, ind: bool, out: &mut Vec<(String, String, bool, usize)>| {
                let toks: Vec<&str> = s.split_whitespace().collect();
                if toks.len() >= 2 {
                    out.push((toks[0].to_string(), toks[1].to_string(), ind, lno));
                }
            };
        let parse_rep_line = |s: &str, out: &mut Vec<(String, Option<String>, String)>| {
            if let Some((lhs, rhs)) = s.split_once("=>") {
                let lhs_toks: Vec<&str> = lhs.split_whitespace().collect();
                let mod_tok = lhs_toks.first().copied().unwrap_or("").trim();
                let from_ver = lhs_toks.get(1).map(|v| v.trim().to_string());
                let rhs_trim = rhs.trim();
                if !mod_tok.is_empty() && !rhs_trim.is_empty() {
                    let label = if rhs_trim.starts_with('.') || rhs_trim.starts_with('/') {
                        format!("local_replace_path: {}", rhs_trim)
                    } else {
                        format!("replace_target: {}", rhs_trim)
                    };
                    out.push((mod_tok.to_string(), from_ver, label));
                }
            }
        };

        match block {
            "require" => parse_req_line(code, line_no, is_indirect, &mut requires),
            "exclude" => excludes.push(format!("exclude {}", code)),
            "replace" => parse_rep_line(code, &mut replaces),
            _ => {
                if let Some(rest) = code.strip_prefix("require ") {
                    parse_req_line(rest.trim(), line_no, is_indirect, &mut requires);
                } else if let Some(rest) = code.strip_prefix("exclude ") {
                    excludes.push(format!("exclude {}", rest.trim()));
                } else if let Some(rest) = code.strip_prefix("replace ") {
                    parse_rep_line(rest.trim(), &mut replaces);
                }
            }
        }
    }

    let unit_status = if has_sum || has_go_work {
        "partial_manifest_only".to_string()
    } else {
        "manifest_only_unpinned".to_string()
    };

    let mut notes = vec![
        "Go v1: go.mod + go.sum se clasifican como partial_manifest_only con resolved_version=null sin ejecutar `go`.".to_string(),
    ];
    for ex in &excludes {
        notes.push(ex.clone());
    }
    for (m, fv, lbl) in &replaces {
        if let Some(v) = fv {
            notes.push(format!("replace {} {} => {}", m, v, lbl));
        } else {
            notes.push(format!("replace {} => {}", m, lbl));
        }
    }
    if has_go_work {
        notes.push("Workspace go.work detectado: resolución MVS completa no verificada sin CLI `go`.".to_string());
    }

    let mut lockfiles_detected = Vec::new();
    if has_sum {
        lockfiles_detected.push(sum_rel);
    }

    units_out.push(ManifestUnitReport {
        unit_dir: unit_dir_rel.to_string(),
        ecosystem: "Go".to_string(),
        manifest_file: Some(mod_rel.clone()),
        lockfiles_detected,
        lockfile_inventory_status: unit_status.clone(),
        unsupported_lockfiles_detected: vec![],
        notes,
    });

    for (name, ver, is_indirect, line_no) in requires {
        let details = sum_checksums
            .get(&(name.clone(), ver.clone()))
            .cloned()
            .unwrap_or_default();
        let checksum = details
            .iter()
            .find(|d| d.artifact == "module")
            .or_else(|| details.first())
            .map(|d| d.checksum.clone());
        let mut directives = Vec::new();
        for (rmod, rver, lbl) in &replaces {
            if rmod == &name && rver.as_deref().is_none_or(|rv| rv == ver) {
                directives.push(lbl.clone());
            }
        }
        let sites: Vec<UsageSite> = imports
            .go_imports
            .iter()
            .filter(|(imp, _)| imp == &name || imp.starts_with(&format!("{}/", name)))
            .map(|(_, s)| s.clone())
            .collect();
        let reach = if !sites.is_empty() {
            "direct_import_observed"
        } else if is_indirect {
            "transitive_or_indirect"
        } else {
            reachability_for_direct(&sites, "Go", imports)
        };
        deps_out.push(DependencyEntry {
            ecosystem: "Go".to_string(),
            name,
            declared_requirement: Some(ver),
            checksum_observed: checksum,
            checksum_details: details,
            resolved_version: None,
            source: None,
            install_path: None,
            declared_in: None,
            declared_line: None,
            dependency_kind: if is_indirect { "transitive" } else { "direct" }.to_string(),
            source_file: mod_rel.clone(),
            line_start: line_no,
            line_end: line_no,
            file_sha256: mod_sha.clone(),
            lockfile_inventory_status: unit_status.clone(),
            usage_reachability_status: reach.to_string(),
            usage_sites: sites,
            dependency_edges: vec![],
            directives,
            deprecated: None,
        });
    }
}

fn aggregate_repo_status(units: &[ManifestUnitReport]) -> String {
    if units.is_empty() {
        return "no_manifests_detected".to_string();
    }
    let statuses: BTreeSet<&str> = units
        .iter()
        .map(|u| u.lockfile_inventory_status.as_str())
        .collect();
    if statuses.len() == 1 {
        return statuses.into_iter().next().unwrap().to_string();
    }
    "partial_manifest_only".to_string()
}

pub fn handle_dependency_inventory(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = args
        .get("repo_path")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing required string argument 'repo_path'".to_string())?;

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);
    let (report, warnings) = compute_dependency_inventory(repo_root);

    Ok(ToolEnvelope {
        ok: true,
        tool: "dependency_inventory".into(),
        project_id: profile.project_id,
        git_ref,
        data: serde_json::to_value(&report).unwrap_or(json!({})),
        next_steps: vec![NextStep {
            tool: "expand_context".into(),
            reason: "Inspecciona el contexto AST de los archivos que importan dependencias directas.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        }],
        warnings,
    })
}

pub fn compute_dependency_inventory(repo_root: &Path) -> (DependencyInventoryReport, Vec<String>) {
    let imports = collect_source_imports(repo_root);
    let mut warnings: Vec<String> = imports.walk_warnings.iter().cloned().collect();

    let mut unit_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let go_work_path = repo_root.join("go.work");
    let has_go_work = go_work_path.is_file();

    for res in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                ".git" | ".personal-mcp" | "node_modules" | "target" | "dist" | "build"
            )
        })
    {
        let entry = match res {
            Ok(e) => e,
            Err(err) => {
                let p = err
                    .path()
                    .map(|p| normalize_rel(repo_root, p))
                    .unwrap_or_else(|| "<unknown>".to_string());
                let msg = format!("Error de recorrido en '{}': {}", p, err);
                if !warnings.contains(&msg) {
                    warnings.push(msg);
                }
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        if matches!(
            fname.as_ref(),
            "Cargo.toml"
                | "Cargo.lock"
                | "package.json"
                | "package-lock.json"
                | "yarn.lock"
                | "pnpm-lock.yaml"
                | "go.mod"
                | "go.sum"
        ) {
            if let Some(parent) = entry.path().parent() {
                unit_dirs.insert(parent.to_path_buf());
            }
        }
    }

    let mut manifest_units = Vec::new();
    let mut dependencies = Vec::new();

    for dir_abs in unit_dirs {
        let dir_rel = if dir_abs == repo_root {
            ".".to_string()
        } else {
            normalize_rel(repo_root, &dir_abs)
        };

        let is_local_subcrate = dir_abs != repo_root
            && repo_root.join("Cargo.lock").is_file()
            && !dir_abs.join("Cargo.lock").is_file()
            && dir_abs.join("Cargo.toml").is_file();

        if !is_local_subcrate {
            process_rust_unit(
                repo_root,
                &dir_abs,
                &dir_rel,
                &imports,
                &mut manifest_units,
                &mut dependencies,
                &mut warnings,
            );
        }
        process_npm_unit(
            repo_root,
            &dir_abs,
            &dir_rel,
            &imports,
            &mut manifest_units,
            &mut dependencies,
            &mut warnings,
        );
        process_go_unit(
            repo_root,
            &dir_abs,
            &dir_rel,
            has_go_work,
            &imports,
            &mut manifest_units,
            &mut dependencies,
        );
    }

    dependencies.sort_by(|a, b| {
        a.ecosystem
            .cmp(&b.ecosystem)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.resolved_version.cmp(&b.resolved_version))
            .then_with(|| a.install_path.cmp(&b.install_path))
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.source_file.cmp(&b.source_file))
    });

    let unsupported_lockfiles_detected: Vec<String> = manifest_units
        .iter()
        .flat_map(|u| u.unsupported_lockfiles_detected.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let repo_status = aggregate_repo_status(&manifest_units);

    if has_go_work {
        warnings.push(
            "Workspace go.work detectado: resolución MVS completa de Go no verificada sin ejecutar CLI `go` (lockfile_inventory_status: partial_manifest_only).".to_string(),
        );
    }
    if repo_status == "ambiguous_multiple_lockfiles"
        || manifest_units
            .iter()
            .any(|u| u.lockfile_inventory_status == "ambiguous_multiple_lockfiles")
    {
        warnings.push(
            "Se detectaron lockfiles competidores (ambiguous_multiple_lockfiles): no se asume cuál gobierna la instalación ni se declara pinned_in_lockfile.".to_string(),
        );
    }

    let report = DependencyInventoryReport {
        lockfile_inventory_status: repo_status,
        manifest_units,
        unsupported_lockfiles_detected,
        dependencies,
    };

    (report, warnings)
}
