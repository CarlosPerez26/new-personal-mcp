use crate::blocks::extract_file_blocks_cached;
use crate::git_util::{
    current_git_ref, current_head_sha, resolve_safe_read_path, sha256_bytes, sha256_file,
    sha256_line_range,
};
use crate::models::{NextStep, ToolEnvelope};
use crate::profile::load_profile_for_repo;
use crate::storage::KnowledgeStore;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
struct SpecEvidenceInput {
    file_path: String,
    line_start: Option<u64>,
    line_end: Option<u64>,
    symbol: Option<String>,
    #[serde(default)]
    symbol_identity: Option<String>,
    #[serde(default)]
    covers_aspect: Option<String>,
    summary: String,
    analyzer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VerificationEvidenceRef {
    provenance_kind: String,
    commit_sha: String,
    command: String,
    #[serde(default)]
    run_id: Option<String>,
    #[serde(default)]
    executed_at: Option<String>,
    test_file: String,
    test_name: String,
    observed_result: String,
    aspect: String,
    #[serde(default)]
    artifact_path: Option<String>,
    #[serde(default)]
    artifact_sha256: Option<String>,
}

fn require_non_empty_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    let val = args
        .get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Missing required string argument '{}'", key))?;
    if val.trim().is_empty() {
        return Err(format!("Argument '{}' cannot be empty", key));
    }
    Ok(val)
}

pub fn stage2b_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "resolve_discrepancy",
            "description": "Resuelve formalmente una discrepancia abierta (resolved o dismissed) conservando su historial original y evidencia resolutiva.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "discrepancy_id": { "type": "string" },
                    "resolution_status": { "type": "string", "enum": ["resolved", "dismissed"] },
                    "resolution_kind": { "type": "string", "enum": ["code_fixed", "acknowledged_limitation", "false_positive", "design_clarified"] },
                    "rationale": { "type": "string" },
                    "session_id": { "type": "string" },
                    "evidence": {
                        "type": "object",
                        "properties": {
                            "file_path": { "type": "string" },
                            "line_start": { "type": "integer" },
                            "line_end": { "type": "integer" },
                            "symbol": { "type": "string" },
                            "symbol_identity": { "type": "string" },
                            "summary": { "type": "string" },
                            "analyzer": { "type": "string" }
                        },
                        "required": ["file_path", "summary"]
                    }
                },
                "required": ["repo_path", "discrepancy_id", "resolution_status", "rationale"]
            }
        }),
        json!({
            "name": "spec_record",
            "description": "Registra, actualiza o invalida una entidad canónica de comportamiento (state_machine, failure_mode o logic_spec) anclada a symbol_identity y spec_evidence.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "spec_type": { "type": "string", "enum": ["state_machine", "failure_mode", "logic_spec"] },
                    "spec_id": { "type": "string" },
                    "symbol_identity": { "type": "string" },
                    "related_identities": { "type": "array", "items": { "type": "string" } },
                    "status": { "type": "string", "enum": ["analyzed", "verified", "invalidated"], "default": "analyzed" },
                    "verification_basis": { "type": "string" },
                    "verification_scope": { "type": "string", "enum": ["full_entity", "partial_aspect"] },
                    "verified_aspects": { "type": "array", "items": { "type": "string" } },
                    "verification_evidence_refs": { "type": "array", "items": { "type": "object" } },
                    "invalidation_reason": { "type": "string" },
                    "session_id": { "type": "string" },
                    "evidence": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["repo_path", "spec_type", "symbol_identity", "evidence"]
            }
        }),
        json!({
            "name": "spec_query",
            "description": "Consulta discrepancias, state_machines, failure_modes y logic_specs almacenados sin re-explorar el repositorio.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": { "type": "string" },
                    "entity_type": { "type": "string", "enum": ["all", "discrepancy", "state_machine", "failure_mode", "logic_spec"], "default": "all" },
                    "symbol_identity": { "type": "string" },
                    "file_path": { "type": "string" },
                    "status": { "type": "string" },
                    "include_stale": { "type": "boolean", "default": true }
                },
                "required": ["repo_path"]
            }
        }),
    ]
}

