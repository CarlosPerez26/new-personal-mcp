use crate::git_util::{resolve_safe_read_path, resolve_safe_write_path, sha256_file};
use crate::models::{ProjectProfile, StorageMode};
use crate::scanner::run_panoramic_scan;
use crate::storage::KnowledgeStore;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub fn resolve_twin_path(profile: &ProjectProfile, target_file: &str) -> Result<PathBuf, String> {
    let twin_rel = format!("{}.md", target_file);
    match profile.storage_mode {
        StorageMode::InRepo => resolve_safe_write_path(Path::new(&profile.repo_path), &twin_rel),
        StorageMode::External => {
            let twins_root = Path::new(&profile.storage_dir).join("twins");
            fs::create_dir_all(&twins_root)
                .map_err(|e| format!("Failed to create twins dir: {}", e))?;
            resolve_safe_write_path(&twins_root, &twin_rel)
        }
    }
}

pub fn sync_twin(
    profile: &ProjectProfile,
    store: &mut KnowledgeStore,
    target_file: &str,
    git_ref: &str,
    check_only: bool,
) -> Result<Value, String> {
    sync_twin_inner(profile, store, target_file, git_ref, check_only, true)
}

fn sync_twin_inner(
    profile: &ProjectProfile,
    store: &mut KnowledgeStore,
    target_file: &str,
    git_ref: &str,
    check_only: bool,
    run_stale_scan: bool,
) -> Result<Value, String> {
    let repo_root = Path::new(&profile.repo_path);
    let source_path = resolve_safe_read_path(repo_root, target_file)?;

    let current_sha = sha256_file(&source_path)?;
    let twin_path = resolve_twin_path(profile, target_file)?;
    let twin_rel = twin_path
        .strip_prefix(repo_root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| twin_path.to_string_lossy().to_string());

    let existing: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT file_sha256, validity FROM twin_projections WHERE source_path = ?1",
            [target_file],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    if !check_only && run_stale_scan {
        let _ = store.detect_and_mark_stale(profile, git_ref)?;
    }

    let claims = store.claims_for_file(target_file)?;
    let s2b = store.stage2b_for_file(target_file)?;
    let empty_vec: Vec<Value> = Vec::new();
    let logic_specs = s2b["logic_specs"].as_array().unwrap_or(&empty_vec);
    let failure_modes = s2b["failure_modes"].as_array().unwrap_or(&empty_vec);
    let state_machines = s2b["state_machines"].as_array().unwrap_or(&empty_vec);
    let discrepancies = s2b["discrepancies"].as_array().unwrap_or(&empty_vec);

    let drift_detected = match &existing {
        Some((prev_sha, _)) => prev_sha != &current_sha,
        None => false,
    };

    // 1. Derive extraction_capability from FileBlocksReport (using shared AstMemCache)
    let blocks_report = crate::blocks::extract_file_blocks_cached(repo_root, target_file);
    let extraction_capability = match &blocks_report {
        Err(_) => "unsupported",
        Ok(rep) => match &rep.coverage {
            None => "unsupported",
            Some(cov) if cov.fallback_used => "unsupported",
            Some(cov) if cov.syntax_error_nodes > 0 || !cov.parsed_ok => "partially_supported",
            Some(_) if !rep.unresolved_items.is_empty() || !rep.unresolved.is_empty() => {
                "with_unresolved_references"
            }
            Some(_) => "supported",
        },
    };

    // 2. Derive knowledge_validity across lifecycle entities (claims + specs) and drift_detected
    let mut lifecycle_statuses: Vec<&str> = Vec::new();
    for c in &claims {
        if let Some(st) = c["status"].as_str() {
            lifecycle_statuses.push(st);
        }
    }
    for sp in logic_specs.iter().chain(failure_modes.iter()).chain(state_machines.iter()) {
        if let Some(st) = sp["status"].as_str() {
            lifecycle_statuses.push(st);
        }
    }
    let any_stale = lifecycle_statuses.iter().any(|&s| s == "stale");
    let all_invalidated =
        !lifecycle_statuses.is_empty() && lifecycle_statuses.iter().all(|&s| s == "invalidated");

    let knowledge_validity = if drift_detected || any_stale {
        "stale"
    } else if all_invalidated {
        "invalidated"
    } else {
        "fresh"
    };
    let overall_validity = knowledge_validity;

    // 3. Derive investigation_coverage with direct-evidence block coverage (no vacuity, no related_identities shortcut)
    let is_active = |st: Option<&str>| matches!(st, Some("analyzed" | "verified"));
    let is_pending = |st: Option<&str>| matches!(st, Some("hypothesis_pending" | "stale"));

    let active_claims: Vec<&Value> = claims.iter().filter(|c| is_active(c["status"].as_str())).collect();
    let active_logic: Vec<&Value> = logic_specs.iter().filter(|s| is_active(s["status"].as_str())).collect();
    let active_fm: Vec<&Value> = failure_modes.iter().filter(|s| is_active(s["status"].as_str())).collect();
    let active_sm: Vec<&Value> = state_machines.iter().filter(|s| is_active(s["status"].as_str())).collect();
    let active_count = active_claims.len() + active_logic.len() + active_fm.len() + active_sm.len();

    let has_pending = claims.iter().any(|c| is_pending(c["status"].as_str()))
        || logic_specs.iter().chain(failure_modes.iter()).chain(state_machines.iter()).any(|s| is_pending(s["status"].as_str()));
    let has_any_disc = !discrepancies.is_empty();
    let has_open_disc = discrepancies.iter().any(|d| d["status"].as_str() == Some("open"));

    let behavioral_blocks: Vec<&crate::blocks::ExtractedBlock> = match &blocks_report {
        Ok(rep) => rep
            .blocks
            .iter()
            .filter(|b| !matches!(b.kind.as_str(), "style_block" | "type_alias" | "interface"))
            .collect(),
        Err(_) => Vec::new(),
    };

    let range_overlaps = |ev_ls: Option<i64>, ev_le: Option<i64>, b_ls: usize, b_le: usize| -> bool {
        match (ev_ls, ev_le) {
            (Some(s), Some(e)) if s > 0 && e >= s => {
                (s as usize) <= b_le && (e as usize) >= b_ls
            }
            _ => false,
        }
    };

    let block_covered_by_direct_evidence = |b: &crate::blocks::ExtractedBlock| -> bool {
        for c in &active_claims {
            if c["epistemic_kind"].as_str() != Some("direct_evidence") {
                continue;
            }
            if c["symbol_identity"].as_str() == Some(b.symbol_identity.as_str())
                || range_overlaps(c["line_start"].as_i64(), c["line_end"].as_i64(), b.line_start, b.line_end)
            {
                return true;
            }
        }
        for sp in active_logic.iter().chain(active_fm.iter()).chain(active_sm.iter()) {
            if let Some(evs) = sp["evidence_links"].as_array() {
                for ev in evs {
                    if ev["file_path"].as_str() == Some(target_file)
                        && (ev["symbol_identity"].as_str() == Some(b.symbol_identity.as_str())
                            || range_overlaps(
                                ev["line_start"].as_i64(),
                                ev["line_end"].as_i64(),
                                b.line_start,
                                b.line_end,
                            ))
                    {
                        return true;
                    }
                }
            }
        }
        false
    };

    let investigation_coverage = if active_count == 0 && !has_pending && !has_any_disc {
        "not_investigated"
    } else if active_count == 0 || has_pending || has_open_disc {
        "partially_investigated"
    } else if !behavioral_blocks.is_empty() {
        if behavioral_blocks.iter().all(|b| block_covered_by_direct_evidence(b)) {
            "investigated"
        } else {
            "partially_investigated"
        }
    } else {
        "investigated"
    };

    if check_only {
        return Ok(json!({
            "source_path": target_file,
            "twin_path": twin_rel,
            "current_sha256": current_sha,
            "previous_sha256": existing.as_ref().map(|e| e.0.clone()),
            "drift_detected": drift_detected,
            "validity": overall_validity,
            "knowledge_validity": knowledge_validity,
            "investigation_coverage": investigation_coverage,
            "extraction_capability": extraction_capability,
            "claims_count": claims.len(),
            "logic_specs_count": logic_specs.len(),
            "failure_modes_count": failure_modes.len(),
            "state_machines_count": state_machines.len(),
            "discrepancies_count": discrepancies.len(),
            "wrote_file": false
        }));
    }

    let mut md = String::new();
    md.push_str(&format!("# Gemelo Auditable: `{}`\n\n", target_file));
    md.push_str(&format!(
        "Este documento es una vista proyectada en lenguaje natural a partir del conocimiento canónico registrado para `{}` en la referencia Git `{}` (huella física SHA-256 `{}`). Ejes de estado: `knowledge_validity`: `{}`, `investigation_coverage`: `{}`, `extraction_capability`: `{}`. Consolida {} {}, {} `logic_specs`, {} `failure_modes`, {} `state_machines` y {} `discrepancies`, por lo que no debe editarse como una fuente de verdad independiente.\n\n",
        target_file,
        git_ref,
        current_sha,
        knowledge_validity,
        investigation_coverage,
        extraction_capability,
        claims.len(),
        if claims.len() == 1 { "afirmación" } else { "afirmaciones" },
        logic_specs.len(),
        failure_modes.len(),
        state_machines.len(),
        discrepancies.len(),
    ));

    if let Ok(ref rep) = blocks_report {
        if !rep.unresolved_items.is_empty() {
            let details: Vec<&str> = rep
                .unresolved_items
                .iter()
                .map(|u| u.detail.as_str())
                .collect();
            md.push_str(&format!(
                "> **Limitaciones de extracción (`{}`):** {}\n\n",
                extraction_capability,
                details.join(" | ")
            ));
        }
    }

    let mut units = Vec::new();
    let total_entities = claims.len()
        + logic_specs.len()
        + failure_modes.len()
        + state_machines.len()
        + discrepancies.len();

    if total_entities == 0 {
        md.push_str("## Estado de Documentación\n\n");
        md.push_str(&format!(
            "Todavía no se han registrado afirmaciones ni especificaciones analizadas para este archivo (`investigation_coverage`: `{}`, `extraction_capability`: `{}`). Una vez que el agente inspeccione su comportamiento y registre evidencia mediante `record_claim` o `spec_record`, este gemelo describirá cada unidad en prosa junto con su trazabilidad.\n",
            investigation_coverage, extraction_capability
        ));
    } else {
        // Sección 1: Conocimiento Vigente (analyzed / verified)
        md.push_str("## Comprensión y Auditoría Vigente\n\n");
        if active_count == 0 {
            md.push_str("No hay entidades vigentes (`analyzed` o `verified`) registradas actualmente para este archivo.\n\n");
        }

        for c in &active_claims {
            let cid = c["claim_id"].as_str().unwrap_or("");
            let dim = c["dimension"].as_str().unwrap_or("general");
            let stmt = c["statement"].as_str().unwrap_or("").trim();
            let ekind = c["epistemic_kind"].as_str().unwrap_or("direct_evidence");
            let status = c["status"].as_str().unwrap_or("analyzed");
            let ls = c["line_start"].as_i64().unwrap_or(1);
            let le = c["line_end"].as_i64().unwrap_or(1);
            let sym = c["symbol"].as_str().unwrap_or("bloque");
            let bsha = c["block_sha256"].as_str().unwrap_or(&current_sha);
            let ev_sum = c["evidence_summary"].as_str().unwrap_or("").trim();

            md.push_str(&format!("### `{}` (`L{}-L{}`)\n\n", sym, ls, le));

            let spec = c.get("block_spec").filter(|v| v.is_object());
            if let Some(sp) = spec {
                let resp = sp["responsibility"].as_str().unwrap_or(stmt).trim();
                let inputs = sp["inputs"].as_str().unwrap_or("").trim();
                let outputs = sp["outputs"].as_str().unwrap_or("").trim();
                let logic = sp["logic_and_invariants"].as_str().unwrap_or("").trim();
                let exec_model = sp["execution_model"].as_str().unwrap_or("sync").trim();
                let side_effects = sp["side_effects"].as_str().unwrap_or("").trim();
                let failure_rec = sp["failure_recovery"].as_str().unwrap_or("").trim();
                let audit_notes = sp["audit_notes"].as_str().unwrap_or("").trim();

                md.push_str(&format!(
                    "Dentro de la dimensión `{}` (bloque `{}` en las líneas {}-{}), {} En cuanto a su contrato de entrada y salida, espera {} y devuelve {}\n\n",
                    dim,
                    sym,
                    ls,
                    le,
                    ensure_period(resp),
                    lowercase_first_or_keep(inputs.to_string()),
                    lowercase_first_or_keep(ensure_period(outputs))
                ));

                md.push_str(&format!(
                    "Respecto a su lógica e invariantes, {} Opera bajo un modelo de ejecución `{}`, produciendo como efectos secundarios {} Frente a condiciones de error, {} La evidencia directa observada confirma que {}\n\n",
                    ensure_period(logic),
                    exec_model,
                    lowercase_first_or_keep(ensure_period(side_effects)),
                    lowercase_first_or_keep(ensure_period(failure_rec)),
                    lowercase_first_or_keep(ensure_period(ev_sum))
                ));

                if let Some(rels) = c.get("relations").and_then(|v| v.as_array()) {
                    if !rels.is_empty() {
                        let rel_phrases: Vec<String> = rels
                            .iter()
                            .map(|r| {
                                format!(
                                    "`{}` → `{}` (`{}` / `{}`)",
                                    r["from_ref"].as_str().unwrap_or(""),
                                    r["to_ref"].as_str().unwrap_or(""),
                                    r["semantic_type"].as_str().unwrap_or(""),
                                    r["epistemic_origin"].as_str().unwrap_or("")
                                )
                            })
                            .collect();
                        md.push_str(&format!(
                            "Sus dependencias trazadas conectan {}.\n\n",
                            rel_phrases.join(", ")
                        ));
                    }
                }

                let audit_tail = if audit_notes.is_empty() {
                    String::new()
                } else {
                    format!(" Como observación de auditoría adicional: {}", ensure_period(audit_notes))
                };
                md.push_str(&format!(
                    "En el plano de auditoría, esta unidad corresponde a la afirmación canónica `{}` con naturaleza epistémica `{}` y estado actual `{}`, anclada al bloque mediante el hash SHA-256 `{}`.{}",
                    cid, ekind, status, bsha, audit_tail
                ));
                md.push_str("\n\n");
            } else {
                md.push_str(&format!(
                    "Dentro de la dimensión `{}` ({} líneas {}-{}), {} La evidencia directa observada en la implementación muestra que {}\n\n",
                    dim,
                    sym,
                    ls,
                    le,
                    ensure_period(stmt),
                    lowercase_first_or_keep(ensure_period(ev_sum))
                ));
                md.push_str(&format!(
                    "En el plano de auditoría, esta unidad corresponde a la afirmación canónica `{}` con naturaleza epistémica `{}` y estado actual `{}`, anclada al bloque mediante el hash SHA-256 `{}`.\n\n",
                    cid, ekind, status, bsha
                ));
            }
        }

        let format_ev_links = |sp: &Value| -> String {
            let links: Vec<String> = sp["evidence_links"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|ev| {
                            format!(
                                "`{}` (`{}` L{}-L{}, aspect `{}`)",
                                ev["evidence_id"].as_str().unwrap_or(""),
                                ev["file_path"].as_str().unwrap_or(""),
                                ev["line_start"].as_i64().unwrap_or(0),
                                ev["line_end"].as_i64().unwrap_or(0),
                                ev["covers_aspect"].as_str().unwrap_or("whole_entity")
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            if links.is_empty() {
                "sin vínculos".to_string()
            } else {
                links.join(", ")
            }
        };

        for sp in &active_logic {
            let id = sp["id"].as_str().unwrap_or("");
            let sym_id = sp["symbol_identity"].as_str().unwrap_or("");
            let title = sp["title"].as_str().unwrap_or("");
            let status = sp["status"].as_str().unwrap_or("analyzed");
            let scope = sp["verification_scope"].as_str().unwrap_or("n/a");
            let aspects = sp["verified_aspects"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            md.push_str(&format!("### Especificación Lógica `{}` — {}\n\n", id, title));
            md.push_str(&format!(
                "Anclada a `{}` en estado `{}` (alcance `{}`, aspectos verificados: `{}`). Dado {}, cuando {}, entonces {}. Evidencias vinculadas: {}.\n\n",
                sym_id,
                status,
                scope,
                if aspects.is_empty() { "ninguno" } else { &aspects },
                sp["given_clause"].as_str().unwrap_or(""),
                sp["when_clause"].as_str().unwrap_or(""),
                sp["then_clause"].as_str().unwrap_or(""),
                format_ev_links(sp),
            ));
        }

        for fm in &active_fm {
            let id = fm["id"].as_str().unwrap_or("");
            let sym_id = fm["symbol_identity"].as_str().unwrap_or("");
            let status = fm["status"].as_str().unwrap_or("analyzed");
            md.push_str(&format!("### Modo de Fallo `{}` (`{}`)\n\n", id, sym_id));
            md.push_str(&format!(
                "En estado `{}` (severidad `{}`, recuperación `{}`): ante el disparador {}, el comportamiento observado es {}. Evidencias vinculadas: {}.\n\n",
                status,
                fm["severity"].as_str().unwrap_or(""),
                fm["recovery_status"].as_str().unwrap_or(""),
                fm["trigger"].as_str().unwrap_or(""),
                fm["failure_behavior"].as_str().unwrap_or(""),
                format_ev_links(fm),
            ));
        }

        for sm in &active_sm {
            let id = sm["id"].as_str().unwrap_or("");
            let name = sm["name"].as_str().unwrap_or("");
            let sym_id = sm["symbol_identity"].as_str().unwrap_or("");
            let status = sm["status"].as_str().unwrap_or("analyzed");
            let states = sm["states"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            md.push_str(&format!("### Máquina de Estados `{}` — `{}` (`{}`)\n\n", id, name, sym_id));
            md.push_str(&format!(
                "En estado `{}` con estados `[{}]`. Evidencias vinculadas: {}.\n\n",
                status,
                states,
                format_ev_links(sm),
            ));
        }

        // Sección 2: Discrepancias y Antecedentes de Investigación
        if !discrepancies.is_empty() {
            md.push_str("## Discrepancias y Antecedentes de Investigación\n\n");
            for d in discrepancies {
                let did = d["id"].as_str().unwrap_or("");
                let kind = d["kind"].as_str().unwrap_or("");
                let status = d["status"].as_str().unwrap_or("open");
                let desc = d["description"].as_str().unwrap_or("");
                let rationale = d["resolution_rationale"].as_str().unwrap_or("sin justificación");
                let res_ev = d["resolving_evidence_id"].as_str().unwrap_or("ninguna");
                md.push_str(&format!(
                    "- Discrepancia `{}` (`{}` | estado `{}`): {}. Justificación: {}. Evidencia resolutiva: `{}`.\n",
                    did, kind, status, desc, rationale, res_ev
                ));
            }
            md.push('\n');
        }

        // Sección 3: Conocimiento Obsoleto Pendiente de Reevaluación (`stale`)
        let stale_claims: Vec<&Value> = claims.iter().filter(|c| c["status"].as_str() == Some("stale")).collect();
        let stale_specs: Vec<(&str, &Value)> = logic_specs
            .iter()
            .map(|v| ("logic_spec", v))
            .chain(failure_modes.iter().map(|v| ("failure_mode", v)))
            .chain(state_machines.iter().map(|v| ("state_machine", v)))
            .filter(|(_, v)| v["status"].as_str() == Some("stale"))
            .collect();
        if !stale_claims.is_empty() || !stale_specs.is_empty() {
            md.push_str("## Conocimiento Obsoleto Pendiente de Reevaluación (`stale`)\n\n");
            for c in stale_claims {
                md.push_str(&format!(
                    "- Afirmación `{}` (`{}`): {}.\n",
                    c["claim_id"].as_str().unwrap_or(""),
                    c["symbol"].as_str().unwrap_or(""),
                    c["statement"].as_str().unwrap_or("")
                ));
            }
            for (kind, sp) in stale_specs {
                md.push_str(&format!(
                    "- `{}` `{}` anclada a `{}` en estado `stale`.\n",
                    kind,
                    sp["id"].as_str().unwrap_or(""),
                    sp["symbol_identity"].as_str().unwrap_or("")
                ));
            }
            md.push('\n');
        }

        // Sección 4: Historial de Entidades Invalidadas (`invalidated`)
        let inv_claims: Vec<&Value> = claims.iter().filter(|c| c["status"].as_str() == Some("invalidated")).collect();
        let inv_specs: Vec<(&str, &Value)> = logic_specs
            .iter()
            .map(|v| ("logic_spec", v))
            .chain(failure_modes.iter().map(|v| ("failure_mode", v)))
            .chain(state_machines.iter().map(|v| ("state_machine", v)))
            .filter(|(_, v)| v["status"].as_str() == Some("invalidated"))
            .collect();
        if !inv_claims.is_empty() || !inv_specs.is_empty() {
            md.push_str("## Historial de Entidades Invalidadas (`invalidated`)\n\n");
            for c in inv_claims {
                md.push_str(&format!(
                    "- Afirmación `{}` invalidada: {}.\n",
                    c["claim_id"].as_str().unwrap_or(""),
                    c["statement"].as_str().unwrap_or("")
                ));
            }
            for (kind, sp) in inv_specs {
                md.push_str(&format!(
                    "- `{}` `{}` (`{}`) invalidada. Motivo: {}.\n",
                    kind,
                    sp["id"].as_str().unwrap_or(""),
                    sp["symbol_identity"].as_str().unwrap_or(""),
                    sp["invalidation_reason"].as_str().unwrap_or("sin motivo registrado")
                ));
            }
            md.push('\n');
        }

        for c in &claims {
            units.push(json!({
                "claim_id": c["claim_id"].as_str().unwrap_or(""),
                "symbol": c["symbol"].as_str().unwrap_or("bloque"),
                "line_start": c["line_start"].as_i64().unwrap_or(1),
                "line_end": c["line_end"].as_i64().unwrap_or(1),
                "block_sha256": c["block_sha256"].as_str().unwrap_or(&current_sha),
                "status": c["status"].as_str().unwrap_or("analyzed")
            }));
        }
    }

    if let Some(parent) = twin_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create twin parent dir: {}", e))?;
    }
    fs::write(&twin_path, &md)
        .map_err(|e| format!("Failed to write twin {}: {}", twin_path.display(), e))?;

    store.record_event(
        "twin-sync",
        "twin_projection",
        target_file,
        "synced",
        json!({
            "twin_path": twin_rel,
            "file_sha256": current_sha,
            "units": units,
            "validity": overall_validity
        }),
        git_ref,
    )?;

    Ok(json!({
        "source_path": target_file,
        "twin_path": twin_rel,
        "file_sha256": current_sha,
        "validity": overall_validity,
        "knowledge_validity": knowledge_validity,
        "investigation_coverage": investigation_coverage,
        "extraction_capability": extraction_capability,
        "claims_count": claims.len(),
        "logic_specs_count": logic_specs.len(),
        "failure_modes_count": failure_modes.len(),
        "state_machines_count": state_machines.len(),
        "discrepancies_count": discrepancies.len(),
        "wrote_file": true
    }))
}

pub fn sync_all_twins(
    profile: &ProjectProfile,
    store: &mut KnowledgeStore,
    git_ref: &str,
    check_only: bool,
) -> Result<Value, String> {
    let report = run_panoramic_scan(profile, 500, true)?;
    if !check_only {
        let _ = store.detect_and_mark_stale(profile, git_ref)?;
    }
    let mut results = Vec::new();

    for f in &report.files {
        if f.role_hint == "manifest"
            || f.role_hint == "documentation"
            || crate::blocks::is_framework_or_config_file(&f.path)
        {
            continue;
        }
        let res = sync_twin_inner(profile, store, &f.path, git_ref, check_only, false)?;
        results.push(res);
    }

    Ok(json!({
        "synced_count": results.len(),
        "truncated": report.omitted_by_limit > 0,
        "omitted_by_limit": report.omitted_by_limit,
        "max_files_limit": report.max_files_limit,
        "files": results
    }))
}

fn ensure_period(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.ends_with('.') || t.ends_with('!') || t.ends_with('?') {
        t.to_string()
    } else {
        format!("{}.", t)
    }
}

fn lowercase_first_or_keep(s: String) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_uppercase() => {
            let rest: String = chars.collect();
            if rest.chars().next().map_or(false, |n| n.is_uppercase()) {
                // Keep acronyms like SQLite / API / HTTP
                s
            } else {
                format!("{}{}", c.to_lowercase(), rest)
            }
        }
        _ => s,
    }
}
