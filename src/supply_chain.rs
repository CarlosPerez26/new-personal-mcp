use crate::engine::extract_file_blocks_cached;
use crate::git_util::{current_git_ref, sha256_bytes};
use crate::models::{NextStep, ToolEnvelope};
use crate::profile::load_profile_for_repo;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct UsageSite {
    pub file_path: String,
    pub line: usize,
    pub import_ref: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyEntry {
    pub ecosystem: String,
    pub name: String,
    pub declared_requirement: Option<String>,
    pub checksum_observed: Option<String>,
    pub resolved_version: Option<String>,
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
}

fn normalize_rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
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

    for entry in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                ".git" | ".personal-mcp" | "node_modules" | "target" | "dist" | "build"
            )
        })
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = normalize_rel(repo_root, entry.path());
        let ext = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "rs" | "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" | "go"
        ) {
            continue;
        }
        if let Ok(rep) = extract_file_blocks_cached(repo_root, &rel) {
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
    }

    CollectedImports {
        rust_imports,
        npm_imports,
        go_imports,
    }
}

#[derive(Default)]
struct CargoManifestData {
    package_name: Option<String>,
    lib_name: Option<String>,
    // key = dependency package name (after package = "..." resolution)
    // value = (declared_req, kind, crate_import_names, local_path)
    deps: BTreeMap<String, (Option<String>, String, BTreeSet<String>, Option<String>)>,
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if (t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')) {
        t[1..t.len().saturating_sub(1)].to_string()
    } else {
        t.to_string()
    }
}

