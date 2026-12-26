use crate::git_util::ensure_line_in_file;
use crate::models::{ProjectProfile, StorageMode};
use std::fs;
use std::path::{Path, PathBuf};

const KNOWN_MANIFESTS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "Dockerfile",
    "Makefile",
];

pub fn detect_manifests(repo_path: &Path) -> Vec<String> {
    KNOWN_MANIFESTS
        .iter()
        .filter(|name| repo_path.join(name).exists())
        .map(|s| s.to_string())
        .collect()
}

/// Picks the home directory: `HOME` if non-empty, else `USERPROFILE` if non-empty, else `None`.
pub fn resolve_home(
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    home.filter(|v| !v.is_empty())
        .or_else(|| userprofile.filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

fn home_dir_env() -> Option<PathBuf> {
    resolve_home(
        std::env::var_os("HOME"),
        std::env::var_os("USERPROFILE"),
    )
}

pub fn default_external_base() -> PathBuf {
    if let Some(home) = home_dir_env() {
        home.join(".personal-mcp").join("projects")
    } else {
        std::env::temp_dir().join("personal-mcp").join("projects")
    }
}

pub fn profile_path_in_repo(repo_path: &Path) -> PathBuf {
    repo_path.join(".personal-mcp").join("profile.json")
}

pub fn external_index_path(canon_repo: &Path) -> PathBuf {
    let key = crate::git_util::sha256_bytes(canon_repo.to_string_lossy().as_bytes());
    let base = if let Some(home) = home_dir_env() {
        home.join(".personal-mcp").join("index")
    } else {
        std::env::temp_dir().join("personal-mcp").join("index")
    };
    base.join(format!("{}.json", key))
}

fn profile_matches_repo(prof: &ProjectProfile, canon_repo: &Path) -> bool {
    match fs::canonicalize(&prof.repo_path) {
        Ok(p) => p == canon_repo,
        Err(_) => Path::new(&prof.repo_path) == canon_repo,
    }
}

fn repo_short_hash(canon_repo: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(canon_repo.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

enum ExternalIndexState {
    NotFound,
    Valid(PathBuf, ProjectProfile),
    InvalidIndex(String),
    ProfileMismatch(String),
}

fn inspect_external_index(canon_repo: &Path) -> ExternalIndexState {
    let idx_path = external_index_path(canon_repo);
    match fs::symlink_metadata(&idx_path) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ExternalIndexState::NotFound;
        }
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Failed to stat external index {}: {}",
                idx_path.display(),
                e
            ));
        }
    }
    let idx_raw = match fs::read_to_string(&idx_path) {
        Ok(s) => s,
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Failed to read external index {}: {}",
                idx_path.display(),
                e
            ));
        }
    };
    let idx_val: serde_json::Value = match serde_json::from_str(&idx_raw) {
        Ok(v) => v,
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Invalid external index JSON {}: {}",
                idx_path.display(),
                e
            ));
        }
    };
    let p = match idx_val.get("profile_path").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s,
        _ => {
            return ExternalIndexState::InvalidIndex(format!(
                "External index {} missing valid 'profile_path'",
                idx_path.display()
            ));
        }
    };
    let pf = PathBuf::from(p);
    match fs::symlink_metadata(&pf) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ExternalIndexState::InvalidIndex(format!(
                "External index {} points to missing profile {}",
                idx_path.display(),
                pf.display()
            ));
        }
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Failed to stat external profile {}: {}",
                pf.display(),
                e
            ));
        }
    }
    let raw = match fs::read_to_string(&pf) {
        Ok(s) => s,
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Failed to read external profile {}: {}",
                pf.display(),
                e
            ));
        }
    };
    let prof: ProjectProfile = match serde_json::from_str(&raw) {
        Ok(p) => p,
        Err(e) => {
            return ExternalIndexState::InvalidIndex(format!(
                "Invalid external profile JSON {}: {}",
                pf.display(),
                e
            ));
        }
    };
    if !profile_matches_repo(&prof, canon_repo) {
        return ExternalIndexState::ProfileMismatch(format!(
            "External profile {} belongs to '{}' rather than '{}'",
            pf.display(),
            prof.repo_path,
            canon_repo.display()
        ));
    }
    match pf.parent() {
        Some(parent) => ExternalIndexState::Valid(parent.to_path_buf(), prof),
        None => ExternalIndexState::InvalidIndex(format!(
            "External profile path {} has no parent directory",
            pf.display()
        )),
    }
}