pub fn handle_resolve_discrepancy(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_non_empty_str(args, "repo_path")?;
    let discrepancy_id = require_non_empty_str(args, "discrepancy_id")?;
    let resolution_status = require_non_empty_str(args, "resolution_status")?;
    if !matches!(resolution_status, "resolved" | "dismissed") {
        return Err(format!(
            "Invalid resolution_status '{}': expected 'resolved' or 'dismissed'",
            resolution_status
        ));
    }
    let resolution_kind: Option<String> = match args.get("resolution_kind") {
        Some(v) if !v.is_null() => {
            let rk = v.as_str().ok_or_else(|| {
                "Invalid resolution_kind: expected string".to_string()
            })?;
            if !matches!(
                rk,
                "code_fixed" | "acknowledged_limitation" | "false_positive" | "design_clarified"
            ) {
                return Err(format!(
                    "Invalid resolution_kind '{}': expected 'code_fixed', 'acknowledged_limitation', 'false_positive' or 'design_clarified'",
                    rk
                ));
            }
            Some(rk.to_string())
        }
        _ => None,
    };
    let rationale = require_non_empty_str(args, "rationale")?;
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("stage2b-session");

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    let mut batch: Vec<crate::storage::BatchEventSpec> = Vec::new();
    let mut resolving_evidence_id: Option<String> = None;
    if let Some(ev_val) = args.get("evidence") {
        if !ev_val.is_null() {
            let ev: SpecEvidenceInput = serde_json::from_value(ev_val.clone())
                .map_err(|e| format!("Invalid resolving evidence: {}", e))?;
            if ev.summary.trim().is_empty() {
                return Err("Resolving evidence summary cannot be empty".into());
            }
            let full_path = resolve_safe_read_path(repo_root, &ev.file_path)?;
            let file_sha = sha256_file(&full_path)?;
            let block_sha = match (ev.line_start, ev.line_end) {
                (Some(s), Some(e)) => Some(sha256_line_range(&full_path, s, e)?),
                _ => None,
            };
            let ev_id = format!("ev-{}", Uuid::new_v4());
            batch.push(crate::storage::BatchEventSpec {
                session_id: session_id.to_string(),
                entity_type: "evidence".to_string(),
                entity_id: ev_id.clone(),
                action: "created".to_string(),
                payload: json!({
                    "file_path": ev.file_path,
                    "symbol": ev.symbol,
                    "symbol_identity": ev.symbol_identity,
                    "line_start": ev.line_start,
                    "line_end": ev.line_end,
                    "file_sha256": file_sha,
                    "block_sha256": block_sha,
                    "analyzer": ev.analyzer.unwrap_or_else(|| "agent_reading".into()),
                    "summary": ev.summary
                }),
                git_ref: git_ref.clone(),
                explicit_ts: None,
            });
            resolving_evidence_id = Some(ev_id);
        }
    }

    let resolved_at = crate::git_util::now_utc_rfc3339();
    batch.push(crate::storage::BatchEventSpec {
        session_id: session_id.to_string(),
        entity_type: "discrepancy".to_string(),
        entity_id: discrepancy_id.to_string(),
        action: resolution_status.to_string(),
        payload: json!({
            "status": resolution_status,
            "resolution_kind": resolution_kind,
            "resolution_rationale": rationale,
            "resolving_evidence_id": resolving_evidence_id,
            "resolved_at": resolved_at
        }),
        git_ref: git_ref.clone(),
        explicit_ts: Some(resolved_at.clone()),
    });

    let disc_id_owned = discrepancy_id.to_string();
    let mut events = store.record_events_batch_with(
        |conn| {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT status FROM discrepancies WHERE id = ?1",
                    params![disc_id_owned],
                    |r| r.get(0),
                )
                .ok();
            match exists.as_deref() {
                None => Err(format!("Discrepancy '{}' not found", disc_id_owned)),
                Some("open") => Ok(()),
                Some(other) => Err(format!(
                    "Discrepancy '{}' is already '{}' and cannot be resolved again",
                    disc_id_owned, other
                )),
            }
        },
        batch,
    )?;
    let ev = events.pop().ok_or_else(|| "Missing discrepancy event".to_string())?;

    Ok(ToolEnvelope {
        ok: true,
        tool: "resolve_discrepancy".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "discrepancy_id": discrepancy_id,
            "status": resolution_status,
            "resolution_kind": resolution_kind,
            "action": ev.action,
            "resolution_rationale": rationale,
            "resolving_evidence_id": resolving_evidence_id,
            "resolved_at": resolved_at
        }),
        next_steps: vec![NextStep {
            tool: "spec_query".into(),
            reason: "Verifica el estado actualizado de discrepancias y especificaciones.".into(),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "entity_type": "discrepancy"
            }),
        }],
        warnings: vec![],
    })
}

fn find_ast_block(
    repo_root: &Path,
    identity: &str,
) -> Result<Option<(crate::blocks::ExtractedBlock, String)>, String> {
    let Some((rel_path, _)) = identity.split_once("::") else {
        return Ok(None);
    };
    if resolve_safe_read_path(repo_root, rel_path).is_err() {
        return Ok(None);
    }
    let rep = extract_file_blocks_cached(repo_root, rel_path)?;
    Ok(rep
        .blocks
        .into_iter()
        .find(|b| b.symbol_identity == identity)
        .map(|b| (b, rep.file_sha256)))
}

fn identity_exists_in_ast(repo_root: &Path, identity: &str) -> Result<bool, String> {
    Ok(find_ast_block(repo_root, identity)?.is_some())
}

