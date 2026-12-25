use crate::blocks::{extract_file_blocks, extract_file_blocks_from_bytes, FileBlocksReport};
use crate::git_util::{current_git_ref, sha256_file, sha256_line_range};
use crate::models::{
    BlockSpec, DiscrepancyInput, EvidenceInput, NextStep, RelationInput, StorageMode, ToolEnvelope,
};
use crate::profile::{init_or_load_profile, load_profile_for_repo};
use crate::scanner::run_panoramic_scan;
use crate::storage::KnowledgeStore;
use crate::twin::{sync_all_twins, sync_twin};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

const AST_MEM_CACHE_MAX_ENTRIES: usize = 2048;
const AST_MEM_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;

struct CacheEntry {
    sha: String,
    report: FileBlocksReport,
    approx_bytes: usize,
    last_tick: u64,
}

struct AstMemCache {
    entries: HashMap<(String, String), CacheEntry>,
    lru_order: VecDeque<((String, String), u64)>,
    total_bytes: usize,
    tick: u64,
}

impl AstMemCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
            total_bytes: 0,
            tick: 0,
        }
    }

    fn remove_key(&mut self, key: &(String, String)) {
        if let Some(old) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
        }
    }

    fn compact_lru_if_needed(&mut self) {
        let limit = self.entries.len().saturating_mul(2).max(64);
        if self.lru_order.len() <= limit {
            return;
        }
        let mut live: Vec<((String, String), u64)> = self
            .entries
            .iter()
            .map(|(k, v)| (k.clone(), v.last_tick))
            .collect();
        live.sort_by_key(|(_, t)| *t);
        self.lru_order = live.into_iter().collect();
    }

    fn get_if_fresh(&mut self, key: &(String, String), sha: &str) -> Option<FileBlocksReport> {
        let is_match = self
            .entries
            .get(key)
            .is_some_and(|e| e.sha == sha);
        if !is_match {
            return None;
        }
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        let rep = {
            let entry = self.entries.get_mut(key)?;
            entry.last_tick = t;
            entry.report.clone()
        };
        self.lru_order.push_back((key.clone(), t));
        self.compact_lru_if_needed();
        Some(rep)
    }

    fn insert_bounded(
        &mut self,
        key: (String, String),
        sha: String,
        report: FileBlocksReport,
        approx_bytes: usize,
        max_entries: usize,
        max_bytes: usize,
    ) {
        if approx_bytes > max_bytes || max_entries == 0 {
            self.remove_key(&key);
            return;
        }
        self.remove_key(&key);
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        self.total_bytes = self.total_bytes.saturating_add(approx_bytes);
        self.entries.insert(
            key.clone(),
            CacheEntry {
                sha,
                report,
                approx_bytes,
                last_tick: t,
            },
        );
        self.lru_order.push_back((key, t));

        while self.entries.len() > max_entries || self.total_bytes > max_bytes {
            let Some((old_k, old_t)) = self.lru_order.pop_front() else {
                break;
            };
            if self.entries.get(&old_k).is_some_and(|e| e.last_tick == old_t) {
                self.remove_key(&old_k);
            }
        }
        self.compact_lru_if_needed();
    }
}

fn estimate_report_bytes(rep: &FileBlocksReport) -> usize {
    let mut bytes = std::mem::size_of::<FileBlocksReport>()
        + rep.analyzer.capacity()
        + rep.file_path.capacity()
        + rep.file_sha256.capacity()
        + rep.reference_extraction_status.capacity();
    for b in &rep.blocks {
        bytes += std::mem::size_of::<crate::blocks::ExtractedBlock>()
            + b.symbol.capacity()
            + b.symbol_identity.capacity()
            + b.kind.capacity()
            + b.node_type.capacity()
            + b.parent_symbol.as_ref().map_or(0, |s| s.capacity())
            + b.visibility.as_ref().map_or(0, |s| s.capacity())
            + b.block_sha256.capacity()
            + b.signature.capacity();
    }
    for sr in &rep.static_references {
        bytes += std::mem::size_of::<crate::ast::StaticReference>()
            + sr.from_ref.capacity()
            + sr.to_ref.capacity()
            + sr.epistemic_origin.capacity()
            + sr.semantic_type.capacity()
            + sr.resolution_status.capacity()
            + sr.target_identity.as_ref().map_or(0, |s| s.capacity());
        for ib in &sr.import_bindings {
            bytes += std::mem::size_of::<crate::ast::ImportBinding>()
                + ib.imported_name.capacity()
                + ib.local_alias.capacity();
        }
    }
    for u in &rep.unresolved_items {
        bytes += std::mem::size_of::<crate::ast::UnresolvedItem>()
            + u.category.capacity()
            + u.detail.capacity();
    }
    for s in &rep.unresolved {
        bytes += std::mem::size_of::<String>() + s.capacity();
    }
    bytes
}

fn ast_mem_cache() -> &'static Mutex<AstMemCache> {
    static CACHE: OnceLock<Mutex<AstMemCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(AstMemCache::new()))
}

fn ast_cache_key(repo_root: &Path, rel_path: &str) -> (String, String) {
    let canonical_repo = std::fs::canonicalize(repo_root)
        .unwrap_or_else(|_| repo_root.to_path_buf())
        .to_string_lossy()
        .to_string();
    let normalized_rel = rel_path.replace('\\', "/");
    let normalized_rel = normalized_rel.trim_start_matches("./").to_string();
    (canonical_repo, normalized_rel)
}

pub(crate) fn extract_file_blocks_cached(repo_root: &Path, rel_path: &str) -> Result<FileBlocksReport, String> {
    let key = ast_cache_key(repo_root, rel_path);

    let full = match crate::git_util::resolve_safe_read_path(repo_root, rel_path) {
        Ok(p) => p,
        Err(e) => {
            if let Ok(mut guard) = ast_mem_cache().lock() {
                guard.remove_key(&key);
            }
            return Err(e);
        }
    };

    let bytes = match std::fs::read(&full) {
        Ok(b) => b,
        Err(e) => {
            if let Ok(mut guard) = ast_mem_cache().lock() {
                guard.remove_key(&key);
            }
            return Err(format!("Failed to read {}: {}", rel_path, e));
        }
    };
    let sha = crate::git_util::sha256_bytes(&bytes);

    if let Ok(mut guard) = ast_mem_cache().lock() {
        if let Some(rep) = guard.get_if_fresh(&key, &sha) {
            return Ok(rep);
        }
    }

    let rep = extract_file_blocks_from_bytes(rel_path, &bytes, sha.clone());
    let approx_bytes = estimate_report_bytes(&rep);
    if let Ok(mut guard) = ast_mem_cache().lock() {
        guard.insert_bounded(
            key,
            sha,
            rep.clone(),
            approx_bytes,
            AST_MEM_CACHE_MAX_ENTRIES,
            AST_MEM_CACHE_MAX_BYTES,
        );
    }
    Ok(rep)
}