enum ExternalStoreState {
    NotFound,
    Valid(PathBuf, ProjectProfile),
    Invalid(String),
    Conflicting(PathBuf, PathBuf),
}

fn inspect_legacy_external_profile(canon_repo: &Path) -> ExternalStoreState {
    let project_id = canon_repo
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_string();
    let legacy_dir = default_external_base().join(&project_id);
    let legacy_pf = legacy_dir.join("profile.json");
    match fs::symlink_metadata(&legacy_pf) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ExternalStoreState::NotFound;
        }
        Err(e) => {
            return ExternalStoreState::Invalid(format!(
                "Failed to stat legacy external profile {}: {}",
                legacy_pf.display(),
                e
            ));
        }
    }

    let raw = match fs::read_to_string(&legacy_pf) {
        Ok(s) => s,
        Err(e) => {
            return ExternalStoreState::Invalid(format!(
                "Failed to read legacy external profile {}: {}",
                legacy_pf.display(),
                e
            ));
        }
    };
    let prof: ProjectProfile = match serde_json::from_str(&raw) {
        Ok(p) => p,
        Err(e) => {
            return ExternalStoreState::Invalid(format!(
                "Invalid legacy external profile JSON {}: {}",
                legacy_pf.display(),
                e
            ));
        }
    };
    if profile_matches_repo(&prof, canon_repo) {
        ExternalStoreState::Valid(legacy_dir, prof)
    } else {
        ExternalStoreState::NotFound
    }
}

fn inspect_external_store(canon_repo: &Path) -> ExternalStoreState {
    match inspect_external_index(canon_repo) {
        ExternalIndexState::InvalidIndex(err) | ExternalIndexState::ProfileMismatch(err) => {
            ExternalStoreState::Invalid(err)
        }
        ExternalIndexState::NotFound => inspect_legacy_external_profile(canon_repo),
        ExternalIndexState::Valid(idx_dir, idx_prof) => {
            let project_id = canon_repo
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
                .to_string();
            let legacy_dir = default_external_base().join(&project_id);
            let same_dir = match (fs::canonicalize(&legacy_dir), fs::canonicalize(&idx_dir)) {
                (Ok(a), Ok(b)) => a == b,
                _ => legacy_dir == idx_dir,
            };
            if same_dir {
                return ExternalStoreState::Valid(idx_dir, idx_prof);
            }
            match inspect_legacy_external_profile(canon_repo) {
                ExternalStoreState::NotFound => ExternalStoreState::Valid(idx_dir, idx_prof),
                ExternalStoreState::Invalid(err) => ExternalStoreState::Invalid(err),
                ExternalStoreState::Valid(leg_dir, _) => {
                    ExternalStoreState::Conflicting(idx_dir, leg_dir)
                }
                ExternalStoreState::Conflicting(a, b) => ExternalStoreState::Conflicting(a, b),
            }
        }
    }
}

enum RepoStorageState {
    None,
    InRepoOnly,
    ExternalOnly(PathBuf, ProjectProfile),
    ConflictingStores(String),
    InvalidExternal(String),
    InvalidInRepo(String),
}

