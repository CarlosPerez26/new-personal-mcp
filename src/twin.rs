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

    if !check_only {
        let _ = store.detect_and_mark_stale(profile, git_ref)?;
    }

    let claims = store.claims_for_file(target_file)?;
    let has_stale_claim = claims
        .iter()
        .any(|c| c["status"].as_str() == Some("stale"));

    let drift_detected = match &existing {
        Some((prev_sha, _)) => prev_sha != &current_sha,
        None => false,
    };

    let overall_validity = if has_stale_claim || drift_detected {
        "stale"
    } else {
        "fresh"
    };

    if check_only {
        return Ok(json!({
            "source_path": target_file,
            "twin_path": twin_rel,
            "current_sha256": current_sha,
            "previous_sha256": existing.as_ref().map(|e| e.0.clone()),
            "drift_detected": drift_detected,
            "validity": overall_validity,
            "claims_count": claims.len(),
            "wrote_file": false
        }));
    }

    let mut md = String::new();
    md.push_str(&format!("# Gemelo Auditable: `{}`\n\n", target_file));
    md.push_str(&format!(
        "Este documento es una vista proyectada en lenguaje natural a partir del conocimiento canónico registrado para `{}` en la referencia Git `{}` (huella física SHA-256 `{}`). Su estado actual de vigencia es `{}` y consolida {} {} vinculadas al código fuente, por lo que no debe editarse como una fuente de verdad independiente.\n\n",
        target_file,
        git_ref,
        current_sha,
        overall_validity,
        claims.len(),
        if claims.len() == 1 { "afirmación" } else { "afirmaciones" }
    ));

    let mut units = Vec::new();
    if claims.is_empty() {
        md.push_str("## Estado de Documentación\n\n");
        md.push_str("Todavía no se han registrado afirmaciones ni bloques analizados para este archivo. Una vez que el agente inspeccione su comportamiento y registre evidencia mediante `record_claim`, este gemelo describirá cada unidad en prosa junto con su trazabilidad.\n");
    } else {
        md.push_str("## Comprensión y Auditoría por Bloques\n\n");
        for c in &claims {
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

            units.push(json!({
                "claim_id": cid,
                "symbol": sym,
                "line_start": ls,
                "line_end": le,
                "block_sha256": bsha,
                "status": status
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
        "claims_count": claims.len(),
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
    let mut results = Vec::new();

    for f in &report.files {
        if f.role_hint == "manifest"
            || f.role_hint == "documentation"
            || crate::blocks::is_framework_or_config_file(&f.path)
        {
            continue;
        }
        let res = sync_twin(profile, store, &f.path, git_ref, check_only)?;
        results.push(res);
    }

    Ok(json!({
        "synced_count": results.len(),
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