pub fn handle_spec_record(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_non_empty_str(args, "repo_path")?;
    let spec_type = require_non_empty_str(args, "spec_type")?;
    if !matches!(spec_type, "state_machine" | "failure_mode" | "logic_spec") {
        return Err(format!(
            "Invalid spec_type '{}': expected 'state_machine', 'failure_mode' or 'logic_spec'",
            spec_type
        ));
    }
    let symbol_identity = require_non_empty_str(args, "symbol_identity")?;
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("stage2b-session");

    let status = args
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("analyzed");
    if !matches!(status, "analyzed" | "verified" | "invalidated") {
        return Err(format!(
            "Invalid status '{}': expected 'analyzed', 'verified' or 'invalidated' (stale is system-only)",
            status
        ));
    }

    let related_identities: Vec<String> = match args.get("related_identities") {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone())
            .map_err(|e| format!("Invalid related_identities: {}", e))?,
        _ => Vec::new(),
    };

    let ev_val = args
        .get("evidence")
        .ok_or_else(|| "Missing required 'evidence' array".to_string())?;
    let evidences: Vec<SpecEvidenceInput> =
        serde_json::from_value(ev_val.clone()).map_err(|e| format!("Invalid evidence: {}", e))?;
    if evidences.is_empty() {
        return Err("At least one evidence entry is required for spec_record".into());
    }

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    let spec_id = args
        .get("spec_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let prefix = match spec_type {
                "state_machine" => "sm",
                "failure_mode" => "fm",
                _ => "spec",
            };
            format!("{}-{}", prefix, Uuid::new_v4())
        });

    // Check terminal invalidated invariant
    let table_name = match spec_type {
        "state_machine" => "state_machines",
        "failure_mode" => "failure_modes",
        _ => "logic_specs",
    };
    let existing_status: Option<String> = store
        .conn
        .query_row(
            &format!("SELECT status FROM {} WHERE id = ?1", table_name),
            params![spec_id],
            |r| r.get(0),
        )
        .ok();
    if existing_status.as_deref() == Some("invalidated") {
        return Err(format!(
            "Spec '{}' is invalidated (terminal state) and cannot be reactivated or re-verified",
            spec_id
        ));
    }

    // Validate type-specific fields
    let mut type_payload = match spec_type {
        "state_machine" => {
            let name = require_non_empty_str(args, "name")?;
            let states = args
                .get("states")
                .filter(|v| v.is_array())
                .ok_or_else(|| "Missing required 'states' array for state_machine".to_string())?
                .clone();
            let transitions = args
                .get("transitions")
                .filter(|v| v.is_array())
                .ok_or_else(|| {
                    "Missing required 'transitions' array for state_machine".to_string()
                })?
                .clone();
            let invariants = args
                .get("invariants")
                .filter(|v| v.is_array())
                .cloned()
                .unwrap_or_else(|| json!([]));
            json!({
                "name": name,
                "states": states,
                "transitions": transitions,
                "invariants": invariants
            })
        }
        "failure_mode" => {
            let trigger = require_non_empty_str(args, "trigger")?;
            let failure_behavior = require_non_empty_str(args, "failure_behavior")?;
            let recovery_status = require_non_empty_str(args, "recovery_status")?;
            if !matches!(recovery_status, "implemented" | "partial" | "none_observed") {
                return Err(format!(
                    "Invalid recovery_status '{}': expected 'implemented', 'partial' or 'none_observed'",
                    recovery_status
                ));
            }
            let recovery_strategy = args
                .get("recovery_strategy")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            if matches!(recovery_status, "implemented" | "partial") && recovery_strategy.is_none() {
                return Err(format!(
                    "recovery_strategy is required when recovery_status is '{}'",
                    recovery_status
                ));
            }
            if recovery_status == "none_observed" && recovery_strategy.is_some() {
                return Err(
                    "recovery_strategy must be null/omitted when recovery_status is 'none_observed'"
                        .into(),
                );
            }
            let severity = require_non_empty_str(args, "severity")?;
            if !matches!(severity, "low" | "medium" | "high" | "critical") {
                return Err(format!(
                    "Invalid severity '{}': expected 'low', 'medium', 'high' or 'critical'",
                    severity
                ));
            }
            json!({
                "trigger": trigger,
                "failure_behavior": failure_behavior,
                "recovery_status": recovery_status,
                "recovery_strategy": recovery_strategy,
                "severity": severity
            })
        }
        _ => {
            let title = require_non_empty_str(args, "title")?;
            let given_clause = require_non_empty_str(args, "given_clause")?;
            let when_clause = require_non_empty_str(args, "when_clause")?;
            let then_clause = require_non_empty_str(args, "then_clause")?;
            json!({
                "title": title,
                "given_clause": given_clause,
                "when_clause": when_clause,
                "then_clause": then_clause
            })
        }
    };

    // Validate verification criteria when status == "verified"
    let mut verification_basis: Option<String> = None;
    let mut verification_scope: Option<String> = None;
    let mut verified_aspects: Option<Vec<String>> = None;
    let mut invalidation_reason: Option<String> = None;

    if status == "verified" {
        let basis = require_non_empty_str(args, "verification_basis")?;
        if !(basis.starts_with("test_observed")
            || basis.starts_with("runtime_trace")
            || basis.starts_with("deterministic_proof"))
        {
            return Err(
                "verification_basis must start with 'test_observed', 'runtime_trace' or 'deterministic_proof'"
                    .into(),
            );
        }
        let scope = require_non_empty_str(args, "verification_scope")?;
        if !matches!(scope, "full_entity" | "partial_aspect") {
            return Err(format!(
                "Invalid verification_scope '{}': expected 'full_entity' or 'partial_aspect'",
                scope
            ));
        }
        let aspects: Vec<String> = match args.get("verified_aspects") {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone())
                .map_err(|e| format!("Invalid verified_aspects: {}", e))?,
            _ => Vec::new(),
        };
        if scope == "partial_aspect" && aspects.is_empty() {
            return Err(
                "verified_aspects must be a non-empty array when verification_scope is 'partial_aspect'"
                    .into(),
            );
        }

        // Criterion 1: Structural anchoring in current AST
        if !identity_exists_in_ast(repo_root, symbol_identity)? {
            return Err(format!(
                "Cannot mark verified: symbol_identity '{}' does not exist in current AST index",
                symbol_identity
            ));
        }
        for rel_id in &related_identities {
            if !identity_exists_in_ast(repo_root, rel_id)? {
                return Err(format!(
                    "Cannot mark verified: related_identity '{}' does not exist in current AST index",
                    rel_id
                ));
            }
        }

        verification_basis = Some(basis.to_string());
        verification_scope = Some(scope.to_string());
        if !aspects.is_empty() {
            verified_aspects = Some(aspects);
        }
    } else if status == "invalidated" {
        let reason = require_non_empty_str(args, "invalidation_reason")?;
        invalidation_reason = Some(reason.to_string());
    }

    let verification_evidence_refs: Option<Vec<VerificationEvidenceRef>> =
        match args.get("verification_evidence_refs") {
            Some(v) if !v.is_null() => {
                let refs: Vec<VerificationEvidenceRef> = serde_json::from_value(v.clone())
                    .map_err(|e| format!("Invalid verification_evidence_refs: {}", e))?;
                let head_sha = current_head_sha(repo_root);
                for r in &refs {
                    if !matches!(r.provenance_kind.as_str(), "agent_reported" | "artifact_backed") {
                        return Err(format!(
                            "Invalid provenance_kind '{}': expected 'agent_reported' or 'artifact_backed'",
                            r.provenance_kind
                        ));
                    }
                    if r.commit_sha.trim().is_empty()
                        || r.command.trim().is_empty()
                        || r.test_file.trim().is_empty()
                        || r.test_name.trim().is_empty()
                        || r.observed_result.trim().is_empty()
                        || r.aspect.trim().is_empty()
                    {
                        return Err(
                            "verification_evidence_refs entries must have non-empty commit_sha, command, test_file, test_name, observed_result and aspect"
                                .into(),
                        );
                    }
                    if let Some(ref ex_at) = r.executed_at {
                        crate::git_util::validate_rfc3339_timestamp(ex_at).map_err(|e| {
                            format!("Invalid verification_evidence_refs executed_at: {}", e)
                        })?;
                    }
                    if let Some(ref hs) = head_sha {
                        let matches_head = r.commit_sha == *hs
                            || (r.commit_sha.len() >= 7 && hs.starts_with(&r.commit_sha));
                        if !matches_head {
                            return Err(format!(
                                "verification_evidence_refs commit_sha '{}' does not match current HEAD '{}'",
                                r.commit_sha, hs
                            ));
                        }
                    } else if r.commit_sha != "no-git" {
                        return Err(format!(
                            "verification_evidence_refs commit_sha '{}' cannot be verified without git HEAD",
                            r.commit_sha
                        ));
                    }
                    resolve_safe_read_path(repo_root, &r.test_file)?;
                    if status == "verified" && r.observed_result != "passed" {
                        return Err(format!(
                            "Cannot mark verified: verification_evidence_refs observed_result is '{}' (expected 'passed')",
                            r.observed_result
                        ));
                    }
                    if r.provenance_kind == "artifact_backed" {
                        let art_path = r
                            .artifact_path
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "artifact_path is required when provenance_kind is 'artifact_backed'"
                                    .to_string()
                            })?;
                        let expected_sha = r
                            .artifact_sha256
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "artifact_sha256 is required when provenance_kind is 'artifact_backed'"
                                    .to_string()
                            })?;
                        let full_art = resolve_safe_read_path(repo_root, art_path)?;
                        let actual_sha = sha256_file(&full_art)?;
                        if !actual_sha.eq_ignore_ascii_case(expected_sha) {
                            return Err(format!(
                                "artifact_sha256 mismatch for '{}': expected '{}', got '{}'",
                                art_path, expected_sha, actual_sha
                            ));
                        }
                    }
                }
                Some(refs)
            }
            _ => None,
        };

    // Pre-resolve and validate evidences in memory before emitting events
    struct PreparedEvidence {
        file_path: String,
        symbol: Option<String>,
        resolved_sym_id: Option<String>,
        line_start: Option<u64>,
        line_end: Option<u64>,
        file_sha: String,
        block_sha: Option<String>,
        range_sha: Option<String>,
        analyzer: String,
        summary: String,
        covers_aspect: String,
    }

    let mut prepared_evidences = Vec::with_capacity(evidences.len());
    for ev in &evidences {
        if ev.summary.trim().is_empty() {
            return Err("Evidence summary cannot be empty".into());
        }
        let full_path = resolve_safe_read_path(repo_root, &ev.file_path)?;
        let file_sha = sha256_file(&full_path)?;
        let range_sha = match (ev.line_start, ev.line_end) {
            (Some(s), Some(e)) => Some(sha256_line_range(&full_path, s, e)?),
            _ => None,
        };

        let mut resolved_sym_id = ev.symbol_identity.clone();
        if resolved_sym_id.is_none() {
            if let Some(sym) = &ev.symbol {
                if let Ok(rep) = extract_file_blocks_cached(repo_root, &ev.file_path) {
                    let matches: Vec<_> = rep
                        .blocks
                        .into_iter()
                        .filter(|b| b.symbol == *sym || b.symbol.ends_with(&format!(".{}", sym)))
                        .collect();
                    if matches.len() == 1 {
                        resolved_sym_id = Some(matches[0].symbol_identity.clone());
                    }
                }
            }
        }
        if resolved_sym_id.is_none() {
            if let Some((ev_file, _)) = symbol_identity.split_once("::") {
                if ev_file == ev.file_path {
                    resolved_sym_id = Some(symbol_identity.to_string());
                }
            }
        }

        let block_sha = if let Some(sym_id) = resolved_sym_id.as_deref() {
            if let Ok(Some((ast_block, _))) = find_ast_block(repo_root, sym_id) {
                Some(ast_block.block_sha256)
            } else {
                None
            }
        } else {
            None
        };

        let covers_aspect = ev
            .covers_aspect
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "whole_entity".to_string());

        prepared_evidences.push(PreparedEvidence {
            file_path: ev.file_path.clone(),
            symbol: ev.symbol.clone(),
            resolved_sym_id,
            line_start: ev.line_start,
            line_end: ev.line_end,
            file_sha,
            block_sha,
            range_sha,
            analyzer: ev.analyzer.clone().unwrap_or_else(|| "agent_reading".into()),
            summary: ev.summary.clone(),
            covers_aspect,
        });
    }

    if status == "verified" {
        // Criterion 2: Every evidence must have a block hash, belong to a spec identity, and match its AST block range & hash
        for pe in &prepared_evidences {
            let (Some(s), Some(e), Some(_)) = (pe.line_start, pe.line_end, pe.block_sha.as_deref()) else {
                return Err(format!(
                    "Cannot mark verified: evidence in '{}' is missing line_start/line_end for block_sha256",
                    pe.file_path
                ));
            };
            let sym_id = pe.resolved_sym_id.as_deref().ok_or_else(|| {
                format!(
                    "Cannot mark verified: evidence in '{}' could not be resolved to a symbol_identity",
                    pe.file_path
                )
            })?;
            if !sym_id.starts_with(&format!("{}::", pe.file_path)) {
                return Err(format!(
                    "Cannot mark verified: evidence symbol_identity '{}' does not belong to file '{}'",
                    sym_id, pe.file_path
                ));
            }
            if sym_id != symbol_identity && !related_identities.iter().any(|r| r == sym_id) {
                return Err(format!(
                    "Cannot mark verified: evidence symbol_identity '{}' does not belong to spec symbol_identity '{}' or related_identities",
                    sym_id, symbol_identity
                ));
            }
            let Some((ast_block, ast_file_sha)) = find_ast_block(repo_root, sym_id)? else {
                return Err(format!(
                    "Cannot mark verified: evidence symbol_identity '{}' does not exist in current AST index",
                    sym_id
                ));
            };
            if pe.file_sha != ast_file_sha {
                return Err(format!(
                    "Cannot mark verified: evidence file_sha256 mismatch for '{}'",
                    pe.file_path
                ));
            }
            if s < ast_block.line_start as u64 || e > ast_block.line_end as u64 {
                return Err(format!(
                    "Cannot mark verified: evidence line range {}..{} in '{}' is outside AST block '{}' ({}..{})",
                    s, e, pe.file_path, sym_id, ast_block.line_start, ast_block.line_end
                ));
            }
            let full_path = resolve_safe_read_path(repo_root, &pe.file_path)?;
            let raw_bytes = std::fs::read(&full_path)
                .map_err(|err| format!("Failed to read '{}' for block hash check: {}", pe.file_path, err))?;
            if ast_block.byte_end > raw_bytes.len()
                || sha256_bytes(&raw_bytes[ast_block.byte_start..ast_block.byte_end])
                    != ast_block.block_sha256
            {
                return Err(format!(
                    "Cannot mark verified: AST block_sha256 mismatch for '{}' on disk",
                    sym_id
                ));
            }
        }

        // Primary symbol_identity must be backed by at least one evidence
        if !prepared_evidences
            .iter()
            .any(|pe| pe.resolved_sym_id.as_deref() == Some(symbol_identity))
        {
            return Err(format!(
                "Cannot mark verified: no evidence is linked to primary symbol_identity '{}'",
                symbol_identity
            ));
        }

        // Every related_identity must be backed by at least one evidence when verifying full_entity
        // Criterion 3: Coherence between verification_scope, verified_aspects, and covers_aspect
        match verification_scope.as_deref() {
            Some("full_entity") => {
                if verified_aspects.as_ref().map_or(false, |a| !a.is_empty()) {
                    return Err(
                        "Cannot mark verified: verified_aspects must be empty when verification_scope is 'full_entity'"
                            .into(),
                    );
                }
                for rel_id in &related_identities {
                    if !prepared_evidences
                        .iter()
                        .any(|pe| pe.resolved_sym_id.as_deref() == Some(rel_id.as_str()))
                    {
                        return Err(format!(
                            "Cannot mark verified: no evidence is linked to related_identity '{}'",
                            rel_id
                        ));
                    }
                }
                if !prepared_evidences.iter().any(|pe| {
                    pe.resolved_sym_id.as_deref() == Some(symbol_identity)
                        && pe.covers_aspect == "whole_entity"
                }) {
                    return Err(
                        "Cannot mark verified: verification_scope 'full_entity' requires at least one evidence on primary symbol_identity with covers_aspect 'whole_entity'"
                            .into(),
                    );
                }
            }
            Some("partial_aspect") => {
                let aspects = verified_aspects.as_deref().unwrap_or(&[]);
                for aspect in aspects {
                    if !prepared_evidences.iter().any(|pe| {
                        pe.covers_aspect == *aspect
                            && pe.resolved_sym_id.as_deref().map_or(false, |sid| {
                                sid == symbol_identity || related_identities.iter().any(|r| r == sid)
                            })
                    }) {
                        return Err(format!(
                            "Cannot mark verified: verified_aspect '{}' is not covered by any evidence linked to the spec's symbols",
                            aspect
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    // Record evidences & build evidence_links atomically in a single batch
    let mut evidence_links = Vec::new();
    let mut batch = Vec::with_capacity(prepared_evidences.len() + 1);
    for pe in &prepared_evidences {
        let ev_id = format!("ev-{}", Uuid::new_v4());
        batch.push(crate::storage::BatchEventSpec {
            session_id: session_id.to_string(),
            entity_type: "evidence".to_string(),
            entity_id: ev_id.clone(),
            action: "created".to_string(),
            payload: json!({
                "file_path": pe.file_path,
                "symbol": pe.symbol,
                "symbol_identity": pe.resolved_sym_id,
                "line_start": pe.line_start,
                "line_end": pe.line_end,
                "file_sha256": pe.file_sha,
                "block_sha256": pe.block_sha,
                "range_sha256": pe.range_sha,
                "analyzer": pe.analyzer,
                "summary": pe.summary
            }),
            git_ref: git_ref.clone(),
            explicit_ts: None,
        });

        evidence_links.push(json!({
            "evidence_id": ev_id,
            "symbol_identity": pe.resolved_sym_id,
            "covers_aspect": pe.covers_aspect
        }));
    }

    let action = if status == "invalidated" {
        "invalidated"
    } else {
        "upserted"
    };

    if let Some(obj) = type_payload.as_object_mut() {
        obj.insert("symbol_identity".into(), json!(symbol_identity));
        obj.insert("related_identities".into(), json!(related_identities));
        obj.insert("status".into(), json!(status));
        obj.insert("verification_basis".into(), json!(verification_basis));
        obj.insert("verification_scope".into(), json!(verification_scope));
        obj.insert("verified_aspects".into(), json!(verified_aspects));
        obj.insert(
            "verification_evidence_refs".into(),
            json!(verification_evidence_refs),
        );
        obj.insert("invalidation_reason".into(), json!(invalidation_reason));
        obj.insert("evidence_links".into(), json!(evidence_links));
    }

    batch.push(crate::storage::BatchEventSpec {
        session_id: session_id.to_string(),
        entity_type: spec_type.to_string(),
        entity_id: spec_id.clone(),
        action: action.to_string(),
        payload: type_payload,
        git_ref: git_ref.clone(),
        explicit_ts: None,
    });
    store.record_events_batch(batch)?;

    Ok(ToolEnvelope {
        ok: true,
        tool: "spec_record".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "spec_id": spec_id,
            "spec_type": spec_type,
            "symbol_identity": symbol_identity,
            "status": status,
            "action": action,
            "evidence_links": evidence_links
        }),
        next_steps: vec![NextStep {
            tool: "spec_query".into(),
            reason: "Consulta la especificación persistida y sus evidencias vinculadas.".into(),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "entity_type": spec_type,
                "symbol_identity": symbol_identity
            }),
        }],
        warnings: vec![],
    })
}

fn load_spec_evidence_links(store: &KnowledgeStore, spec_id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT se.evidence_id, se.symbol_identity, se.covers_aspect, e.file_path, e.line_start, e.line_end, e.file_sha256, e.block_sha256, e.summary
             FROM spec_evidence se
             LEFT JOIN evidence e ON e.id = se.evidence_id
             WHERE se.spec_id = ?1
             ORDER BY se.covers_aspect ASC, se.evidence_id ASC",
        )
        .map_err(|e| format!("spec_evidence query error: {}", e))?;
    let rows = stmt
        .query_map(params![spec_id], |r| {
            Ok(json!({
                "evidence_id": r.get::<_, String>(0)?,
                "symbol_identity": r.get::<_, Option<String>>(1)?,
                "covers_aspect": r.get::<_, String>(2)?,
                "file_path": r.get::<_, Option<String>>(3)?,
                "line_start": r.get::<_, Option<i64>>(4)?,
                "line_end": r.get::<_, Option<i64>>(5)?,
                "file_sha256": r.get::<_, Option<String>>(6)?,
                "block_sha256": r.get::<_, Option<String>>(7)?,
                "summary": r.get::<_, Option<String>>(8)?
            }))
        })
        .map_err(|e| format!("spec_evidence map error: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows)
}

fn matches_filters(
    symbol_identity: &str,
    related_json: Option<&str>,
    status: &str,
    evidence_links: &[Value],
    filter_sym: Option<&str>,
    filter_file: Option<&str>,
    filter_status: Option<&str>,
    include_stale: bool,
) -> bool {
    if !include_stale && status == "stale" {
        return false;
    }
    if let Some(st) = filter_status {
        if status != st {
            return false;
        }
    }
    if let Some(sym) = filter_sym {
        let mut matched = symbol_identity == sym;
        if !matched {
            if let Some(rel_str) = related_json {
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(rel_str) {
                    matched = arr.iter().any(|s| s == sym);
                }
            }
        }
        if !matched {
            return false;
        }
    }
    if let Some(fp) = filter_file {
        let prefix = format!("{}::", fp);
        let in_main = symbol_identity.starts_with(&prefix);
        let in_ev = evidence_links
            .iter()
            .any(|el| el["file_path"].as_str() == Some(fp));
        if !in_main && !in_ev {
            return false;
        }
    }
    true
}

pub fn handle_spec_query(args: &Value) -> Result<ToolEnvelope, String> {
    let repo_path_str = require_non_empty_str(args, "repo_path")?;
    let entity_type = args
        .get("entity_type")
        .and_then(|v| v.as_str())
        .unwrap_or("all");
    if !matches!(
        entity_type,
        "all" | "discrepancy" | "state_machine" | "failure_mode" | "logic_spec"
    ) {
        return Err(format!("Invalid entity_type '{}'", entity_type));
    }
    let filter_sym = args.get("symbol_identity").and_then(|v| v.as_str());
    let filter_file = args.get("file_path").and_then(|v| v.as_str());
    let filter_status = args.get("status").and_then(|v| v.as_str());
    let include_stale = args
        .get("include_stale")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let (store, _) = KnowledgeStore::open_and_sync(&profile)?;
    let git_ref = current_git_ref(Path::new(&profile.repo_path));

    let mut discrepancies = Vec::new();
    if matches!(entity_type, "all" | "discrepancy") {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT id, kind, claim_a_id, claim_b_id, description, status, resolution_note, resolution_rationale, resolving_evidence_id, resolved_at, updated_at, resolution_kind
                 FROM discrepancies ORDER BY updated_at DESC, id ASC",
            )
            .map_err(|e| format!("discrepancies query error: {}", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, Option<String>>(11)?,
                ))
            })
            .map_err(|e| format!("discrepancies map error: {}", e))?;
        for row in rows.flatten() {
            if let Some(st) = filter_status {
                if row.5 != st {
                    continue;
                }
            }
            if filter_sym.is_some() || filter_file.is_some() {
                let mut claim_ids: HashSet<String> = HashSet::new();
                claim_ids.insert(row.2.clone());
                if let Some(cb) = &row.3 {
                    claim_ids.insert(cb.clone());
                }
                let mut matched = false;
                for cid in claim_ids {
                    let mut cstmt = store
                        .conn
                        .prepare(
                            "SELECT e.file_path, e.raw_json FROM claim_evidence ce JOIN evidence e ON e.id = ce.evidence_id WHERE ce.claim_id = ?1",
                        )
                        .map_err(|e| format!("claim_evidence query error: {}", e))?;
                    let crows = cstmt
                        .query_map(params![cid], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                        })
                        .map_err(|e| format!("claim_evidence map error: {}", e))?;
                    for (fp, raw_json) in crows.flatten() {
                        let raw: Value = serde_json::from_str(&raw_json).unwrap_or(Value::Null);
                        let sym_ok = filter_sym
                            .map(|s| raw["symbol_identity"].as_str() == Some(s))
                            .unwrap_or(true);
                        let file_ok = filter_file.map(|f| fp == f).unwrap_or(true);
                        if sym_ok && file_ok {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        break;
                    }
                }
                if !matched {
                    continue;
                }
            }
            discrepancies.push(json!({
                "id": row.0,
                "kind": row.1,
                "claim_a_id": row.2,
                "claim_b_id": row.3,
                "description": row.4,
                "status": row.5,
                "resolution_note": row.6,
                "resolution_rationale": row.7,
                "resolving_evidence_id": row.8,
                "resolved_at": row.9,
                "updated_at": row.10,
                "resolution_kind": row.11
            }));
        }
    }

    let mut state_machines = Vec::new();
    if matches!(entity_type, "all" | "state_machine") {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT id, name, symbol_identity, related_identities_json, states_json, transitions_json, invariants_json, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref, updated_at, verification_evidence_refs_json
                 FROM state_machines ORDER BY updated_at DESC, id ASC",
            )
            .map_err(|e| format!("state_machines query error: {}", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, String>(12)?,
                    r.get::<_, String>(13)?,
                    r.get::<_, Option<String>>(14)?,
                ))
            })
            .map_err(|e| format!("state_machines map error: {}", e))?;
        for row in rows.flatten() {
            let ev_links = load_spec_evidence_links(&store, &row.0)?;
            if !matches_filters(
                &row.2,
                row.3.as_deref(),
                &row.7,
                &ev_links,
                filter_sym,
                filter_file,
                filter_status,
                include_stale,
            ) {
                continue;
            }
            state_machines.push(json!({
                "id": row.0,
                "name": row.1,
                "symbol_identity": row.2,
                "related_identities": row.3.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(json!([])),
                "states": serde_json::from_str::<Value>(&row.4).unwrap_or(json!([])),
                "transitions": serde_json::from_str::<Value>(&row.5).unwrap_or(json!([])),
                "invariants": serde_json::from_str::<Value>(&row.6).unwrap_or(json!([])),
                "status": row.7,
                "verification_basis": row.8,
                "verification_scope": row.9,
                "verified_aspects": row.10.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "verification_evidence_refs": row.14.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "invalidation_reason": row.11,
                "git_ref": row.12,
                "updated_at": row.13,
                "evidence_links": ev_links
            }));
        }
    }

    let mut failure_modes = Vec::new();
    if matches!(entity_type, "all" | "failure_mode") {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT id, symbol_identity, related_identities_json, trigger, failure_behavior, recovery_status, recovery_strategy, severity, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref, updated_at, verification_evidence_refs_json
                 FROM failure_modes ORDER BY updated_at DESC, id ASC",
            )
            .map_err(|e| format!("failure_modes query error: {}", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                    r.get::<_, Option<String>>(15)?,
                ))
            })
            .map_err(|e| format!("failure_modes map error: {}", e))?;
        for row in rows.flatten() {
            let ev_links = load_spec_evidence_links(&store, &row.0)?;
            if !matches_filters(
                &row.1,
                row.2.as_deref(),
                &row.8,
                &ev_links,
                filter_sym,
                filter_file,
                filter_status,
                include_stale,
            ) {
                continue;
            }
            failure_modes.push(json!({
                "id": row.0,
                "symbol_identity": row.1,
                "related_identities": row.2.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(json!([])),
                "trigger": row.3,
                "failure_behavior": row.4,
                "recovery_status": row.5,
                "recovery_strategy": row.6,
                "severity": row.7,
                "status": row.8,
                "verification_basis": row.9,
                "verification_scope": row.10,
                "verified_aspects": row.11.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "verification_evidence_refs": row.15.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "invalidation_reason": row.12,
                "git_ref": row.13,
                "updated_at": row.14,
                "evidence_links": ev_links
            }));
        }
    }

    let mut logic_specs = Vec::new();
    if matches!(entity_type, "all" | "logic_spec") {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT id, symbol_identity, related_identities_json, title, given_clause, when_clause, then_clause, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref, updated_at, verification_evidence_refs_json
                 FROM logic_specs ORDER BY updated_at DESC, id ASC",
            )
            .map_err(|e| format!("logic_specs query error: {}", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, String>(12)?,
                    r.get::<_, String>(13)?,
                    r.get::<_, Option<String>>(14)?,
                ))
            })
            .map_err(|e| format!("logic_specs map error: {}", e))?;
        for row in rows.flatten() {
            let ev_links = load_spec_evidence_links(&store, &row.0)?;
            if !matches_filters(
                &row.1,
                row.2.as_deref(),
                &row.7,
                &ev_links,
                filter_sym,
                filter_file,
                filter_status,
                include_stale,
            ) {
                continue;
            }
            logic_specs.push(json!({
                "id": row.0,
                "symbol_identity": row.1,
                "related_identities": row.2.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(json!([])),
                "title": row.3,
                "given_clause": row.4,
                "when_clause": row.5,
                "then_clause": row.6,
                "status": row.7,
                "verification_basis": row.8,
                "verification_scope": row.9,
                "verified_aspects": row.10.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "verification_evidence_refs": row.14.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "invalidation_reason": row.11,
                "git_ref": row.12,
                "updated_at": row.13,
                "evidence_links": ev_links
            }));
        }
    }

    Ok(ToolEnvelope {
        ok: true,
        tool: "spec_query".into(),
        project_id: profile.project_id,
        git_ref,
        data: json!({
            "discrepancies": discrepancies,
            "state_machines": state_machines,
            "failure_modes": failure_modes,
            "logic_specs": logic_specs
        }),
        next_steps: vec![],
        warnings: vec![],
    })
}