fn resolve_repo_storage_state(canon_repo: &Path) -> RepoStorageState {
    let in_repo_profile = profile_path_in_repo(canon_repo);
    let in_repo_exists = match fs::symlink_metadata(&in_repo_profile) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            return RepoStorageState::InvalidInRepo(format!(
                "Failed to stat in-repo profile {}: {}",
                in_repo_profile.display(),
                e
            ));
        }
    };
    let ext_state = inspect_external_store(canon_repo);
    match (in_repo_exists, ext_state) {
        (_, ExternalStoreState::Invalid(err)) => RepoStorageState::InvalidExternal(err),
        (true, ExternalStoreState::Conflicting(dir_a, dir_b)) => {
            RepoStorageState::ConflictingStores(format!(
                "ConflictingStores: repository {} has an in-repo store at {} and multiple external stores at {} and {}. Reconcile or remove conflicting stores before continuing.",
                canon_repo.display(),
                canon_repo.join(".personal-mcp").display(),
                dir_a.display(),
                dir_b.display()
            ))
        }
        (false, ExternalStoreState::Conflicting(dir_a, dir_b)) => {
            RepoStorageState::ConflictingStores(format!(
                "ConflictingStores: repository {} has multiple external stores at {} and {}. Reconcile or remove one store before continuing.",
                canon_repo.display(),
                dir_a.display(),
                dir_b.display()
            ))
        }
        (true, ExternalStoreState::Valid(ext_dir, _)) => {
            RepoStorageState::ConflictingStores(format!(
                "ConflictingStores: repository {} has both an in-repo store at {} and an external store at {}. Reconcile or remove one store before continuing.",
                canon_repo.display(),
                canon_repo.join(".personal-mcp").display(),
                ext_dir.display()
            ))
        }
        (true, ExternalStoreState::NotFound) => RepoStorageState::InRepoOnly,
        (false, ExternalStoreState::Valid(ext_dir, prof)) => {
            RepoStorageState::ExternalOnly(ext_dir, prof)
        }
        (false, ExternalStoreState::NotFound) => RepoStorageState::None,
    }
}

pub fn load_profile_for_repo(repo_path: &Path) -> Result<ProjectProfile, String> {
    let canon_repo = fs::canonicalize(repo_path)
        .map_err(|e| format!("Invalid repo_path {}: {}", repo_path.display(), e))?;

    match resolve_repo_storage_state(&canon_repo) {
        RepoStorageState::InRepoOnly => {
            let in_repo_profile = profile_path_in_repo(&canon_repo);
            let raw = fs::read_to_string(&in_repo_profile)
                .map_err(|e| format!("Failed to read {}: {}", in_repo_profile.display(), e))?;
            let mut prof: ProjectProfile = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid profile JSON: {}", e))?;
            let storage_dir = canon_repo.join(".personal-mcp");
            prof.repo_path = canon_repo.to_string_lossy().to_string();
            prof.storage_dir = storage_dir.to_string_lossy().to_string();
            prof.db_path = storage_dir.join("knowledge.db").to_string_lossy().to_string();
            prof.events_path = storage_dir.join("events.jsonl").to_string_lossy().to_string();
            Ok(prof)
        }
        RepoStorageState::ExternalOnly(_, prof) => Ok(prof),
        RepoStorageState::ConflictingStores(err)
        | RepoStorageState::InvalidExternal(err)
        | RepoStorageState::InvalidInRepo(err) => Err(err),
        RepoStorageState::None => Err(format!(
            "No profile found for {}. Run profile_init first.",
            repo_path.display()
        )),
    }
}

fn infer_project_id(repo_path: &Path, explicit_id: Option<&str>) -> String {
    if let Some(id) = explicit_id.map(str::trim).filter(|s| !s.is_empty()) {
        return id.to_string();
    }

    let pkg = repo_path.join("package.json");
    if let Ok(raw) = fs::read_to_string(&pkg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(name) = val.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                return name.to_string();
            }
        }
    }

    let cargo = repo_path.join("Cargo.toml");
    if let Ok(raw) = fs::read_to_string(&cargo) {
        if let Ok(parsed) = parse_shared_cargo_toml(&raw) {
            if let Some(name) = parsed.package_name {
                return name;
            }
        }
    }

    repo_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_string()
}

