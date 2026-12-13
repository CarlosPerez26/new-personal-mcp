use crate::blocks::extract_file_blocks;
use crate::git_util::{current_git_ref, sha256_file, sha256_line_range};
use crate::models::{
    BlockSpec, DiscrepancyInput, EvidenceInput, NextStep, RelationInput, StorageMode, ToolEnvelope,
};
use crate::profile::{init_or_load_profile, load_profile_for_repo};
use crate::scanner::run_panoramic_scan;
use crate::storage::KnowledgeStore;
use crate::twin::{sync_all_twins, sync_twin};
use serde_json::{json, Value};
use std::path::Path;
use uuid::Uuid;

pub fn tool_definitions() -> Value {
    json!([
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
        }
    ])
}

pub fn dispatch_tool(tool_name: &str, args: &Value) -> Result<ToolEnvelope, String> {
    match tool_name {
        "profile_init" => handle_profile_init(args),
        "context_resume" => handle_context_resume(args),
        "panoramic_scan" => handle_panoramic_scan(args),
        "inspect_blocks" => handle_inspect_blocks(args),
        "record_claim" => handle_record_claim(args),
        "twin_sync" => handle_twin_sync(args),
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

    Ok(ToolEnvelope {
        ok: true,
        tool: "panoramic_scan".into(),
        project_id: profile.project_id,
        git_ref,
        data: serde_json::to_value(&report).unwrap_or(json!({})),
        next_steps,
        warnings: if report.unresolved.is_empty() {
            vec![]
        } else {
            vec![format!("{} elementos no resueltos en el escaneo.", report.unresolved.len())]
        },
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
        let rep = extract_file_blocks(repo_root, fp)?;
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
            let rep = extract_file_blocks(repo_root, &f.path)?;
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
    let status = require_str(args, "status")?;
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
        let ev_id = format!("ev-{}", Uuid::new_v4());
        store.record_event(
            session_id,
            "evidence",
            &ev_id,
            "created",
            json!({
                "file_path": ev.file_path,
                "symbol": ev.symbol,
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