pub fn tool_definitions() -> Value {
    let mut tools = json!([
        {
            "name": "profile_init",
            "description": "Inicializa o carga el perfil declarativo del proyecto (.personal-mcp/profile.json), detecta manifiestos y configura exclusiones para knowledge.db.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string", "description": "Ruta al repositorio objetivo" },
                    "project_id": { "type": "string", "description": "Identificador opcional del proyecto (por defecto se infiere de package.json/Cargo.toml)" },
                    "storage_mode": { "type": "string", "enum": ["in_repo", "external"], "default": "in_repo" },
                    "external_dir": { "type": "string", "description": "Ruta externa opcional si storage_mode=external" },
                    "exclude_globs": { "type": "array", "items": { "type": "string" } },
                    "use_git_info_exclude": { "type": "boolean", "default": false },
                    "ignore_twins_in_git": { "type": "boolean", "default": false, "description": "Ignora *.md en Git (excepto README.md y docs/) para conservar solo events.jsonl" }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "context_resume",
            "description": "Recupera el contexto previo de investigación reconstruyendo SQLite desde events.jsonl si hace falta, detectando archivos modificados (stale) y devolviendo el estado vigente y siguientes pasos.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string", "description": "Ruta al repositorio objetivo" },
                    "session_id": { "type": "string", "description": "ID opcional de sesión" }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "panoramic_scan",
            "description": "Escaneo determinista inicial del repositorio: manifiestos, puntos de entrada, tests, hashes SHA-256 y zonas omitidas/no resueltas.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "max_files": { "type": "integer", "default": 200 },
                    "include_tests": { "type": "boolean", "default": true }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "dependency_inventory",
            "description": "Inventario determinista 100% offline de dependencias (Cargo, npm, Go) desde lockfiles/manifiestos, con alcanzabilidad AST en código fuente y aristas transitivas.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string", "description": "Ruta al repositorio objetivo" }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "dependency_audit",
            "description": "Auditoría opt-in de vulnerabilidades (OSV.dev, CISA KEV, FIRST EPSS u offline_bundle) sobre el inventario de dependencias de 4A, con aislamiento por fuente y solo lectura sobre events.jsonl.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string", "description": "Ruta al repositorio objetivo" },
                    "sources": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["osv", "cisa_kev", "epss", "offline_bundle"] },
                        "description": "Fuentes explícitas a consultar"
                    },
                    "advisory_bundle_path": { "type": "string", "description": "Ruta relativa al bundle JSON offline de advisories" },
                    "advisory_bundle_sha256": { "type": "string", "description": "SHA-256 esperado del bundle offline" },
                    "timeout_ms": { "type": "integer", "default": 10000 },
                    "max_response_bytes": { "type": "integer", "default": 16777216 }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "inspect_blocks",
            "description": "Extrae de forma determinista los bloques de código (funciones, métodos, clases, bloques Svelte) de un archivo o de todo el proyecto con líneas exactas y SHA-256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "file_path": { "type": "string", "description": "Archivo relativo a inspeccionar; si se omite, extrae bloques de todos los archivos fuente." },
                    "max_files": { "type": "integer", "default": 100, "description": "Límite de archivos fuente por lote cuando se omite file_path" },
                    "offset": { "type": "integer", "default": 0, "description": "Desplazamiento para paginar lotes en repositorios grandes" }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "record_claim",
            "description": "Registra evidencia directa y una afirmación canónica por bloque (con ficha block_spec, procedencia, relaciones o discrepancias) en events.jsonl y SQLite.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "session_id": { "type": "string" },
                    "claim_id": { "type": "string", "description": "Opcional para actualizar una afirmación existente" },
                    "dimension": { "type": "string" },
                    "statement": { "type": "string" },
                    "epistemic_kind": { "type": "string", "enum": ["direct_evidence", "architectural_inference"] },
                    "status": { "type": "string", "enum": ["evidence_collected", "analyzed", "hypothesis_pending", "verified", "stale", "invalidated"] },
                    "confidence": { "type": "number", "default": 0.9 },
                    "block_spec": {
                        "type": "object",
                        "description": "Ficha técnica rigurosa del bloque: responsabilidad, parámetros, retorno, lógica/invariantes, modelo de ejecución, efectos secundarios, recuperación ante fallos y auditoría.",
                        "properties": {
                            "responsibility": { "type": "string" },
                            "inputs": { "type": "string" },
                            "outputs": { "type": "string" },
                            "logic_and_invariants": { "type": "string" },
                            "execution_model": { "type": "string" },
                            "side_effects": { "type": "string" },
                            "failure_recovery": { "type": "string" },
                            "audit_notes": { "type": "string" }
                        }
                    },
                    "evidence": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "file_path": { "type": "string" },
                                "line_start": { "type": "integer" },
                                "line_end": { "type": "integer" },
                                "symbol": { "type": "string" },
                                "summary": { "type": "string" },
                                "analyzer": { "type": "string" }
                            },
                            "required": ["file_path", "summary"]
                        }
                    },
                    "relations": { "type": "array" },
                    "discrepancy": { "type": "object" }
                },
                "required": ["repo_path", "dimension", "statement", "epistemic_kind", "status", "evidence"]
            }
        },
        {
            "name": "twin_sync",
            "description": "Genera o audita el archivo gemelo <archivo>.md en prosa desde las afirmaciones canónicas vigentes (o todos los archivos fuente con sync_all=true), verificando integridad SHA-256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "target_file": { "type": "string" },
                    "sync_all": { "type": "boolean", "default": false },
                    "check_only": { "type": "boolean", "default": false }
                },
                "required": ["repo_path"]
            }
        },
        {
            "name": "expand_context",
            "description": "Navega progresivamente el grafo de relaciones, dependencias, invocadores y afirmaciones canónicas a partir de un símbolo, archivo o claim_id con límites explícitos.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "target": { "type": "string", "description": "claim_id, symbol_identity, file_path o nombre de símbolo" },
                    "direction": { "type": "string", "enum": ["outgoing", "incoming", "both"], "default": "both" },
                    "depth": { "type": "integer", "default": 1, "minimum": 1, "maximum": 2 },
                    "max_nodes": { "type": "integer", "default": 50 },
                    "max_relations": { "type": "integer", "default": 100 },
                    "epistemic_filter": { "type": "string", "enum": ["static_reference", "runtime_observed", "semantic_inference"] },
                    "include_stale": { "type": "boolean", "default": true },
                    "max_scan_files": { "type": "integer", "default": 200, "description": "Límite de archivos fuente para índice AST inter-archivo (1..=500)" }
                },
                "required": ["repo_path", "target"]
            }
        }
    ]);
    if let Some(arr) = tools.as_array_mut() {
        arr.extend(crate::stage2b::stage2b_tool_definitions());
    }
    tools
}

pub fn dispatch_tool(tool_name: &str, args: &Value) -> Result<ToolEnvelope, String> {
    match tool_name {
        "profile_init" => handle_profile_init(args),
        "context_resume" => handle_context_resume(args),
        "panoramic_scan" => handle_panoramic_scan(args),
        "inspect_blocks" => handle_inspect_blocks(args),
        "record_claim" => handle_record_claim(args),
        "twin_sync" => handle_twin_sync(args),
        "expand_context" => handle_expand_context(args),
        "resolve_discrepancy" => crate::stage2b::handle_resolve_discrepancy(args),
        "spec_record" => crate::stage2b::handle_spec_record(args),
        "spec_query" => crate::stage2b::handle_spec_query(args),
        "dependency_inventory" => crate::supply_chain::handle_dependency_inventory(args),
        "dependency_audit" => crate::supply_chain_audit::handle_dependency_audit(args),
        _ => Err(format!("Unknown tool: {}", tool_name)),
    }
}

fn require_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Missing required string argument '{}'", key))
}

fn handle_profile_init(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let repo_path = Path::new(repo_path_str);

    let mode = match args.get("storage_mode").and_then(|v| v.as_str()) {
        Some("external") => StorageMode::External,
        _ => StorageMode::InRepo,
    };
    let external_dir = args.get("external_dir").and_then(|v| v.as_str());
    let explicit_project_id = args.get("project_id").and_then(|v| v.as_str());
    let use_git_info_exclude = args
        .get("use_git_info_exclude")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let ignore_twins_in_git = args
        .get("ignore_twins_in_git")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let exclude_globs: Vec<String> = args
        .get("exclude_globs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let (profile, existed) = init_or_load_profile(
        repo_path,
        mode,
        external_dir,
        exclude_globs,
        use_git_info_exclude,
        explicit_project_id,
        ignore_twins_in_git,
    )?;
    let (store, rebuilt) = KnowledgeStore::open_and_sync(&profile)?;
    let events_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM history_events", [], |r| r.get(0))
        .unwrap_or(0);
    let git_ref = current_git_ref(Path::new(&profile.repo_path));

    let next_steps = if events_count > 0 {
        vec![NextStep {
            tool: "context_resume".into(),
            reason: "Existen eventos previos registrados; recupera el estado vigente y detecta cambios (stale).".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        }]
    } else {
        vec![NextStep {
            tool: "panoramic_scan".into(),
            reason: "Proyecto nuevo sin historial previo; ejecuta un reconocimiento panorámico determinista.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path, "max_files": 200, "include_tests": true }),
        }]
    };

    Ok(ToolEnvelope {
        ok: true,
        tool: "profile_init".into(),
        project_id: profile.project_id.clone(),
        git_ref,
        data: json!({
            "profile": profile,
            "existed": existed,
            "db_rebuilt_from_events": rebuilt,
            "existing_events": events_count
        }),
        next_steps,
        warnings: vec![],
    })
}