pub fn init_or_load_profile(
    repo_path: &Path,
    storage_mode: Option<StorageMode>,
    external_dir: Option<&str>,
    exclude_globs: Vec<String>,
    use_git_info_exclude: bool,
    explicit_project_id: Option<&str>,
    ignore_twins_in_git: bool,
) -> Result<(ProjectProfile, bool), String> {
    let canon_repo = fs::canonicalize(repo_path)
        .map_err(|e| format!("Invalid repo_path {}: {}", repo_path.display(), e))?;

    let (in_repo_exists, existing_external) = match resolve_repo_storage_state(&canon_repo) {
        RepoStorageState::InvalidExternal(err)
        | RepoStorageState::InvalidInRepo(err)
        | RepoStorageState::ConflictingStores(err) => {
            return Err(err);
        }
        RepoStorageState::InRepoOnly => (true, None),
        RepoStorageState::ExternalOnly(dir, prof) => (false, Some((dir, prof))),
        RepoStorageState::None => (false, None),
    };

    if let Some(requested_mode) = &storage_mode {
        match requested_mode {
            StorageMode::InRepo if existing_external.is_some() && !in_repo_exists => {
                let ext_dir = &existing_external.as_ref().unwrap().0;
                return Err(format!(
                    "Repository {} already has an external store at {}. Switching from external to in_repo is rejected to avoid splitting history.",
                    canon_repo.display(),
                    ext_dir.display()
                ));
            }
            StorageMode::External if in_repo_exists && existing_external.is_none() => {
                return Err(format!(
                    "Repository {} already has an in-repo store at {}. Switching from in_repo to external is rejected to avoid splitting history.",
                    canon_repo.display(),
                    canon_repo.join(".personal-mcp").display()
                ));
            }
            _ => {}
        }
    }

    let storage_mode: StorageMode = match storage_mode {
        Some(m) => m,
        None => {
            if in_repo_exists {
                StorageMode::InRepo
            } else if existing_external.is_some() {
                StorageMode::External
            } else {
                StorageMode::InRepo
            }
        }
    };

    let storage_dir = match storage_mode {
        StorageMode::InRepo => canon_repo.join(".personal-mcp"),
        StorageMode::External => {
            if let Some(dir) = external_dir {
                let dir_path = PathBuf::from(dir);
                if let Some((existing_ext_dir, _)) = &existing_external {
                    let same_dir = match (
                        fs::canonicalize(&dir_path),
                        fs::canonicalize(existing_ext_dir),
                    ) {
                        (Ok(a), Ok(b)) => a == b,
                        _ => dir_path == *existing_ext_dir,
                    };
                    if !same_dir {
                        return Err(format!(
                            "Repository {} already has an external store at {}. Changing external_dir to {} is rejected to avoid splitting history.",
                            canon_repo.display(),
                            existing_ext_dir.display(),
                            dir_path.display()
                        ));
                    }
                    existing_ext_dir.clone()
                } else {
                    let candidate_pf = dir_path.join("profile.json");
                    if candidate_pf.exists() {
                        let raw = fs::read_to_string(&candidate_pf).map_err(|e| {
                            format!("Failed to read {}: {}", candidate_pf.display(), e)
                        })?;
                        let existing: ProjectProfile = serde_json::from_str(&raw)
                            .map_err(|e| format!("Invalid external profile JSON: {}", e))?;
                        if !profile_matches_repo(&existing, &canon_repo) {
                            return Err(format!(
                                "external_dir {} already belongs to another repository ({})",
                                dir_path.display(),
                                existing.repo_path
                            ));
                        }
                    }
                    dir_path
                }
            } else if let Some((ext_dir, _)) = existing_external {
                ext_dir
            } else {
                let base_id = infer_project_id(&canon_repo, explicit_project_id);
                let candidate = default_external_base().join(&base_id);
                let candidate_pf = candidate.join("profile.json");
                if candidate_pf.exists() {
                    let matches = fs::read_to_string(&candidate_pf)
                        .ok()
                        .and_then(|raw| serde_json::from_str::<ProjectProfile>(&raw).ok())
                        .map(|existing| profile_matches_repo(&existing, &canon_repo))
                        .unwrap_or(false);
                    if matches {
                        candidate
                    } else {
                        default_external_base()
                            .join(format!("{}-{}", base_id, repo_short_hash(&canon_repo)))
                    }
                } else {
                    candidate
                }
            }
        }
    };

    fs::create_dir_all(&storage_dir)
        .map_err(|e| format!("Failed to create storage_dir {}: {}", storage_dir.display(), e))?;

    let profile_file = storage_dir.join("profile.json");
    let existed = profile_file.exists();
    let now = crate::git_util::now_utc_rfc3339();
    let manifests = detect_manifests(&canon_repo);

    let mut profile = if existed {
        let raw = fs::read_to_string(&profile_file)
            .map_err(|e| format!("Failed to read {}: {}", profile_file.display(), e))?;
        let mut prev: ProjectProfile =
            serde_json::from_str(&raw).map_err(|e| format!("Invalid profile JSON: {}", e))?;
        if let Some(pid) = explicit_project_id {
            let trimmed = pid.trim();
            if !trimmed.is_empty() {
                prev.project_id = trimmed.to_string();
            }
        }
        prev.repo_path = canon_repo.to_string_lossy().to_string();
        prev.storage_mode = storage_mode.clone();
        prev.storage_dir = storage_dir.to_string_lossy().to_string();
        prev.db_path = storage_dir.join("knowledge.db").to_string_lossy().to_string();
        prev.events_path = storage_dir.join("events.jsonl").to_string_lossy().to_string();
        prev.detected_manifests = manifests;
        if !exclude_globs.is_empty() {
            prev.exclude_globs = exclude_globs;
        }
        prev.updated_at = now;
        prev
    } else {
        let project_id = infer_project_id(&canon_repo, explicit_project_id);
        let default_excludes = if exclude_globs.is_empty() {
            vec![
                ".git".into(),
                "target".into(),
                "node_modules".into(),
                "dist".into(),
                "build".into(),
                "coverage".into(),
                ".venv".into(),
                "__pycache__".into(),
                ".personal-mcp".into(),
                "package-lock.json".into(),
                "Cargo.lock".into(),
            ]
        } else {
            exclude_globs
        };

        ProjectProfile {
            project_id,
            repo_path: canon_repo.to_string_lossy().to_string(),
            storage_mode: storage_mode.clone(),
            storage_dir: storage_dir.to_string_lossy().to_string(),
            db_path: storage_dir.join("knowledge.db").to_string_lossy().to_string(),
            events_path: storage_dir.join("events.jsonl").to_string_lossy().to_string(),
            detected_manifests: manifests,
            exclude_globs: default_excludes,
            created_at: now.clone(),
            updated_at: now,
        }
    };

    if profile.storage_mode == StorageMode::InRepo {
        let ignore_target = if use_git_info_exclude && canon_repo.join(".git").is_dir() {
            canon_repo.join(".git").join("info").join("exclude")
        } else {
            canon_repo.join(".gitignore")
        };
        let _ = ensure_line_in_file(&ignore_target, ".personal-mcp/knowledge.db*");
        if use_git_info_exclude {
            let _ = ensure_line_in_file(&ignore_target, ".personal-mcp/");
        }
        if ignore_twins_in_git {
            for pattern in [
                "**/*.ts.md",
                "**/*.tsx.md",
                "**/*.js.md",
                "**/*.jsx.md",
                "**/*.svelte.md",
                "**/*.rs.md",
                "**/*.py.md",
                "**/*.go.md",
            ] {
                let _ = ensure_line_in_file(&ignore_target, pattern);
            }
        }
    }

    profile.repo_path = canon_repo.to_string_lossy().to_string();
    let serialized = serde_json::to_string_pretty(&profile)
        .map_err(|e| format!("Failed to serialize profile: {}", e))?;

    if profile.storage_mode == StorageMode::External {
        let idx_path = external_index_path(&canon_repo);
        let idx_existed = idx_path.exists();
        if let Some(parent) = idx_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Failed to create external index dir {}: {}",
                    parent.display(),
                    e
                )
            })?;
        }
        let idx_json = serde_json::json!({
            "repo_path": profile.repo_path,
            "profile_path": profile_file.to_string_lossy()
        });
        atomic_write_file(&idx_path, idx_json.to_string().as_bytes()).map_err(|e| {
            format!(
                "Failed to write external index {}: {}",
                idx_path.display(),
                e
            )
        })?;

        if let Err(e) = atomic_write_file(&profile_file, serialized.as_bytes()) {
            if !existed && !idx_existed {
                let _ = fs::remove_file(&idx_path);
            }
            return Err(format!("Failed to write {}: {}", profile_file.display(), e));
        }
    } else {
        atomic_write_file(&profile_file, serialized.as_bytes())
            .map_err(|e| format!("Failed to write {}: {}", profile_file.display(), e))?;
    }

    Ok((profile, existed))
}

