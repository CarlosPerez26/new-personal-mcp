use crate::git_util::sha256_file;
use crate::models::{ProjectProfile, StorageMode};
use crate::storage::KnowledgeStore;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub fn resolve_twin_path(profile: &ProjectProfile, target_file: &str) -> PathBuf {
    match profile.storage_mode {
        StorageMode::InRepo => Path::new(&profile.repo_path).join(format!("{}.md", target_file)),
        StorageMode::External => Path::new(&profile.storage_dir)
            .join("twins")
            .join(format!("{}.md", target_file)),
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
    let source_path = repo_root.join(target_file);
    if !source_path.exists() {
        return Err(format!("Target file does not exist: {}", target_file));
    }

    let current_sha = sha256_file(&source_path)?;
    let twin_path = resolve_twin_path(profile, target_file);
    let twin_rel = twin_path
        .strip_prefix(repo_root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| twin_path.to_string_lossy().to_string());

    // Check existing projection in SQLite
    let existing: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT file_sha256, validity FROM twin_projections WHERE source_path = ?1",
            [target_file],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    let claims = store.claims_for_file(target_file)?;
    let has_stale_claim = claims
        .iter()
        .any(|c| c["status"].as_str() == Some("stale"));

    let drift_detected = match &existing {
        Some((prev_sha, _)) => prev_sha != &current_sha,
        None => false,
    };

    let overall_validity = if has_stale_claim || (check_only && drift_detected) {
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
    md.push_str("> Vista proyectada desde el conocimiento canónico de `new-personal-mcp`. No editar como fuente de verdad independiente.\n\n");
    md.push_str("## Cabecera de Integridad\n");
    md.push_str(&format!("- **Ruta fuente:** `{}`\n", target_file));
    md.push_str(&format!("- **Git ref:** `{}`\n", git_ref));
    md.push_str(&format!("- **SHA-256 físico:** `{}`\n", current_sha));
    md.push_str(&format!("- **Estado de vigencia:** `{}`\n", overall_validity));
    md.push_str(&format!("- **Afirmaciones vinculadas:** {}\n\n", claims.len()));

    md.push_str("## Fichas de Unidades y Afirmaciones\n\n");
    let mut units = Vec::new();
    if claims.is_empty() {
        md.push_str("_Sin afirmaciones registradas todavía para este archivo. Usa `record_claim` para documentar sus capacidades y contratos._\n");
    } else {
        for c in &claims {
            let cid = c["claim_id"].as_str().unwrap_or("");
            let dim = c["dimension"].as_str().unwrap_or("general");
            let stmt = c["statement"].as_str().unwrap_or("");
            let ekind = c["epistemic_kind"].as_str().unwrap_or("direct_evidence");
            let status = c["status"].as_str().unwrap_or("analyzed");
            let ls = c["line_start"].as_i64().unwrap_or(1);
            let le = c["line_end"].as_i64().unwrap_or(1);
            let sym = c["symbol"].as_str().unwrap_or("bloque");
            let bsha = c["block_sha256"].as_str().unwrap_or(&current_sha);
            let ev_sum = c["evidence_summary"].as_str().unwrap_or("");

            md.push_str(&format!("### `{}` (`L{}-L{}`)\n", sym, ls, le));
            md.push_str("#### Descripción Objetiva\n");
            md.push_str(&format!("- **Dimensión:** `{}`\n", dim));
            md.push_str(&format!("- **Afirmación:** {}\n", stmt));
            md.push_str(&format!("- **Evidencia directa:** {}\n\n", ev_sum));
            md.push_str("#### Señales de Auditoría\n");
            md.push_str(&format!("- **ID canónico:** `{}`\n", cid));
            md.push_str(&format!("- **Naturaleza epistémica:** `{}`\n", ekind));
            md.push_str(&format!("- **Estado:** `{}`\n", status));
            md.push_str(&format!("- **SHA-256 bloque:** `{}`\n\n", bsha));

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