fn handle_context_resume(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, rebuilt) = KnowledgeStore::open_and_sync(&profile)?;
    let git_ref = current_git_ref(Path::new(&profile.repo_path));

    let newly_stale = store.detect_and_mark_stale(&profile, &git_ref)?;
    let summary = store.resume_summary()?;

    let repo_root = Path::new(&profile.repo_path);
    let missing_twins: Vec<String> = summary["twin_projections"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t["twin_path"].as_str())
                .filter(|tp| !repo_root.join(tp).exists() && !Path::new(tp).exists())
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();

    let mut next_steps = Vec::new();
    if !newly_stale.is_empty() {
        next_steps.push(NextStep {
            tool: "panoramic_scan".into(),
            reason: "Se detectaron archivos modificados (stale); reescanea para obtener hashes y estructura actual.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        });
    } else if !missing_twins.is_empty() {
        next_steps.push(NextStep {
            tool: "twin_sync".into(),
            reason: format!(
                "{} gemelos .md no están en disco; puedes regenerarlos bajo demanda desde events.jsonl.",
                missing_twins.len()
            ),
            suggested_args: json!({ "repo_path": profile.repo_path, "sync_all": true }),
        });
    } else if summary["total_events"].as_i64().unwrap_or(0) == 0 {
        next_steps.push(NextStep {
            tool: "panoramic_scan".into(),
            reason: "Aún no hay investigaciones registradas; inicia con un escaneo panorámico.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        });
    } else {
        next_steps.push(NextStep {
            tool: "record_claim".into(),
            reason: "Contexto restaurado; continúa registrando evidencia/afirmaciones o sincroniza un gemelo .md.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        });
    }

    Ok(ToolEnvelope {
        ok: true,
        tool: "context_resume".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "db_rebuilt_from_events": rebuilt,
            "newly_marked_stale": newly_stale,
            "missing_twins_on_disk": missing_twins,
            "summary": summary
        }),
        next_steps,
        warnings: if newly_stale.is_empty() {
            vec![]
        } else {
            vec![format!(
                "{} elementos pasaron a estado stale por cambios en archivos fuente.",
                newly_stale.len()
            )]
        },
    })
}

fn handle_panoramic_scan(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let max_files = args.get("max_files").and_then(|v| v.as_u64()).unwrap_or(200) as usize;
    let include_tests = args
        .get("include_tests")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let git_ref = current_git_ref(Path::new(&profile.repo_path));

    let report = run_panoramic_scan(&profile, max_files, include_tests)?;
    let repo_root = Path::new(&profile.repo_path);
    let system_surface = crate::scanner::extract_system_surface(repo_root, &report);
    let test_gaps = crate::scanner::compute_test_gaps(repo_root, &report, &store);

    let session_id = format!("panoramic-{}", Uuid::new_v4());
    let first_target = report
        .entry_points
        .first()
        .cloned()
        .or_else(|| report.files.first().map(|f| f.path.clone()));

    let next_steps = if let Some(target) = &first_target {
        vec![NextStep {
            tool: "inspect_blocks".into(),
            reason: format!(
                "Extrae los bloques sintácticos de '{}' (o omite file_path para extraer todos) antes de documentar cada bloque con record_claim.",
                target
            ),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "file_path": target
            }),
        }]
    } else {
        vec![]
    };

    store.record_event(
        &session_id,
        "session",
        &session_id,
        "created",
        json!({
            "mode": "panoramic",
            "goal": "Reconocimiento panorámico inicial",
            "success_criteria": "Identificar manifiestos, puntos de entrada y pruebas",
            "status": "completed",
            "next_steps": next_steps
        }),
        &git_ref,
    )?;

    store.record_event(
        &session_id,
        "system_surface",
        "latest",
        "scanned",
        serde_json::to_value(&system_surface).unwrap_or(json!({})),
        &git_ref,
    )?;

    let mut data_val = serde_json::to_value(&report).unwrap_or(json!({}));
    if let Some(obj) = data_val.as_object_mut() {
        obj.insert(
            "system_surface".into(),
            serde_json::to_value(&system_surface).unwrap_or(json!({})),
        );
        obj.insert(
            "test_gaps".into(),
            serde_json::to_value(&test_gaps).unwrap_or(json!([])),
        );
    }

    let mut warnings = Vec::new();
    if !report.unresolved.is_empty() {
        warnings.push(format!(
            "{} elementos no resueltos en el escaneo.",
            report.unresolved.len()
        ));
    }
    if let Some(tw) = &system_surface.truncation_warning {
        warnings.push(tw.clone());
    }

    Ok(ToolEnvelope {
        ok: true,
        tool: "panoramic_scan".into(),
        project_id: profile.project_id,
        git_ref,
        data: data_val,
        next_steps,
        warnings,
    })
}

fn handle_inspect_blocks(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    let file_path_opt = args.get("file_path").and_then(|v| v.as_str());
    let max_files = args.get("max_files").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
    let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    let mut reports = Vec::new();
    let mut warnings = Vec::new();
    let mut total_candidate_files = 1usize;
    let mut omitted_files = 0usize;
    let mut has_more = false;
    let mut next_offset: Option<usize> = None;

    if let Some(fp) = file_path_opt {
        let rep = extract_file_blocks_cached(repo_root, fp)?;
        for w in &rep.unresolved {
            warnings.push(format!("{}: {}", fp, w));
        }
        reports.push(rep);
    } else {
        let scan = run_panoramic_scan(&profile, 10_000, true)?;
        let candidates: Vec<_> = scan
            .files
            .into_iter()
            .filter(|f| {
                f.role_hint != "manifest"
                    && f.role_hint != "documentation"
                    && !crate::blocks::is_framework_or_config_file(&f.path)
            })
            .collect();

        total_candidate_files = candidates.len();
        let start = offset.min(total_candidate_files);
        let end = start.saturating_add(max_files).min(total_candidate_files);
        omitted_files = total_candidate_files.saturating_sub(end);
        has_more = omitted_files > 0;
        if has_more {
            next_offset = Some(end);
            warnings.push(format!(
                "Inspección parcial: {} archivos omitidos tras offset {} (total candidatos: {}). Usa offset={} para continuar.",
                omitted_files, start, total_candidate_files, end
            ));
        }

        for f in &candidates[start..end] {
            let rep = extract_file_blocks_cached(repo_root, &f.path)?;
            for w in &rep.unresolved {
                warnings.push(format!("{}: {}", f.path, w));
            }
            reports.push(rep);
        }
    }

    let total_blocks: usize = reports.iter().map(|r| r.blocks.len()).sum();
    let first_hint = reports
        .iter()
        .find_map(|r| r.blocks.first().map(|b| (r.file_path.clone(), b.clone())));

    let mut next_steps = Vec::new();
    if let Some((fp, blk)) = first_hint {
        next_steps.push(NextStep {
            tool: "record_claim".into(),
            reason: format!(
                "Inspecciona el bloque '{}' (L{}-L{}) de '{}' y registra evidencia recolectada (evidence_collected) antes de promoverla a analyzed/verified.",
                blk.symbol, blk.line_start, blk.line_end, fp
            ),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "dimension": "capabilities",
                "epistemic_kind": "direct_evidence",
                "status": "evidence_collected",
                "evidence": [{
                    "file_path": fp,
                    "line_start": blk.line_start,
                    "line_end": blk.line_end,
                    "symbol": blk.symbol,
                    "summary": "..."
                }],
                "block_spec": {
                    "responsibility": "...",
                    "inputs": "...",
                    "outputs": "...",
                    "logic_and_invariants": "...",
                    "execution_model": "sync",
                    "side_effects": "...",
                    "failure_recovery": "..."
                }
            }),
        });
    }
    if let Some(noff) = next_offset {
        next_steps.push(NextStep {
            tool: "inspect_blocks".into(),
            reason: format!("Continúa extrayendo el siguiente lote desde offset {}.", noff),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "offset": noff,
                "max_files": max_files
            }),
        });
    }

    Ok(ToolEnvelope {
        ok: true,
        tool: "inspect_blocks".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "files_inspected": reports.len(),
            "total_candidate_files": total_candidate_files,
            "omitted_files": omitted_files,
            "has_more": has_more,
            "next_offset": next_offset,
            "total_blocks": total_blocks,
            "files": reports
        }),
        next_steps,
        warnings,
    })
}