/// Replaces `target` by writing a temp file in the same directory (`create_new`, `sync_all`)
/// and `fs::rename`-ing it over the target, without pre-deleting the original.
/// Guarantees: on Unix the replacement is atomic and the directory is fsynced best-effort.
/// On Windows atomicity depends on the OS version/filesystem; durability is not guaranteed.
pub fn atomic_write_file(target: &Path, content: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = target.parent().ok_or_else(|| {
        format!(
            "Target path {} has no parent directory for atomic write",
            target.display()
        )
    })?;
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = parent.join(format!(
        ".{}.tmp.{}.{}",
        file_name,
        std::process::id(),
        uuid::Uuid::new_v4()
    ));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(content)?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to stage atomic write {}: {}",
            tmp_path.display(),
            e
        ));
    }

    // std::fs::rename replaces an existing target file on Unix (rename(2)) and Windows
    // (MoveFileExW / SetFileInformationByHandle) without pre-deleting the original file.
    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to atomically rename {} -> {}: {}",
            tmp_path.display(),
            target.display(),
            e
        ));
    }

    // Best effort: the replacement is already installed, so a failure to fsync the parent
    // directory must not be reported as a failed write (nor rolled back).
    let _ = sync_parent_dir(parent);

    Ok(())
}

/// Persists directory entries (the rename) on Unix via fsync of the directory.
/// No-op on Windows, where directories cannot be opened/synced this way; durability
/// there depends on the OS and filesystem and is not guaranteed by this function.
pub fn sync_parent_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanOperation {
    Panoramic,
    AstIndex,
    SupplyChainImports,
    SupplyChainManifests,
}