fn parse_inline_toml_table(val: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let trimmed = val.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return map;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut depth = 0usize;
    let mut in_str = false;
    let mut start = 0usize;
    let bytes = inner.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_str = !in_str,
            b'[' | b'{' if !in_str => depth += 1,
            b']' | b'}' if !in_str => depth = depth.saturating_sub(1),
            b',' if !in_str && depth == 0 => {
                if let Some((k, v)) = inner[start..i].split_once('=') {
                    map.insert(k.trim().to_string(), unquote(v));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < inner.len() {
        if let Some((k, v)) = inner[start..].split_once('=') {
            map.insert(k.trim().to_string(), unquote(v));
        }
    }
    map
}

fn parse_cargo_toml(content: &str) -> CargoManifestData {
    let mut data = CargoManifestData::default();
    let mut section = String::new();
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((k_raw, v_raw)) = line.split_once('=') else {
            continue;
        };
        let key = unquote(k_raw);
        let val = v_raw.trim();

        if section == "package" && key == "name" {
            data.package_name = Some(unquote(val));
        } else if section == "lib" && key == "name" {
            data.lib_name = Some(unquote(val));
        } else if matches!(
            section.as_str(),
            "dependencies" | "dev-dependencies" | "build-dependencies"
        ) {
            let kind = match section.as_str() {
                "dev-dependencies" => "dev",
                "build-dependencies" => "build",
                _ => "direct",
            };
            if val.starts_with('{') {
                let tbl = parse_inline_toml_table(val);
                let real_pkg = tbl.get("package").cloned().unwrap_or_else(|| key.clone());
                let req = tbl.get("version").cloned();
                let local_path = tbl.get("path").cloned();
                let entry = data
                    .deps
                    .entry(real_pkg.clone())
                    .or_insert_with(|| (req.clone(), kind.to_string(), BTreeSet::new(), local_path.clone()));
                if entry.0.is_none() {
                    entry.0 = req;
                }
                if entry.3.is_none() {
                    entry.3 = local_path;
                }
                if tbl.contains_key("package") {
                    entry.2.insert(key.replace('-', "_"));
                    entry.2.insert(key);
                } else {
                    entry.2.insert(real_pkg.replace('-', "_"));
                }
            } else {
                let req = Some(unquote(val));
                let entry = data
                    .deps
                    .entry(key.clone())
                    .or_insert_with(|| (req, kind.to_string(), BTreeSet::new(), None));
                entry.2.insert(key.replace('-', "_"));
            }
        }
    }
    data
}

struct CargoLockPkg {
    name: String,
    version: String,
    checksum: Option<String>,
    deps: Vec<String>,
    line_start: usize,
    line_end: usize,
}

fn parse_cargo_lock(content: &str) -> Vec<CargoLockPkg> {
    let mut pkgs = Vec::new();
    let mut cur: Option<CargoLockPkg> = None;
    let mut in_deps = false;

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line == "[[package]]" {
            if let Some(mut p) = cur.take() {
                p.line_end = line_no.saturating_sub(1).max(p.line_start);
                pkgs.push(p);
            }
            cur = Some(CargoLockPkg {
                name: String::new(),
                version: String::new(),
                checksum: None,
                deps: Vec::new(),
                line_start: line_no,
                line_end: line_no,
            });
            in_deps = false;
            continue;
        }
        let Some(p) = cur.as_mut() else {
            continue;
        };
        if in_deps {
            if line.starts_with(']') {
                in_deps = false;
                continue;
            }
            let cleaned = line.trim_end_matches(',');
            let item = unquote(cleaned);
            if let Some(dep_name) = item.split_whitespace().next() {
                if !dep_name.is_empty() {
                    p.deps.push(dep_name.to_string());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            match key {
                "name" => p.name = unquote(val),
                "version" => p.version = unquote(val),
                "checksum" => p.checksum = Some(unquote(val)),
                "dependencies" => {
                    if val.starts_with('[') && val.ends_with(']') {
                        let inner = &val[1..val.len() - 1];
                        for part in inner.split(',') {
                            let item = unquote(part);
                            if let Some(dep_name) = item.split_whitespace().next() {
                                if !dep_name.is_empty() {
                                    p.deps.push(dep_name.to_string());
                                }
                            }
                        }
                    } else if val.starts_with('[') {
                        in_deps = true;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(mut p) = cur {
        p.line_end = content.lines().count().max(p.line_start);
        pkgs.push(p);
    }
    pkgs
}

fn resolve_local_cargo_lib_name(unit_dir: &Path, rel_path: &str) -> Option<String> {
    let sub_toml = unit_dir.join(rel_path).join("Cargo.toml");
    let content = fs::read_to_string(sub_toml).ok()?;
    parse_cargo_toml(&content).lib_name
}

fn process_rust_unit(
    repo_root: &Path,
    unit_dir_abs: &Path,
    unit_dir_rel: &str,
    imports: &CollectedImports,
    units_out: &mut Vec<ManifestUnitReport>,
    deps_out: &mut Vec<DependencyEntry>,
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
    let manifest = if has_toml {
        parse_cargo_toml(&String::from_utf8_lossy(&toml_bytes))
    } else {
        CargoManifestData::default()
    };

    let mut lockfiles_detected = Vec::new();
    if has_lock {
        lockfiles_detected.push(lock_rel.clone());
    }

    let unit_status = if has_lock {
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
        notes: vec![],
    });

    if !has_lock {
        for (pkg, (req, kind, mut import_names, local_path)) in manifest.deps {
            if let Some(lp) = &local_path {
                if let Some(lib_name) = resolve_local_cargo_lib_name(unit_dir_abs, lp) {
                    import_names.insert(lib_name);
                }
            }
            let mut sites = Vec::new();
            for iname in &import_names {
                if let Some(found) = imports.rust_imports.get(iname) {
                    sites.extend(found.clone());
                }
            }
            let reach = if !sites.is_empty() {
                "direct_import_observed"
            } else {
                "no_static_import_observed"
            };
            deps_out.push(DependencyEntry {
                ecosystem: "crates.io".to_string(),
                name: pkg,
                declared_requirement: req,
                checksum_observed: None,
                resolved_version: None,
                dependency_kind: kind,
                source_file: toml_rel.clone(),
                line_start: 1,
                line_end: 1,
                file_sha256: toml_sha.clone(),
                lockfile_inventory_status: unit_status.clone(),
                usage_reachability_status: reach.to_string(),
                usage_sites: sites,
                dependency_edges: vec![],
                directives: vec![],
            });
        }
        return;
    }

    let lock_bytes = fs::read(&lock_path).unwrap_or_default();
    let lock_sha = sha256_bytes(&lock_bytes);
    let lock_pkgs = parse_cargo_lock(&String::from_utf8_lossy(&lock_bytes));

    let mut parent_edges: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut children_by_pkg: HashMap<String, Vec<String>> = HashMap::new();
    for p in &lock_pkgs {
        for child in &p.deps {
            children_by_pkg.entry(p.name.clone()).or_default().push(child.clone());
            parent_edges
                .entry(child.clone())
                .or_default()
                .insert(format!("{} -> {}", p.name, child));
        }
    }

    // Classify transitive reachability from Cargo.toml direct roots
    let mut transitive_set: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for root_pkg in manifest.deps.keys() {
        if let Some(children) = children_by_pkg.get(root_pkg) {
            for c in children {
                if !manifest.deps.contains_key(c) && transitive_set.insert(c.clone()) {
                    queue.push_back(c.clone());
                }
            }
        }
    }
    while let Some(cur) = queue.pop_front() {
        if let Some(children) = children_by_pkg.get(&cur) {
            for c in children {
                if !manifest.deps.contains_key(c) && transitive_set.insert(c.clone()) {
                    queue.push_back(c.clone());
                }
            }
        }
    }

    let root_pkg_name = manifest.package_name.as_deref();
    for p in lock_pkgs {
        if root_pkg_name == Some(p.name.as_str()) {
            continue;
        }
        let edges: Vec<String> = parent_edges
            .get(&p.name)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();

        if let Some((req, kind, mut import_names, local_path)) = manifest.deps.get(&p.name).cloned()
        {
            if let Some(lp) = &local_path {
                if let Some(lib_name) = resolve_local_cargo_lib_name(unit_dir_abs, lp) {
                    import_names.insert(lib_name);
                }
            }
            let mut sites = Vec::new();
            for iname in &import_names {
                if let Some(found) = imports.rust_imports.get(iname) {
                    sites.extend(found.clone());
                }
            }
            let reach = if !sites.is_empty() {
                "direct_import_observed"
            } else {
                "no_static_import_observed"
            };
            deps_out.push(DependencyEntry {
                ecosystem: "crates.io".to_string(),
                name: p.name,
                declared_requirement: req,
                checksum_observed: p.checksum,
                resolved_version: Some(p.version),
                dependency_kind: kind,
                source_file: lock_rel.clone(),
                line_start: p.line_start,
                line_end: p.line_end,
                file_sha256: lock_sha.clone(),
                lockfile_inventory_status: unit_status.clone(),
                usage_reachability_status: reach.to_string(),
                usage_sites: sites,
                dependency_edges: edges,
                directives: vec![],
            });
        } else {
            let kind = if transitive_set.contains(&p.name) {
                "transitive"
            } else {
                "unknown"
            };
            deps_out.push(DependencyEntry {
                ecosystem: "crates.io".to_string(),
                name: p.name,
                declared_requirement: None,
                checksum_observed: p.checksum,
                resolved_version: Some(p.version),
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
            });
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

    let unit_status = if lockfiles_detected.len() > 1 {
        "ambiguous_multiple_lockfiles".to_string()
    } else if has_pkg_lock {
        "pinned_in_lockfile".to_string()
    } else if has_yarn || has_pnpm {
        "unsupported_lockfile_format".to_string()
    } else {
        "manifest_only_unpinned".to_string()
    };

    let mut notes = Vec::new();
    if unit_status == "ambiguous_multiple_lockfiles" {
        notes.push(format!(
            "Lockfiles competidores detectados ({}); señal de ambigüedad sin asumir cuál gobierna.",
            lockfiles_detected.join(", ")
        ));
    }

    let pkg_rel = normalize_rel(repo_root, &pkg_json_path);
    let pkg_bytes = fs::read(&pkg_json_path).unwrap_or_default();
    let pkg_sha = sha256_bytes(&pkg_bytes);
    let pkg_val: Value = serde_json::from_slice(&pkg_bytes).unwrap_or(json!({}));

    let mut direct_reqs: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(obj) = pkg_val.get("dependencies").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            direct_reqs.insert(
                k.clone(),
                (v.as_str().unwrap_or("*").to_string(), "direct".to_string()),
            );
        }
    }
    if let Some(obj) = pkg_val.get("devDependencies").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            direct_reqs
                .entry(k.clone())
                .or_insert_with(|| (v.as_str().unwrap_or("*").to_string(), "dev".to_string()));
        }
    }

    units_out.push(ManifestUnitReport {
        unit_dir: unit_dir_rel.to_string(),
        ecosystem: "npm".to_string(),
        manifest_file: if has_pkg { Some(pkg_rel.clone()) } else { None },
        lockfiles_detected,
        lockfile_inventory_status: unit_status.clone(),
        unsupported_lockfiles_detected: unsupported_lockfiles,
        notes,
    });

    let mut lock_versions: BTreeMap<String, (String, Option<String>, bool)> = BTreeMap::new();
    let lock_rel = normalize_rel(repo_root, &pkg_lock_path);
    let lock_bytes = if has_pkg_lock {
        fs::read(&pkg_lock_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let lock_sha = sha256_bytes(&lock_bytes);

    if has_pkg_lock {
        if let Ok(lv) = serde_json::from_slice::<Value>(&lock_bytes) {
            if let Some(pkgs) = lv.get("packages").and_then(|v| v.as_object()) {
                for (k, entry) in pkgs {
                    if k.is_empty() {
                        continue;
                    }
                    let name = k
                        .rsplit("node_modules/")
                        .next()
                        .unwrap_or(k)
                        .to_string();
                    if let Some(ver) = entry.get("version").and_then(|v| v.as_str()) {
                        let integrity = entry
                            .get("integrity")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let is_dev = entry.get("dev").and_then(|v| v.as_bool()).unwrap_or(false);
                        lock_versions
                            .entry(name)
                            .or_insert_with(|| (ver.to_string(), integrity, is_dev));
                    }
                }
            } else if let Some(deps) = lv.get("dependencies").and_then(|v| v.as_object()) {
                for (k, entry) in deps {
                    if let Some(ver) = entry.get("version").and_then(|v| v.as_str()) {
                        let integrity = entry
                            .get("integrity")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let is_dev = entry.get("dev").and_then(|v| v.as_bool()).unwrap_or(false);
                        lock_versions
                            .entry(k.clone())
                            .or_insert_with(|| (ver.to_string(), integrity, is_dev));
                    }
                }
            }
        }
    }

    let allow_resolved = unit_status == "pinned_in_lockfile";
    let mut emitted: HashSet<String> = HashSet::new();

    for (name, (req, kind)) in &direct_reqs {
        emitted.insert(name.clone());
        let (resolved, checksum, src_file, src_sha) = if let Some((ver, integ, _)) = lock_versions.get(name) {
            (
                if allow_resolved { Some(ver.clone()) } else { None },
                integ.clone(),
                lock_rel.clone(),
                lock_sha.clone(),
            )
        } else {
            (None, None, pkg_rel.clone(), pkg_sha.clone())
        };
        let sites = imports.npm_imports.get(name).cloned().unwrap_or_default();
        let reach = if !sites.is_empty() {
            "direct_import_observed"
        } else {
            "no_static_import_observed"
        };
        deps_out.push(DependencyEntry {
            ecosystem: "npm".to_string(),
            name: name.clone(),
            declared_requirement: Some(req.clone()),
            checksum_observed: checksum,
            resolved_version: resolved,
            dependency_kind: kind.clone(),
            source_file: src_file,
            line_start: 1,
            line_end: 1,
            file_sha256: src_sha,
            lockfile_inventory_status: unit_status.clone(),
            usage_reachability_status: reach.to_string(),
            usage_sites: sites,
            dependency_edges: vec![],
            directives: vec![],
        });
    }

    for (name, (ver, integ, is_dev)) in lock_versions {
        if emitted.contains(&name) {
            continue;
        }
        let kind = if is_dev { "dev" } else { "transitive" };
        deps_out.push(DependencyEntry {
            ecosystem: "npm".to_string(),
            name,
            declared_requirement: None,
            checksum_observed: integ,
            resolved_version: if allow_resolved { Some(ver) } else { None },
            dependency_kind: kind.to_string(),
            source_file: lock_rel.clone(),
            line_start: 1,
            line_end: 1,
            file_sha256: lock_sha.clone(),
            lockfile_inventory_status: unit_status.clone(),
            usage_reachability_status: "transitive_or_indirect".to_string(),
            usage_sites: vec![],
            dependency_edges: vec![],
            directives: vec![],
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

    let mut sum_checksums: HashMap<(String, String), String> = HashMap::new();
    if has_sum {
        if let Ok(sum_text) = fs::read_to_string(&sum_path) {
            for line in sum_text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 {
                    let mod_name = parts[0].to_string();
                    let ver = parts[1].trim_end_matches("/go.mod").to_string();
                    let h = parts[2].to_string();
                    sum_checksums.entry((mod_name, ver)).or_insert(h);
                }
            }
        }
    }

    let mut requires: Vec<(String, String, bool, usize)> = Vec::new();
    let mut excludes: Vec<String> = Vec::new();
    let mut replaces: HashMap<String, String> = HashMap::new();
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

        let parse_req_line = |s: &str, lno: usize, ind: bool, out: &mut Vec<(String, String, bool, usize)>| {
            let toks: Vec<&str> = s.split_whitespace().collect();
            if toks.len() >= 2 {
                out.push((toks[0].to_string(), toks[1].to_string(), ind, lno));
            }
        };
        let parse_rep_line = |s: &str, out: &mut HashMap<String, String>| {
            if let Some((lhs, rhs)) = s.split_once("=>") {
                let mod_tok = lhs.split_whitespace().next().unwrap_or("").trim();
                let rhs_trim = rhs.trim();
                if !mod_tok.is_empty() && !rhs_trim.is_empty() {
                    let label = if rhs_trim.starts_with('.') || rhs_trim.starts_with('/') {
                        format!("local_replace_path: {}", rhs_trim)
                    } else {
                        format!("replace_target: {}", rhs_trim)
                    };
                    out.insert(mod_tok.to_string(), label);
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
        let checksum = sum_checksums.get(&(name.clone(), ver.clone())).cloned();
        let mut directives = Vec::new();
        if let Some(rep) = replaces.get(&name) {
            directives.push(rep.clone());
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
            "no_static_import_observed"
        };
        deps_out.push(DependencyEntry {
            ecosystem: "Go".to_string(),
            name,
            declared_requirement: Some(ver),
            checksum_observed: checksum,
            resolved_version: None,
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

    let imports = collect_source_imports(repo_root);

    let mut unit_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let go_work_path = repo_root.join("go.work");
    let has_go_work = go_work_path.is_file();

    for entry in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                ".git" | ".personal-mcp" | "node_modules" | "target" | "dist" | "build"
            )
        })
        .filter_map(|e| e.ok())
    {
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
            let rel = normalize_rel(repo_root, &dir_abs);
            // Skip nested sub-crates inside crates/ if parent already has Cargo.lock, unless they have their own Cargo.lock or package.json/go.mod
            let _ = Component::Normal("".as_ref());
            rel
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
            );
        }
        process_npm_unit(
            repo_root,
            &dir_abs,
            &dir_rel,
            &imports,
            &mut manifest_units,
            &mut dependencies,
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
            .then_with(|| a.source_file.cmp(&b.source_file))
    });

    let unsupported_lockfiles_detected: Vec<String> = manifest_units
        .iter()
        .flat_map(|u| u.unsupported_lockfiles_detected.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let repo_status = aggregate_repo_status(&manifest_units);

    let mut warnings = Vec::new();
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