fn handle_record_claim(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let dimension = require_str(args, "dimension")?;
    let statement = require_str(args, "statement")?;
    let epistemic_kind = require_str(args, "epistemic_kind")?;
    if !matches!(epistemic_kind, "direct_evidence" | "architectural_inference") {
        return Err(format!(
            "Invalid epistemic_kind '{}': expected 'direct_evidence' or 'architectural_inference'",
            epistemic_kind
        ));
    }
    let status = require_str(args, "status")?;
    if !matches!(
        status,
        "evidence_collected"
            | "analyzed"
            | "hypothesis_pending"
            | "verified"
            | "stale"
            | "invalidated"
    ) {
        return Err(format!("Invalid status '{}'", status));
    }
    let confidence = args.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.9);
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("targeted-session");

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    let ev_val = args
        .get("evidence")
        .ok_or_else(|| "Missing required 'evidence' array".to_string())?;
    let evidences: Vec<EvidenceInput> =
        serde_json::from_value(ev_val.clone()).map_err(|e| format!("Invalid evidence: {}", e))?;
    if evidences.is_empty() {
        return Err("At least one evidence entry is required for provenance".to_string());
    }

    let mut evidence_ids = Vec::new();
    let mut primary_file = String::new();
    for ev in &evidences {
        if primary_file.is_empty() {
            primary_file = ev.file_path.clone();
        }
        let full_path = crate::git_util::resolve_safe_read_path(repo_root, &ev.file_path)?;
        let file_sha = sha256_file(&full_path)?;
        let block_sha = match (ev.line_start, ev.line_end) {
            (Some(s), Some(e)) => Some(sha256_line_range(&full_path, s, e)?),
            _ => None,
        };
        let mut resolved_symbol_identity = ev.symbol_identity.clone();
        if resolved_symbol_identity.is_none() {
            if let Some(sym) = &ev.symbol {
                if let Ok(rep) = extract_file_blocks(repo_root, &ev.file_path) {
                    let matches: Vec<_> = rep
                        .blocks
                        .into_iter()
                        .filter(|b| b.symbol == *sym || b.symbol.ends_with(&format!(".{}", sym)))
                        .collect();
                    if matches.len() == 1 {
                        resolved_symbol_identity = Some(matches[0].symbol_identity.clone());
                    }
                }
            }
        }
        let ev_id = format!("ev-{}", Uuid::new_v4());
        store.record_event(
            session_id,
            "evidence",
            &ev_id,
            "created",
            json!({
                "file_path": ev.file_path,
                "symbol": ev.symbol,
                "symbol_identity": resolved_symbol_identity,
                "line_start": ev.line_start,
                "line_end": ev.line_end,
                "file_sha256": file_sha,
                "block_sha256": block_sha,
                "analyzer": ev.analyzer.clone().unwrap_or_else(|| "agent_reading".into()),
                "summary": ev.summary
            }),
            &git_ref,
        )?;
        evidence_ids.push(ev_id);
    }

    let block_spec: Option<BlockSpec> = match args.get("block_spec") {
        Some(v) if !v.is_null() => Some(
            serde_json::from_value(v.clone())
                .map_err(|e| format!("Invalid block_spec: {}", e))?,
        ),
        _ => None,
    };

    let claim_id = args
        .get("claim_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("clm-{}", Uuid::new_v4()));

    store.record_event(
        session_id,
        "claim",
        &claim_id,
        "upserted",
        json!({
            "dimension": dimension,
            "statement": statement,
            "epistemic_kind": epistemic_kind,
            "status": status,
            "confidence": confidence,
            "evidence_ids": evidence_ids,
            "block_spec": block_spec
        }),
        &git_ref,
    )?;

    if let Some(rels_val) = args.get("relations") {
        if !rels_val.is_null() {
            let rels: Vec<RelationInput> = serde_json::from_value(rels_val.clone())
                .map_err(|e| format!("Invalid relations: {}", e))?;
            for r in rels {
                if !matches!(
                    r.epistemic_origin.as_str(),
                    "static_reference" | "runtime_observed" | "semantic_inference"
                ) {
                    return Err(format!(
                        "Invalid relation epistemic_origin '{}'",
                        r.epistemic_origin
                    ));
                }
                let rel_id = format!("rel-{}", Uuid::new_v4());
                store.record_event(
                    session_id,
                    "relation",
                    &rel_id,
                    "created",
                    json!({
                        "from_ref": r.from_ref,
                        "to_ref": r.to_ref,
                        "epistemic_origin": r.epistemic_origin,
                        "semantic_type": r.semantic_type,
                        "evidence_id": evidence_ids.first()
                    }),
                    &git_ref,
                )?;
            }
        }
    }

    if let Some(disc_val) = args.get("discrepancy") {
        if !disc_val.is_null() {
            let disc: DiscrepancyInput = serde_json::from_value(disc_val.clone())
                .map_err(|e| format!("Invalid discrepancy: {}", e))?;
            if !matches!(
                disc.kind.as_str(),
                "contradiction" | "ambiguity" | "dead_code"
            ) {
                return Err(format!("Invalid discrepancy kind '{}'", disc.kind));
            }
            let disc_id = format!("disc-{}", Uuid::new_v4());
            store.record_event(
                session_id,
                "discrepancy",
                &disc_id,
                "created",
                json!({
                    "kind": disc.kind,
                    "claim_a_id": claim_id,
                    "claim_b_id": disc.claim_b_id,
                    "description": disc.description,
                    "status": "open"
                }),
                &git_ref,
            )?;
        }
    }

    let next_steps = vec![NextStep {
        tool: "twin_sync".into(),
        reason: format!(
            "Proyecta o actualiza el gemelo auditable para '{}' con la nueva afirmación.",
            primary_file
        ),
        suggested_args: json!({
            "repo_path": profile.repo_path,
            "target_file": primary_file,
            "check_only": false
        }),
    }];

    Ok(ToolEnvelope {
        ok: true,
        tool: "record_claim".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "claim_id": claim_id,
            "evidence_ids": evidence_ids,
            "status": status
        }),
        next_steps,
        warnings: vec![],
    })
}