const ALWAYS_EXCLUDED_DIRS: &[&str] = &[
    ".git",
    ".personal-mcp",
    "node_modules",
    "target",
    "dist",
    "build",
    "coverage",
    ".venv",
    "__pycache__",
];

const PROTECTED_SUPPLY_CHAIN_FILES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "go.mod",
    "go.sum",
    "go.work",
    "pyproject.toml",
    "requirements.txt",
];

#[derive(Debug, Clone)]
pub struct ScopePolicy {
    custom_patterns: Vec<String>,
    panoramic_omitted_files: Vec<String>,
}

impl ScopePolicy {
    pub fn default_policy() -> Self {
        Self {
            custom_patterns: Vec::new(),
            panoramic_omitted_files: vec!["package-lock.json".into(), "Cargo.lock".into()],
        }
    }

    pub fn from_profile(profile: &ProjectProfile) -> Self {
        let mut custom_patterns = Vec::new();
        let mut panoramic_omitted_files = Vec::new();

        for raw in &profile.exclude_globs {
            let norm = raw
                .replace('\\', "/")
                .trim()
                .trim_start_matches("./")
                .trim_end_matches('/')
                .to_string();
            if norm.is_empty() {
                continue;
            }
            if PROTECTED_SUPPLY_CHAIN_FILES.contains(&norm.as_str()) {
                panoramic_omitted_files.push(norm);
            } else {
                custom_patterns.push(norm);
            }
        }

        Self {
            custom_patterns,
            panoramic_omitted_files,
        }
    }

    fn has_glob_meta(pat: &str) -> bool {
        pat.contains('*') || pat.contains('?') || pat.contains('[')
    }

    pub fn should_prune_dir(&self, repo_root: &Path, entry: &walkdir::DirEntry) -> bool {
        if entry.depth() == 0 || !entry.file_type().is_dir() {
            return false;
        }
        let dir_name = entry.file_name().to_string_lossy();
        if ALWAYS_EXCLUDED_DIRS.contains(&dir_name.as_ref()) {
            return true;
        }
        let rel_dir = entry
            .path()
            .strip_prefix(repo_root)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .replace('\\', "/");
        let rel_clean = rel_dir.trim_start_matches("./").trim_end_matches('/');

        for pat in &self.custom_patterns {
            if Self::has_glob_meta(pat) {
                if crate::git_util::glob_matches(pat, rel_clean)
                    || pat
                        .strip_suffix("/**")
                        .is_some_and(|prefix| crate::git_util::glob_matches(prefix, rel_clean))
                {
                    return true;
                }
            } else if pat.contains('/') {
                if rel_clean == pat || rel_clean.starts_with(&format!("{}/", pat)) {
                    return true;
                }
            } else if dir_name.as_ref() == pat {
                return true;
            }
        }

        false
    }

    pub fn should_omit_file(&self, rel_path: &str, op: ScanOperation) -> bool {
        let rel_clean = rel_path
            .replace('\\', "/")
            .trim_start_matches("./")
            .trim_end_matches('/')
            .to_string();
        let file_name = Path::new(&rel_clean)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");

        if op == ScanOperation::SupplyChainManifests
            && PROTECTED_SUPPLY_CHAIN_FILES.contains(&file_name)
        {
            let parent_dir = Path::new(&rel_clean)
                .parent()
                .and_then(|p| p.to_str())
                .unwrap_or("");
            if parent_dir.is_empty() {
                return false;
            }
            if parent_dir
                .split('/')
                .any(|seg| ALWAYS_EXCLUDED_DIRS.contains(&seg))
            {
                return true;
            }
            for pat in &self.custom_patterns {
                if Self::has_glob_meta(pat) {
                    if crate::git_util::glob_matches(pat, parent_dir)
                        || pat
                            .strip_suffix("/**")
                            .is_some_and(|prefix| crate::git_util::glob_matches(prefix, parent_dir))
                    {
                        return true;
                    }
                } else if pat.contains('/') {
                    if parent_dir == *pat || parent_dir.starts_with(&format!("{}/", pat)) {
                        return true;
                    }
                } else if parent_dir.split('/').any(|seg| seg == pat) {
                    return true;
                }
            }
            return false;
        } else {
            if rel_clean
                .split('/')
                .any(|seg| ALWAYS_EXCLUDED_DIRS.contains(&seg))
            {
                return true;
            }
            if self
                .panoramic_omitted_files
                .iter()
                .any(|f| f == file_name || f == &rel_clean)
            {
                return true;
            }
        }

        for pat in &self.custom_patterns {
            if Self::has_glob_meta(pat) {
                if crate::git_util::glob_matches(pat, &rel_clean)
                    || (!pat.contains('/') && crate::git_util::glob_matches(pat, file_name))
                {
                    return true;
                }
            } else if pat.contains('/') {
                if rel_clean == *pat || rel_clean.starts_with(&format!("{}/", pat)) {
                    return true;
                }
            } else if rel_clean.split('/').any(|seg| seg == pat) {
                return true;
            }
        }

        false
    }
}