fn handle_twin_sync(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_str(args, "repo_path")?;
    let sync_all = args
        .get("sync_all")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let check_only = args
        .get("check_only")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let git_ref = current_git_ref(Path::new(&profile.repo_path));

    if sync_all {
        let res = sync_all_twins(&profile, &mut store, &git_ref, check_only)?;
        return Ok(ToolEnvelope {
            ok: true,
            tool: "twin_sync".into(),
            project_id: profile.project_id,
            git_ref,
            data: res,
            next_steps: vec![NextStep {
                tool: "context_resume".into(),
                reason: "Gemelos sincronizados en lote; consulta el estado global del proyecto.".into(),
                suggested_args: json!({ "repo_path": profile.repo_path }),
            }],
            warnings: vec![],
        });
    }

    let target_file = require_str(args, "target_file")?;
    let res = sync_twin(&profile, &mut store, target_file, &git_ref, check_only)?;
    let is_stale = res["validity"].as_str() == Some("stale");

    let next_steps = if is_stale {
        vec![NextStep {
            tool: "record_claim".into(),
            reason: "El gemelo está stale; reevalúa el bloque modificado y actualiza su afirmación canónica.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path, "evidence": [{ "file_path": target_file, "summary": "..." }] }),
        }]
    } else {
        vec![NextStep {
            tool: "context_resume".into(),
            reason: "Gemelo sincronizado; consulta el estado global del proyecto para elegir el siguiente objetivo.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        }]
    };

    Ok(ToolEnvelope {
        ok: true,
        tool: "twin_sync".into(),
        project_id: profile.project_id,
        git_ref,
        data: res,
        next_steps,
        warnings: if is_stale {
            vec!["Gemelo marcado como stale por cambios en el código fuente o afirmaciones pendientes.".into()]
        } else {
            vec![]
        },
    })
}

fn filter_fallback_seed_files(
    profile: &crate::models::ProjectProfile,
    mut seed_vec: Vec<String>,
    max_scan_files: usize,
) -> (Vec<String>, bool, usize) {
    let policy = crate::profile::ScopePolicy::from_profile(profile);
    seed_vec.retain(|sf| !policy.should_omit_file(sf, crate::profile::ScanOperation::AstIndex));
    let mut ast_scan_truncated = false;
    let mut ast_files_omitted = 0;
    if seed_vec.len() > max_scan_files {
        ast_scan_truncated = true;
        ast_files_omitted = seed_vec.len() - max_scan_files;
        seed_vec.truncate(max_scan_files);
    }
    (seed_vec, ast_scan_truncated, ast_files_omitted)
}

fn handle_expand_context(args: &Value) -> Result<ToolEnvelope, String> {
    use std::collections::{BTreeMap, HashSet, VecDeque};

    let repo_path_str = require_str(args, "repo_path")?;
    let target = require_str(args, "target")?;
    let direction = args
        .get("direction")
        .and_then(|v| v.as_str())
        .unwrap_or("both");
    if !matches!(direction, "outgoing" | "incoming" | "both") {
        return Err(format!(
            "direction inválido '{}': debe ser 'outgoing', 'incoming' o 'both'",
            direction
        ));
    }
    let depth_limit = args
        .get("depth")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .clamp(1, 2) as usize;
    let max_nodes = args
        .get("max_nodes")
        .and_then(|v| v.as_u64())
        .unwrap_or(50)
        .clamp(1, 500) as usize;
    let max_relations = args
        .get("max_relations")
        .and_then(|v| v.as_u64())
        .unwrap_or(100)
        .clamp(1, 1000) as usize;
    let epistemic_filter = args.get("epistemic_filter").and_then(|v| v.as_str());
    let include_stale = args
        .get("include_stale")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    // Load stored relations and claims
    let mut rstmt = store
        .conn
        .prepare("SELECT from_ref, to_ref, epistemic_origin, semantic_type FROM relations")
        .map_err(|e| format!("relations query error: {}", e))?;
    let mut all_edges: Vec<(String, String, String, String, String)> = rstmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                "stored_relation".to_string(),
            ))
        })
        .map_err(|e| format!("relations map error: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    drop(rstmt);

    // Load claims joined with evidence for symbol/file matching and staleness tracking
    let mut cstmt = store
        .conn
        .prepare(
            "SELECT c.id, c.dimension, c.statement, c.epistemic_kind, c.status, e.file_path, e.symbol
             FROM claims c
             LEFT JOIN claim_evidence ce ON ce.claim_id = c.id
             LEFT JOIN evidence e ON e.id = ce.evidence_id",
        )
        .map_err(|e| format!("claims query error: {}", e))?;
    let claim_rows: Vec<(String, String, String, String, String, Option<String>, Option<String>)> =
        cstmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .map_err(|e| format!("claims map error: {}", e))?
            .filter_map(|r| r.ok())
            .collect();
    drop(cstmt);

    let max_scan_files = args
        .get("max_scan_files")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .clamp(1, 500) as usize;

    // Determine seed files for AST static_references enrichment (file target, symbol_identity, or claim_id)
    let mut resolved_file_target: Option<String> = None;
    let mut seed_files: HashSet<String> = HashSet::new();
    if crate::git_util::resolve_safe_read_path(repo_root, target).is_ok() {
        resolved_file_target = Some(target.to_string());
        seed_files.insert(target.to_string());
    } else if let Some(file_prefix) = target.split("::").next() {
        if !file_prefix.is_empty()
            && target.contains("::")
            && crate::git_util::resolve_safe_read_path(repo_root, file_prefix).is_ok()
        {
            seed_files.insert(file_prefix.to_string());
        }
    }
    for (cid, _dim, _stmt, _ekind, _status, fp, _sym) in &claim_rows {
        if cid == target {
            if let Some(f) = fp {
                if crate::git_util::resolve_safe_read_path(repo_root, f).is_ok() {
                    seed_files.insert(f.clone());
                }
            }
        }
    }

    // Build bounded cross-file AST index (seed_files first + AST-supported repo files up to max_scan_files)
    let mut seed_vec: Vec<String> = seed_files.iter().cloned().collect();
    seed_vec.sort();
    let mut scan_warnings: Vec<String> = Vec::new();
    let (scan_files, ast_scan_truncated, ast_files_omitted): (Vec<String>, bool, usize) =
        match crate::scanner::enumerate_ast_candidates(&profile, &seed_vec, max_scan_files) {
            Ok(enum_res) => {
                for u in enum_res.unresolved {
                    scan_warnings.push(format!("Incidencia en enumeración AST: {}", u));
                }
                (enum_res.files, enum_res.truncated, enum_res.omitted_ast)
            }
            Err(e) => {
                scan_warnings.push(format!("Error al enumerar archivos AST del repositorio: {}", e));
                filter_fallback_seed_files(&profile, seed_vec, max_scan_files)
            }
        };
    let ast_files_scanned = scan_files.len();

    let mut all_symbol_pairs: Vec<(String, String)> = Vec::new();
    let mut symbol_visibility: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    let mut raw_static_refs: Vec<crate::ast::StaticReference> = Vec::new();
    let mut imports_by_file: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut ts_bindings_by_file: std::collections::HashMap<
        String,
        Vec<(String, Vec<crate::ast::ImportBinding>)>,
    > = std::collections::HashMap::new();
    let mut reexports_by_file: std::collections::HashMap<
        String,
        Vec<(String, Vec<crate::ast::ImportBinding>)>,
    > = std::collections::HashMap::new();
    let mut local_exports_by_file: std::collections::HashMap<
        String,
        Vec<crate::ast::ImportBinding>,
    > = std::collections::HashMap::new();
    let mut go_package_by_file: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut go_imports_by_file: std::collections::HashMap<
        String,
        Vec<(String, Vec<crate::ast::ImportBinding>)>,
    > = std::collections::HashMap::new();
    let mut file_ref_status: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut ts_instance_bindings_by_file: std::collections::HashMap<
        String,
        std::collections::HashMap<String, String>,
    > = std::collections::HashMap::new();

    for sf in &scan_files {
        if let Ok(rep) = extract_file_blocks_cached(repo_root, sf) {
            file_ref_status.insert(sf.clone(), rep.reference_extraction_status.clone());
            for b in rep.blocks {
                symbol_visibility.insert(b.symbol_identity.clone(), b.visibility);
                all_symbol_pairs.push((b.symbol, b.symbol_identity));
            }
            for sr in &rep.static_references {
                if sr.semantic_type == "imports" {
                    imports_by_file
                        .entry(sf.clone())
                        .or_default()
                        .push(sr.to_ref.clone());
                    if sf.ends_with(".go") {
                        go_imports_by_file
                            .entry(sf.clone())
                            .or_default()
                            .push((sr.to_ref.clone(), sr.import_bindings.clone()));
                    } else if !sr.import_bindings.is_empty() {
                        ts_bindings_by_file
                            .entry(sf.clone())
                            .or_default()
                            .push((sr.to_ref.clone(), sr.import_bindings.clone()));
                    }
                } else if sr.semantic_type == "instance_binding" {
                    let entry = ts_instance_bindings_by_file.entry(sf.clone()).or_default();
                    for b in &sr.import_bindings {
                        entry.insert(b.local_alias.clone(), b.imported_name.clone());
                    }
                } else if sr.semantic_type == "reexports" {
                    reexports_by_file
                        .entry(sf.clone())
                        .or_default()
                        .push((sr.to_ref.clone(), sr.import_bindings.clone()));
                } else if sr.semantic_type == "local_exports" {
                    local_exports_by_file
                        .entry(sf.clone())
                        .or_default()
                        .extend(sr.import_bindings.clone());
                } else if sr.semantic_type == "package_decl" {
                    go_package_by_file.insert(sf.clone(), sr.to_ref.clone());
                }
            }
            raw_static_refs.extend(rep.static_references);
        }
    }

    let is_ts_js_file = |p: &str| -> bool {
        Path::new(p)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs"
                )
            })
            .unwrap_or(false)
    };

    let ts_resolve_matching_files =
        |from_file: &str,
         module_spec: &str,
         candidate_files_set: &std::collections::HashSet<&str>|
         -> Vec<String> {
            if !module_spec.starts_with('.') {
                return Vec::new();
            }
            let from_dir = Path::new(from_file).parent().unwrap_or_else(|| Path::new(""));
            let mut norm_parts: Vec<String> = from_dir
                .components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(s) => Some(s.to_string_lossy().to_string()),
                    _ => None,
                })
                .collect();
            for seg in module_spec.split('/') {
                match seg {
                    "" | "." => {}
                    ".." => {
                        norm_parts.pop();
                    }
                    other => norm_parts.push(other.to_string()),
                }
            }
            let base = norm_parts.join("/");
            let exts = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];
            let mut out = Vec::new();
            let mut push_if_present = |cand: String| {
                if candidate_files_set.contains(cand.as_str()) && !out.contains(&cand) {
                    out.push(cand);
                }
            };
            push_if_present(base.clone());
            if let Some(stem) = base.strip_suffix(".js").or_else(|| base.strip_suffix(".jsx")) {
                for ext in ["ts", "tsx", "mts", "cts"] {
                    push_if_present(format!("{}.{}", stem, ext));
                }
            }
            for ext in exts {
                push_if_present(format!("{}.{}", base, ext));
                push_if_present(format!("{}/index.{}", base, ext));
            }
            out
        };

    let mut candidate_files_set: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut symbols_by_file: std::collections::HashMap<&str, Vec<(&str, &str)>> =
        std::collections::HashMap::new();
    let mut symbol_identity_set: std::collections::HashSet<&str> =
        std::collections::HashSet::new();
    for (sym, id) in &all_symbol_pairs {
        symbol_identity_set.insert(id.as_str());
        if let Some(tf) = id.split("::").next() {
            candidate_files_set.insert(tf);
            symbols_by_file
                .entry(tf)
                .or_default()
                .push((sym.as_str(), id.as_str()));
        }
    }

    let has_rust_cross_file_evidence = |from_file: &str, to_file: &str, callee: &str| -> bool {
        let simple_callee = callee.rsplit(&['.', ':'][..]).next().unwrap_or(callee);
        let to_stem = Path::new(to_file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let to_mod_stem = if to_stem == "mod" {
            Path::new(to_file)
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or(to_stem)
        } else {
            to_stem
        };
        if callee.contains("::") {
            let prefix_hits_mod = !to_mod_stem.is_empty()
                && callee.split("::").any(|seg| seg == to_mod_stem);
            if prefix_hits_mod {
                return true;
            }
        }
        if let Some(imps) = imports_by_file.get(from_file) {
            for imp in imps {
                let imp_tokens: Vec<&str> = imp
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .filter(|s| !s.is_empty())
                    .collect();
                if imp_tokens.contains(&simple_callee)
                    || (!to_mod_stem.is_empty() && imp_tokens.contains(&to_mod_stem))
                {
                    return true;
                }
            }
        }
        false
    };

    fn resolve_ts_exported_in_file(
        target_file: &str,
        wanted_name: &str,
        is_default: bool,
        symbols_by_file: &std::collections::HashMap<&str, Vec<(&str, &str)>>,
        candidate_files_set: &std::collections::HashSet<&str>,
        symbol_visibility: &std::collections::HashMap<String, Option<String>>,
        local_exports_by_file: &std::collections::HashMap<String, Vec<crate::ast::ImportBinding>>,
        reexports_by_file: &std::collections::HashMap<
            String,
            Vec<(String, Vec<crate::ast::ImportBinding>)>,
        >,
        ts_resolve_matching_files: &dyn Fn(
            &str,
            &str,
            &std::collections::HashSet<&str>,
        ) -> Vec<String>,
        visited: &mut std::collections::HashSet<String>,
    ) -> Vec<String> {
        if !visited.insert(target_file.to_string()) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(file_syms) = symbols_by_file.get(target_file) {
            for &(sym, id) in file_syms {
                let vis = symbol_visibility.get(id).and_then(|v| v.as_deref());
                if is_default {
                    if vis == Some("export_default") {
                        out.push(id.to_string());
                    }
                } else if sym == wanted_name && matches!(vis, Some("export") | Some("export_default")) {
                    out.push(id.to_string());
                }
            }
        }
        if !is_default {
            if let Some(lexps) = local_exports_by_file.get(target_file) {
                if let Some(file_syms) = symbols_by_file.get(target_file) {
                    for b in lexps {
                        if b.local_alias == wanted_name {
                            for &(sym, id) in file_syms {
                                if sym == b.imported_name && !out.iter().any(|x| x == id) {
                                    out.push(id.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(reexps) = reexports_by_file.get(target_file) {
            for (spec, bs) in reexps {
                let next_files = ts_resolve_matching_files(target_file, spec, candidate_files_set);
                for nf in next_files {
                    for b in bs {
                        if b.is_namespace && b.imported_name == "*" {
                            // In JS/TS, export * NEVER re-exports default
                            if !is_default {
                                out.extend(resolve_ts_exported_in_file(
                                    &nf,
                                    wanted_name,
                                    false,
                                    symbols_by_file,
                                    candidate_files_set,
                                    symbol_visibility,
                                    local_exports_by_file,
                                    reexports_by_file,
                                    ts_resolve_matching_files,
                                    visited,
                                ));
                            }
                        } else if !is_default && b.local_alias == wanted_name {
                            let next_is_def = b.imported_name == "default";
                            out.extend(resolve_ts_exported_in_file(
                                &nf,
                                &b.imported_name,
                                next_is_def,
                                symbols_by_file,
                                candidate_files_set,
                                symbol_visibility,
                                local_exports_by_file,
                                reexports_by_file,
                                ts_resolve_matching_files,
                                visited,
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    let resolve_ts_symbol_in_file =
        |from_file: &str, sym_expr: &str| -> Option<String> {
            if let Some(mod_entries) = ts_bindings_by_file.get(from_file) {
                if let Some((ns, member)) = sym_expr.split_once('.') {
                    let mut candidates: Vec<String> = Vec::new();
                    for (spec, bs) in mod_entries {
                        if bs.iter().any(|b| b.is_namespace && b.local_alias == ns) {
                            let matched_files =
                                ts_resolve_matching_files(from_file, spec, &candidate_files_set);
                            for tf in matched_files {
                                let mut vis_set = HashSet::new();
                                candidates.extend(resolve_ts_exported_in_file(
                                    &tf,
                                    member,
                                    false,
                                    &symbols_by_file,
                                    &candidate_files_set,
                                    &symbol_visibility,
                                    &local_exports_by_file,
                                    &reexports_by_file,
                                    &ts_resolve_matching_files,
                                    &mut vis_set,
                                ));
                            }
                        }
                    }
                    if candidates.len() == 1 {
                        return Some(candidates[0].clone());
                    }
                } else {
                    let mut candidates: Vec<String> = Vec::new();
                    for (spec, bs) in mod_entries {
                        for b in bs {
                            if !b.is_namespace && b.local_alias == sym_expr {
                                let matched_files =
                                    ts_resolve_matching_files(from_file, spec, &candidate_files_set);
                                let is_def = b.imported_name == "default";
                                for tf in matched_files {
                                    let mut vis_set = HashSet::new();
                                    candidates.extend(resolve_ts_exported_in_file(
                                        &tf,
                                        &b.imported_name,
                                        is_def,
                                        &symbols_by_file,
                                        &candidate_files_set,
                                        &symbol_visibility,
                                        &local_exports_by_file,
                                        &reexports_by_file,
                                        &ts_resolve_matching_files,
                                        &mut vis_set,
                                    ));
                                }
                            }
                        }
                    }
                    if candidates.len() == 1 {
                        return Some(candidates[0].clone());
                    }
                }
            }
            None
        };

    for sr in raw_static_refs {
        if matches!(
            sr.semantic_type.as_str(),
            "package_decl" | "reexports" | "local_exports" | "instance_binding"
        ) {
            continue;
        }
        let (res_status, edge_to) = if let Some(tid) = sr.target_identity {
            (sr.resolution_status, tid)
        } else if matches!(sr.semantic_type.as_str(), "calls" | "instantiates") {
            let from_file = sr.from_ref.split("::").next().unwrap_or("");
            if is_ts_js_file(from_file) {
                let mut resolved_ts = resolve_ts_symbol_in_file(from_file, &sr.to_ref);
                if resolved_ts.is_none() && sr.semantic_type == "calls" {
                    if let Some((obj_var, member)) = sr.to_ref.split_once('.') {
                        if let Some(class_expr) = ts_instance_bindings_by_file
                            .get(from_file)
                            .and_then(|m| m.get(obj_var))
                        {
                            let class_tid = resolve_ts_symbol_in_file(from_file, class_expr)
                                .or_else(|| {
                                    let same_file_id =
                                        format!("{}::{}#class", from_file, class_expr);
                                    if symbol_identity_set.contains(same_file_id.as_str()) {
                                        Some(same_file_id)
                                    } else {
                                        None
                                    }
                                });
                            if let Some(ctid) = class_tid {
                                if let Some((target_file, class_part)) = ctid.split_once("::") {
                                    let class_name =
                                        class_part.split('#').next().unwrap_or(class_part);
                                    let method_tid = format!(
                                        "{}::{}.{}#method",
                                        target_file, class_name, member
                                    );
                                    if symbol_identity_set.contains(method_tid.as_str()) {
                                        resolved_ts = Some(method_tid);
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(tid) = resolved_ts {
                    ("resolved_static".to_string(), tid)
                } else {
                    (sr.resolution_status, sr.to_ref)
                }
            } else {
                let (cross_st, cross_tid) =
                    crate::ast::resolve_target_identity_pairs(&sr.to_ref, &all_symbol_pairs);
                if let Some(tid) = cross_tid {
                    let to_file = tid.split("::").next().unwrap_or("");
                    let ok_evidence = if from_file == to_file {
                        true
                    } else if from_file.ends_with(".go") && to_file.ends_with(".go") {
                        let same_pkg = Path::new(from_file).parent() == Path::new(to_file).parent()
                            && go_package_by_file.get(from_file).is_some()
                            && go_package_by_file.get(from_file) == go_package_by_file.get(to_file);
                        let imported_pkg = if let Some((recv, _)) = sr.to_ref.split_once('.') {
                            let to_pkg = go_package_by_file.get(to_file).map(|s| s.as_str());
                            go_imports_by_file
                                .get(from_file)
                                .map(|imps| {
                                    imps.iter().any(|(imp_path, bs)| {
                                        let imp_stem = Path::new(imp_path)
                                            .file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("");
                                        let alias_matches = bs.iter().any(|b| b.local_alias == recv);
                                        let stem_matches = imp_stem == recv && bs.is_empty();
                                        (alias_matches || stem_matches)
                                            && (to_pkg == Some(imp_stem)
                                                || Path::new(to_file)
                                                    .parent()
                                                    .and_then(|p| p.file_name())
                                                    .and_then(|s| s.to_str())
                                                    == Some(imp_stem))
                                    })
                                })
                                .unwrap_or(false)
                        } else {
                            false
                        };
                        same_pkg || imported_pkg
                    } else {
                        has_rust_cross_file_evidence(from_file, to_file, &sr.to_ref)
                    };
                    if ok_evidence {
                        (cross_st, tid)
                    } else {
                        (sr.resolution_status, sr.to_ref)
                    }
                } else {
                    (sr.resolution_status, sr.to_ref)
                }
            }
        } else {
            (sr.resolution_status, sr.to_ref)
        };
        all_edges.push((
            sr.from_ref,
            edge_to,
            sr.epistemic_origin,
            sr.semantic_type,
            res_status,
        ));
    }

    // Check explicit disambiguation for bare symbol names
    let is_qualified = target.contains("::") || target.starts_with("clm-") || resolved_file_target.is_some();
    if !is_qualified {
        let mut candidates: BTreeMap<String, Value> = BTreeMap::new();
        for (cid, _dim, stmt, _ekind, status, fp, sym) in &claim_rows {
            if sym.as_deref() == Some(target) {
                let ref_id = format!("{}::{}", fp.as_deref().unwrap_or(""), target);
                candidates.entry(ref_id.clone()).or_insert_with(|| {
                    json!({
                        "target_ref": ref_id,
                        "claim_id": cid,
                        "status": status,
                        "statement": stmt
                    })
                });
            }
        }
        if candidates.len() > 1 {
            let cand_list: Vec<Value> = candidates.into_values().collect();
            return Ok(ToolEnvelope {
                ok: true,
                tool: "expand_context".into(),
                project_id: profile.project_id,
                git_ref,
                data: json!({
                    "target": target,
                    "ambiguous": true,
                    "candidates": cand_list
                }),
                next_steps: vec![NextStep {
                    tool: "expand_context".into(),
                    reason: "El símbolo coincide con múltiples ubicaciones; selecciona el target_ref exacto.".into(),
                    suggested_args: json!({
                        "repo_path": profile.repo_path,
                        "target": cand_list[0]["target_ref"]
                    }),
                }],
                warnings: vec![format!("Ambigüedad explícita: '{}' coincide con {} candidatos.", target, cand_list.len())],
            });
        }
    }

    // Resolve seed refs from target (claim_id -> file::symbol, file_path -> file + its symbols, or symbol_identity)
    let mut seed_refs: Vec<String> = vec![target.to_string()];
    for (cid, _dim, _stmt, _ekind, _status, fp, sym) in &claim_rows {
        if cid == target {
            if let (Some(f), Some(s)) = (fp, sym) {
                seed_refs.push(format!("{}::{}", f, s));
            }
        } else if fp.as_deref() == Some(target) {
            if let Some(s) = sym {
                seed_refs.push(format!("{}::{}", target, s));
            }
        }
    }

    // Deduplicate and sort edges deterministically
    let mut seen_edges: HashSet<(String, String, String, String)> = HashSet::new();
    let mut deduped_edges: Vec<(String, String, String, String, String)> = Vec::new();
    for (from_r, to_r, ep, sem, res_st) in all_edges {
        if let Some(ef) = epistemic_filter {
            if ep != ef {
                continue;
            }
        }
        if seen_edges.insert((from_r.clone(), to_r.clone(), sem.clone(), ep.clone())) {
            deduped_edges.push((from_r, to_r, ep, sem, res_st));
        }
    }
    deduped_edges.sort();

    let node_matches = |edge_ref: &str, node: &str| -> bool {
        edge_ref == node
            || edge_ref.starts_with(&format!("{}::", node))
            || edge_ref.starts_with(&format!("{}#", node))
            || (!node.contains("::") && edge_ref.ends_with(&format!("::{}", node)))
    };

    let mut visited: HashSet<String> = HashSet::new();
    let mut emitted_edges: HashSet<(String, String, String, String)> = HashSet::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    let mut collected_nodes: Vec<Value> = Vec::new();
    let mut collected_edges: Vec<Value> = Vec::new();
    let mut unresolved_refs: Vec<String> = Vec::new();
    let mut truncated = false;

    for s in &seed_refs {
        if visited.insert(s.clone()) && collected_nodes.len() < max_nodes {
            queue.push_back((s.clone(), 0));
            collected_nodes.push(json!({ "ref": s, "depth": 0 }));
        }
    }

    let mut stale_exact: HashSet<String> = HashSet::new();
    let mut stale_files: HashSet<String> = HashSet::new();
    for (cid, _dim, _stmt, _ekind, status, fp, sym) in &claim_rows {
        if status == "stale" {
            stale_exact.insert(cid.clone());
            if let Some(f) = fp {
                if let Some(s) = sym {
                    stale_exact.insert(format!("{}::{}", f, s));
                } else {
                    stale_files.insert(f.clone());
                }
            }
        }
    }
    let ref_is_stale = |r: &str| -> bool {
        let file_part = r.split("::").next().unwrap_or(r);
        let sym_part = r
            .split("::")
            .nth(1)
            .map(|s| s.split('#').next().unwrap_or(s));
        stale_exact.contains(r)
            || sym_part
                .map(|sp| stale_exact.contains(&format!("{}::{}", file_part, sp)))
                .unwrap_or(false)
            || stale_files.contains(file_part)
    };

    while let Some((curr, d)) = queue.pop_front() {
        if d >= depth_limit {
            continue;
        }
        for (from_r, to_r, ep, sem, res_st) in &deduped_edges {
            let match_out = (direction == "outgoing" || direction == "both") && node_matches(from_r, &curr);
            let match_in = (direction == "incoming" || direction == "both") && node_matches(to_r, &curr);
            if !match_out && !match_in {
                continue;
            }
            let edge_stale = ref_is_stale(from_r) || ref_is_stale(to_r);
            if !include_stale && edge_stale {
                continue;
            }
            if !emitted_edges.insert((from_r.clone(), to_r.clone(), sem.clone(), ep.clone())) {
                continue;
            }
            if collected_edges.len() >= max_relations {
                truncated = true;
                break;
            }
            collected_edges.push(json!({
                "from_ref": from_r,
                "to_ref": to_r,
                "epistemic_origin": ep,
                "semantic_type": sem,
                "resolution_status": res_st,
                "stale": edge_stale,
                "depth": d + 1
            }));
            if res_st == "detected" && !unresolved_refs.contains(to_r) {
                unresolved_refs.push(to_r.clone());
            }

            let next_node = if match_out { to_r } else { from_r };
            if !visited.contains(next_node) {
                if collected_nodes.len() >= max_nodes {
                    truncated = true;
                } else {
                    visited.insert(next_node.clone());
                    collected_nodes.push(json!({ "ref": next_node, "depth": d + 1 }));
                    queue.push_back((next_node.clone(), d + 1));
                }
            }
        }
        if truncated {
            break;
        }
    }

    // Collect related claims for visited nodes
    let mut related_claims: Vec<Value> = Vec::new();
    let mut seen_claims: HashSet<String> = HashSet::new();
    for (cid, dim, stmt, ekind, status, fp, sym) in &claim_rows {
        if !include_stale && status == "stale" {
            continue;
        }
        let ref_str = match (fp, sym) {
            (Some(f), Some(s)) => format!("{}::{}", f, s),
            (Some(f), None) => f.clone(),
            _ => String::new(),
        };
        let matches_any = cid == target
            || visited
                .iter()
                .any(|v| v == cid || (!ref_str.is_empty() && (node_matches(&ref_str, v) || node_matches(v, &ref_str))));
        if matches_any && seen_claims.insert(cid.clone()) {
            related_claims.push(json!({
                "claim_id": cid,
                "dimension": dim,
                "statement": stmt,
                "epistemic_kind": ekind,
                "status": status,
                "file_path": fp,
                "symbol": sym
            }));
        }
    }

    let target_file_rel = target.split("::").next().unwrap_or(target);
    let target_ref_status = file_ref_status.get(target_file_rel).cloned().or_else(|| {
        if repo_root.join(target_file_rel).is_file() {
            extract_file_blocks_cached(repo_root, target_file_rel)
                .ok()
                .map(|r| r.reference_extraction_status)
        } else {
            None
        }
    });

    let mut out_warnings = scan_warnings;
    if target_ref_status.as_deref() == Some("not_supported_for_references") {
        out_warnings.push(format!(
            "El archivo '{}' no soporta extracción de referencias estáticas (reference_extraction_status: not_supported_for_references).",
            target_file_rel
        ));
    }
    if truncated {
        out_warnings.push(format!(
            "Expansión truncada por límite (max_nodes={}, max_relations={}).",
            max_nodes, max_relations
        ));
    }
    if ast_scan_truncated {
        out_warnings.push(format!(
            "Escaneo AST inter-archivo acotado a {} archivos (max_scan_files={}, omitidos={}); una referencia no resuelta puede deberse al truncamiento.",
            ast_files_scanned, max_scan_files, ast_files_omitted
        ));
    }

    Ok(ToolEnvelope {
        ok: true,
        tool: "expand_context".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "target": target,
            "direction": direction,
            "depth": depth_limit,
            "truncated": truncated,
            "reference_extraction_status": target_ref_status,
            "ast_files_scanned": ast_files_scanned,
            "ast_files_omitted": ast_files_omitted,
            "ast_scan_truncated": ast_scan_truncated,
            "nodes": collected_nodes,
            "relations": collected_edges,
            "claims": related_claims,
            "unresolved_refs": unresolved_refs
        }),
        next_steps: vec![NextStep {
            tool: "record_claim".into(),
            reason: "Registra nuevas afirmaciones o relaciones verificadas sobre los nodos descubiertos.".into(),
            suggested_args: json!({ "repo_path": profile.repo_path }),
        }],
        warnings: out_warnings,
    })
}

#[cfg(test)]
mod ast_cache_tests {
    use super::*;
    use crate::git_util::sha256_bytes;

    fn dummy_report(path: &str, bytes: &[u8]) -> FileBlocksReport {
        let sha = sha256_bytes(bytes);
        extract_file_blocks_from_bytes(path, bytes, sha)
    }

    #[test]
    fn lru_order_stays_bounded_under_repeated_hits() {
        let mut cache = AstMemCache::new();
        for i in 0..10 {
            let path = format!("src/f{}.ts", i);
            let src = format!("export function fn{}() {{ return {}; }}", i, i);
            let rep = dummy_report(&path, src.as_bytes());
            let approx = estimate_report_bytes(&rep);
            cache.insert_bounded(
                ("/tmp/repo_lru".to_string(), path),
                rep.file_sha256.clone(),
                rep,
                approx,
                2048,
                32 * 1024 * 1024,
            );
        }
        assert_eq!(cache.entries.len(), 10);

        for round in 0..2000 {
            let idx = round % 10;
            let path = format!("src/f{}.ts", idx);
            let src = format!("export function fn{}() {{ return {}; }}", idx, idx);
            let sha = sha256_bytes(src.as_bytes());
            let hit = cache.get_if_fresh(&("/tmp/repo_lru".to_string(), path), &sha);
            assert!(hit.is_some());
        }

        assert_eq!(cache.entries.len(), 10);
        assert!(
            cache.lru_order.len() <= 64,
            "lru_order must compact and stay bounded, got {}",
            cache.lru_order.len()
        );
    }

    #[test]
    fn byte_budget_evicts_lru_entries() {
        let mut cache = AstMemCache::new();
        let rep0 = dummy_report("src/f0.ts", b"export function f0() { return 0; }");
        let sz0 = estimate_report_bytes(&rep0);
        let rep1 = dummy_report("src/f1.ts", b"export function f1() { return 1; }");
        let sz1 = estimate_report_bytes(&rep1);
        let rep2 = dummy_report("src/f2.ts", b"export function f2() { return 2; }");
        let sz2 = estimate_report_bytes(&rep2);

        let budget = sz0 + sz1;
        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string()),
            rep0.file_sha256.clone(),
            rep0.clone(),
            sz0,
            100,
            budget,
        );
        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f1.ts".to_string()),
            rep1.file_sha256.clone(),
            rep1.clone(),
            sz1,
            100,
            budget,
        );
        // Touch f0 so f1 becomes the least recently used
        assert!(cache
            .get_if_fresh(
                &("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string()),
                &rep0.file_sha256
            )
            .is_some());

        // Inserting f2 must evict f1 (LRU) while keeping f0 and total_bytes <= budget
        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f2.ts".to_string()),
            rep2.file_sha256.clone(),
            rep2,
            sz2,
            100,
            budget,
        );

        assert!(cache.total_bytes <= budget);
        assert!(cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string())));
        assert!(!cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f1.ts".to_string())));
        assert!(cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f2.ts".to_string())));
    }

    #[test]
    fn single_read_hash_matches_parsed_bytes_and_invalidates_on_change() {
        let dir = tempfile::TempDir::new().unwrap();
        let src_dir = dir.path().join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        let file = src_dir.join("mod.ts");

        let v1 = b"export function v1(): number { return 1; }\n";
        std::fs::write(&file, v1).unwrap();
        let rep1 = extract_file_blocks_cached(dir.path(), "src/mod.ts").unwrap();
        assert_eq!(rep1.file_sha256, sha256_bytes(v1));
        assert_eq!(rep1.blocks[0].symbol, "v1");

        let v2 = b"export function v2(): number { return 2; }\n";
        std::fs::write(&file, v2).unwrap();
        let rep2 = extract_file_blocks_cached(dir.path(), "src/mod.ts").unwrap();
        assert_eq!(rep2.file_sha256, sha256_bytes(v2));
        assert_eq!(rep2.blocks[0].symbol, "v2");
    }

    #[test]
    fn c2_c_expand_context_fallback_filters_excluded_seeds() {
        let profile = crate::models::ProjectProfile {
            project_id: "p".into(),
            repo_path: "/tmp/nonexistent".into(),
            storage_mode: StorageMode::InRepo,
            storage_dir: "/tmp/nonexistent/.personal-mcp".into(),
            db_path: "/tmp/nonexistent/.personal-mcp/knowledge.db".into(),
            events_path: "/tmp/nonexistent/.personal-mcp/events.jsonl".into(),
            detected_manifests: vec![],
            exclude_globs: vec![
                ".git".into(),
                "target".into(),
                "vendor/legacy".into(),
                "**/*.generated.ts".into(),
            ],
            created_at: "2026-12-25T00:00:00.000000Z".into(),
            updated_at: "2026-12-25T00:00:00.000000Z".into(),
        };
        let seeds = vec![
            ".venv/lib/x.ts".into(),
            "src/a.ts".into(),
            "src/b.ts".into(),
            "src/schema.generated.ts".into(),
            "vendor/legacy/src/lib.rs".into(),
        ];
        let (filtered, truncated, omitted) = filter_fallback_seed_files(&profile, seeds, 1);
        assert_eq!(filtered, vec!["src/a.ts".to_string()]);
        assert!(truncated);
        assert_eq!(omitted, 1);
    }
}