#[derive(Debug, Clone)]
pub struct SharedCargoDep {
    pub name: String,
    pub section: &'static str,
    pub kind: &'static str,
    pub spec: toml::Value,
    pub version_summary: String,
    pub line: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct SharedCargoManifest {
    pub root_table: toml::map::Map<String, toml::Value>,
    pub package_name: Option<String>,
    pub deps: Vec<SharedCargoDep>,
}

fn extract_toml_key_segment(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((&rest[..end], &rest[end + 1..]));
    }
    if let Some(rest) = s.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some((&rest[..end], &rest[end + 1..]));
    }
    let end = s
        .find(|c: char| c == '.' || c.is_whitespace())
        .unwrap_or(s.len());
    if end == 0 {
        None
    } else {
        Some((&s[..end], &s[end..]))
    }
}

pub fn find_toml_dep_line(raw_text: &str, target_section: &str, dep_key: &str) -> Option<usize> {
    let mut current_section = String::new();

    for (idx, line) in raw_text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && !t.starts_with("[[") {
            if let Some(end) = t.find(']') {
                let hdr = t[1..end].trim();
                if let Some((sec, rest)) = extract_toml_key_segment(hdr) {
                    let rest = rest.trim_start();
                    if sec == target_section {
                        if let Some(after_dot) = rest.strip_prefix('.') {
                            if let Some((sub_key, _)) = extract_toml_key_segment(after_dot) {
                                if sub_key == dep_key {
                                    return Some(idx + 1);
                                }
                            }
                        }
                    }
                }
                current_section = hdr.to_string();
            }
            continue;
        }
        if let Some((lhs, _)) = t.split_once('=') {
            if current_section == target_section {
                if let Some((key, _)) = extract_toml_key_segment(lhs) {
                    if key == dep_key {
                        return Some(idx + 1);
                    }
                }
            } else if current_section.is_empty() {
                if let Some((sec, rest)) = extract_toml_key_segment(lhs) {
                    if sec == target_section {
                        if let Some(after_dot) = rest.trim_start().strip_prefix('.') {
                            if let Some((key, _)) = extract_toml_key_segment(after_dot) {
                                if key == dep_key {
                                    return Some(idx + 1);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn parse_shared_cargo_toml(content: &str) -> Result<SharedCargoManifest, String> {
    let val: toml::Value =
        toml::from_str(content).map_err(|e| format!("TOML inválido en Cargo.toml: {}", e))?;
    let root_table = val
        .as_table()
        .ok_or_else(|| "Cargo.toml no es una tabla TOML válida".to_string())?
        .clone();

    let package_name = root_table
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let mut deps = Vec::new();
    for (section, kind) in [
        ("dependencies", "direct"),
        ("dev-dependencies", "dev"),
        ("build-dependencies", "build"),
    ] {
        if let Some(tbl) = root_table.get(section).and_then(|v| v.as_table()) {
            for (name, spec) in tbl {
                let version_summary = match spec {
                    toml::Value::String(s) => s.clone(),
                    toml::Value::Table(t) => t
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| spec.to_string()),
                    other => other.to_string(),
                };
                let line = find_toml_dep_line(content, section, name);
                deps.push(SharedCargoDep {
                    name: name.clone(),
                    section,
                    kind,
                    spec: spec.clone(),
                    version_summary,
                    line,
                });
            }
        }
    }

    Ok(SharedCargoManifest {
        root_table,
        package_name,
        deps,
    })
}
