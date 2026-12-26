use crate::blocks::extract_file_blocks;
use crate::git_util::{resolve_safe_read_path, sha256_file, sha256_line_range};
use crate::models::{HistoryEvent, ProjectProfile};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use uuid::Uuid;

struct FileLock {
    file: fs::File,
}

impl FileLock {
    fn acquire(events_path: &str) -> Result<Self, String> {
        let lock_path = Path::new(events_path)
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(".lock");
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create lock dir: {}", e))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&lock_path)
            .map_err(|e| format!("Failed to open lock {}: {}", lock_path.display(), e))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(fs::TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "Timeout acquiring exclusive lock {}",
                            lock_path.display()
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(fs::TryLockError::Error(e)) => {
                    return Err(format!(
                        "Failed to acquire lock {}: {}",
                        lock_path.display(),
                        e
                    ));
                }
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[derive(Debug, Clone)]
pub struct BatchEventSpec {
    pub session_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub action: String,
    pub payload: Value,
    pub git_ref: String,
    pub explicit_ts: Option<String>,
}

pub struct KnowledgeStore {
    pub conn: Connection,
    pub events_path: String,
}

impl KnowledgeStore {
    pub fn open_and_sync(profile: &ProjectProfile) -> Result<(Self, bool), String> {
        let db_path = Path::new(&profile.db_path);
        let db_existed = db_path.exists();

        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create db parent dir: {}", e))?;
        }

        let conn = Connection::open(db_path)
            .map_err(|e| format!("Failed to open SQLite {}: {}", db_path.display(), e))?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| format!("Failed to set SQLite busy_timeout: {}", e))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("Failed to enable WAL: {}", e))?;

        let mut store = Self {
            conn,
            events_path: profile.events_path.clone(),
        };
        store.init_schema()?;

        let _lock = FileLock::acquire(&store.events_path)?;
        let rebuilt = store.sync_from_events_if_needed(!db_existed)?;
        Ok((store, rebuilt))
    }

    fn init_schema(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                mode TEXT NOT NULL,
                goal TEXT NOT NULL,
                success_criteria TEXT NOT NULL,
                git_ref TEXT NOT NULL,
                status TEXT NOT NULL,
                next_steps_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS evidence (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                symbol TEXT,
                line_start INTEGER,
                line_end INTEGER,
                git_ref TEXT NOT NULL,
                file_sha256 TEXT NOT NULL,
                block_sha256 TEXT,
                analyzer TEXT NOT NULL,
                summary TEXT NOT NULL,
                raw_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS claims (
                id TEXT PRIMARY KEY,
                dimension TEXT NOT NULL,
                statement TEXT NOT NULL,
                epistemic_kind TEXT NOT NULL,
                status TEXT NOT NULL,
                confidence REAL NOT NULL,
                git_ref TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                block_spec_json TEXT
            );
            CREATE TABLE IF NOT EXISTS claim_evidence (
                claim_id TEXT NOT NULL,
                evidence_id TEXT NOT NULL,
                PRIMARY KEY (claim_id, evidence_id)
            );
            CREATE TABLE IF NOT EXISTS relations (
                id TEXT PRIMARY KEY,
                from_ref TEXT NOT NULL,
                to_ref TEXT NOT NULL,
                epistemic_origin TEXT NOT NULL,
                semantic_type TEXT NOT NULL,
                evidence_id TEXT,
                git_ref TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS discrepancies (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                claim_a_id TEXT NOT NULL,
                claim_b_id TEXT,
                description TEXT NOT NULL,
                status TEXT NOT NULL,
                resolution_note TEXT,
                resolution_rationale TEXT,
                resolving_evidence_id TEXT,
                resolved_at TEXT,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS state_machines (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                symbol_identity TEXT NOT NULL,
                related_identities_json TEXT,
                states_json TEXT NOT NULL,
                transitions_json TEXT NOT NULL,
                invariants_json TEXT NOT NULL,
                status TEXT NOT NULL,
                verification_basis TEXT,
                verification_scope TEXT,
                verified_aspects_json TEXT,
                invalidation_reason TEXT,
                git_ref TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS failure_modes (
                id TEXT PRIMARY KEY,
                symbol_identity TEXT NOT NULL,
                related_identities_json TEXT,
                trigger TEXT NOT NULL,
                failure_behavior TEXT NOT NULL,
                recovery_status TEXT NOT NULL,
                recovery_strategy TEXT,
                severity TEXT NOT NULL,
                status TEXT NOT NULL,
                verification_basis TEXT,
                verification_scope TEXT,
                verified_aspects_json TEXT,
                invalidation_reason TEXT,
                git_ref TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS logic_specs (
                id TEXT PRIMARY KEY,
                symbol_identity TEXT NOT NULL,
                related_identities_json TEXT,
                title TEXT NOT NULL,
                given_clause TEXT NOT NULL,
                when_clause TEXT NOT NULL,
                then_clause TEXT NOT NULL,
                status TEXT NOT NULL,
                verification_basis TEXT,
                verification_scope TEXT,
                verified_aspects_json TEXT,
                invalidation_reason TEXT,
                git_ref TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS spec_evidence (
                spec_id TEXT NOT NULL,
                evidence_id TEXT NOT NULL,
                symbol_identity TEXT,
                covers_aspect TEXT NOT NULL DEFAULT 'whole_entity',
                PRIMARY KEY (spec_id, evidence_id, covers_aspect)
            );
            CREATE TABLE IF NOT EXISTS twin_projections (
                source_path TEXT PRIMARY KEY,
                twin_path TEXT NOT NULL,
                git_ref TEXT NOT NULL,
                file_sha256 TEXT NOT NULL,
                units_json TEXT NOT NULL,
                validity TEXT NOT NULL,
                synced_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS history_events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                event_id TEXT UNIQUE NOT NULL,
                session_id TEXT NOT NULL,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                action TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                git_ref TEXT NOT NULL,
                ts TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sync_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS system_surface_artifacts (
                path TEXT PRIMARY KEY,
                primary_role TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                bytes INTEGER NOT NULL,
                git_ref TEXT NOT NULL,
                scanned_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS system_surface_observations (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                file_path TEXT NOT NULL,
                line INTEGER NOT NULL,
                symbol_or_value TEXT NOT NULL,
                detail TEXT NOT NULL,
                git_ref TEXT NOT NULL,
                scanned_at TEXT NOT NULL
            );
            ",
            )
            .map_err(|e| format!("Failed to init schema: {}", e))?;
        let _ = self.conn.execute("ALTER TABLE claims ADD COLUMN block_spec_json TEXT", []);
        let _ = self.conn.execute("ALTER TABLE discrepancies ADD COLUMN resolution_rationale TEXT", []);
        let _ = self.conn.execute("ALTER TABLE discrepancies ADD COLUMN resolving_evidence_id TEXT", []);
        let _ = self.conn.execute("ALTER TABLE discrepancies ADD COLUMN resolved_at TEXT", []);
        let _ = self.conn.execute("ALTER TABLE discrepancies ADD COLUMN resolution_kind TEXT", []);
        let _ = self.conn.execute("ALTER TABLE state_machines ADD COLUMN verification_evidence_refs_json TEXT", []);
        let _ = self.conn.execute("ALTER TABLE failure_modes ADD COLUMN verification_evidence_refs_json TEXT", []);
        let _ = self.conn.execute("ALTER TABLE logic_specs ADD COLUMN verification_evidence_refs_json TEXT", []);
        Ok(())
    }

    fn sync_from_events_if_needed(&mut self, force_rebuild: bool) -> Result<bool, String> {
        let events_file = Path::new(&self.events_path);
        if !events_file.exists() {
            return Ok(false);
        }

        let current_sha = sha256_file(events_file)?;
        let stored_sha: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM sync_meta WHERE key = 'events_sha256'",
                [],
                |r| r.get(0),
            )
            .ok();

        let db_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM history_events", [], |r| r.get(0))
            .map_err(|e| format!("Failed to count history_events: {}", e))?;

        let file = fs::File::open(events_file)
            .map_err(|e| format!("Failed to open {}: {}", events_file.display(), e))?;
        let reader = BufReader::new(file);
        let raw_lines: Vec<String> = reader
            .lines()
            .enumerate()
            .map(|(idx, res)| {
                res.map_err(|e| format!("Error reading events.jsonl line {}: {}", idx + 1, e))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let last_non_empty_idx = raw_lines.iter().rposition(|l| !l.trim().is_empty());

        let mut events = Vec::new();
        for (idx, line) in raw_lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let ev: HistoryEvent = serde_json::from_str(trimmed).map_err(|e| {
                let pos_note = if Some(idx) == last_non_empty_idx {
                    "last non-empty line"
                } else {
                    "mid-file line"
                };
                format!(
                    "Invalid event JSON on line {} ({} in {}): {}. The log was NOT modified automatically; inspect and manually recover/back up the corrupted tail before running context_resume.",
                    idx + 1,
                    pos_note,
                    self.events_path,
                    e
                )
            })?;
            if ev.schema_version != 1 {
                return Err(format!(
                    "Unsupported event schema_version {} on line {}: only schema_version 1 is supported",
                    ev.schema_version,
                    idx + 1
                ));
            }
            events.push(ev);
        }

        if !force_rebuild
            && stored_sha.as_deref() == Some(current_sha.as_str())
            && (events.len() as i64) == db_count
        {
            return Ok(false);
        }

        // Rebuild cleanly from events.jsonl inside an atomic transaction
        self.conn
            .execute_batch("BEGIN IMMEDIATE;")
            .map_err(|e| format!("Failed to begin rebuild transaction: {}", e))?;

        let rebuild_res: Result<(), String> = (|| {
            self.conn
                .execute_batch(
                    "
                    DELETE FROM sessions;
                    DELETE FROM evidence;
                    DELETE FROM claims;
                    DELETE FROM claim_evidence;
                    DELETE FROM relations;
                    DELETE FROM discrepancies;
                    DELETE FROM state_machines;
                    DELETE FROM failure_modes;
                    DELETE FROM logic_specs;
                    DELETE FROM spec_evidence;
                    DELETE FROM twin_projections;
                    DELETE FROM history_events;
                    DELETE FROM sync_meta;
                    DELETE FROM system_surface_artifacts;
                    DELETE FROM system_surface_observations;
                    ",
                )
                .map_err(|e| format!("Failed to clear tables for rebuild: {}", e))?;

            for ev in &events {
                self.apply_event_to_db(ev)?;
            }

            self.conn
                .execute(
                    "INSERT OR REPLACE INTO sync_meta (key, value) VALUES ('events_sha256', ?1)",
                    params![current_sha],
                )
                .map_err(|e| format!("Failed to update sync_meta: {}", e))?;
            Ok(())
        })();

        if let Err(err) = rebuild_res {
            let _ = self.conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
        self.conn
            .execute_batch("COMMIT;")
            .map_err(|e| format!("Failed to commit rebuild transaction: {}", e))?;

        Ok(true)
    }

    pub fn record_event(
        &mut self,
        session_id: &str,
        entity_type: &str,
        entity_id: &str,
        action: &str,
        payload: Value,
        git_ref: &str,
    ) -> Result<HistoryEvent, String> {
        self.record_event_with_ts(session_id, entity_type, entity_id, action, payload, git_ref, None)
    }

    pub fn record_event_with_ts(
        &mut self,
        session_id: &str,
        entity_type: &str,
        entity_id: &str,
        action: &str,
        payload: Value,
        git_ref: &str,
        explicit_ts: Option<&str>,
    ) -> Result<HistoryEvent, String> {
        let mut out = self.record_events_batch(vec![BatchEventSpec {
            session_id: session_id.to_string(),
            entity_type: entity_type.to_string(),
            entity_id: entity_id.to_string(),
            action: action.to_string(),
            payload,
            git_ref: git_ref.to_string(),
            explicit_ts: explicit_ts.map(|s| s.to_string()),
        }])?;
        Ok(out.remove(0))
    }

    pub fn record_events_batch(
        &mut self,
        specs: Vec<BatchEventSpec>,
    ) -> Result<Vec<HistoryEvent>, String> {
        self.record_events_batch_with(|_| Ok(()), specs)
    }

    /// Atomically validates preconditions, appends all events in `specs` to `events.jsonl`
    /// under a single `FileLock`, and applies them in a single `BEGIN IMMEDIATE ... COMMIT`
    /// SQLite transaction. `events.jsonl` remains the source of truth.
    pub fn record_events_batch_with<F>(
        &mut self,
        precondition: F,
        specs: Vec<BatchEventSpec>,
    ) -> Result<Vec<HistoryEvent>, String>
    where
        F: FnOnce(&Connection) -> Result<(), String>,
    {
        let _lock = FileLock::acquire(&self.events_path)?;
        self.sync_from_events_if_needed(false)?;
        precondition(&self.conn)?;

        if specs.is_empty() {
            return Ok(Vec::new());
        }

        let mut events = Vec::with_capacity(specs.len());
        let mut batch_buf = String::new();
        for spec in specs {
            let ts = match spec.explicit_ts.as_deref() {
                Some(raw) => crate::git_util::validate_rfc3339_timestamp(raw)?,
                None => crate::git_util::now_utc_rfc3339(),
            };
            let ev = HistoryEvent {
                schema_version: 1,
                event_id: Uuid::new_v4().to_string(),
                session_id: spec.session_id,
                entity_type: spec.entity_type,
                entity_id: spec.entity_id,
                action: spec.action,
                payload: spec.payload,
                git_ref: spec.git_ref,
                ts,
            };
            let line = serde_json::to_string(&ev)
                .map_err(|e| format!("Failed to serialize event: {}", e))?;
            batch_buf.push_str(&line);
            batch_buf.push('\n');
            events.push(ev);
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.events_path)
            .map_err(|e| format!("Failed to open {} for append: {}", self.events_path, e))?;
        let prev_len = file
            .metadata()
            .map_err(|e| format!("Failed to stat {}: {}", self.events_path, e))?
            .len();

        let write_res = (|| -> std::io::Result<()> {
            file.write_all(batch_buf.as_bytes())?;
            file.flush()?;
            file.sync_data()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = file.set_len(prev_len);
            let _ = file.sync_data();
            return Err(format!("Failed to append event batch: {}", e));
        }

        self.project_persisted_batch(&events, None)?;
        Ok(events)
    }

    pub fn project_persisted_batch(
        &mut self,
        events: &[HistoryEvent],
        sha_override: Option<Result<String, String>>,
    ) -> Result<(), String> {
        let post_persist_res: Result<(), String> = (|| {
            let updated_sha = match sha_override {
                Some(res) => res?,
                None => sha256_file(Path::new(&self.events_path))?,
            };
            self.conn
                .execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| format!("Failed to begin batch transaction: {}", e))?;
            let tx_res: Result<(), String> = (|| {
                for ev in events {
                    self.apply_event_to_db(ev)?;
                }
                self.conn
                    .execute(
                        "INSERT OR REPLACE INTO sync_meta (key, value) VALUES ('events_sha256', ?1)",
                        params![updated_sha],
                    )
                    .map_err(|e| format!("Failed to update sync_meta after batch append: {}", e))?;
                Ok(())
            })();
            if let Err(err) = tx_res {
                let _ = self.conn.execute_batch("ROLLBACK;");
                return Err(err);
            }
            self.conn
                .execute_batch("COMMIT;")
                .map_err(|e| format!("Failed to commit batch transaction: {}", e))?;
            Ok(())
        })();

        if let Err(err) = post_persist_res {
            if self.sync_from_events_if_needed(true).is_ok() {
                return Ok(());
            }
            return Err(format!(
                "Events WERE persisted to events.jsonl, but post-persistence projection failed ({}). SQLite requires synchronization from events.jsonl (e.g., via context_resume); DO NOT blindly retry this operation to avoid semantic duplication.",
                err
            ));
        }

        Ok(())
    }

    fn apply_event_to_db(&self, ev: &HistoryEvent) -> Result<(), String> {
        let payload_str = serde_json::to_string(&ev.payload)
            .map_err(|e| format!("Serialize payload error: {}", e))?;

        self.conn
            .execute(
                "INSERT OR IGNORE INTO history_events (event_id, session_id, entity_type, entity_id, action, payload_json, git_ref, ts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    ev.event_id,
                    ev.session_id,
                    ev.entity_type,
                    ev.entity_id,
                    ev.action,
                    payload_str,
                    ev.git_ref,
                    ev.ts
                ],
            )
            .map_err(|e| format!("Failed to insert history_event: {}", e))?;

        match ev.entity_type.as_str() {
            "session" => {
                let mode = ev.payload["mode"].as_str().unwrap_or("panoramic");
                let goal = ev.payload["goal"].as_str().unwrap_or("");
                let success_criteria = ev.payload["success_criteria"].as_str().unwrap_or("");
                let status = ev.payload["status"].as_str().unwrap_or("active");
                let next_steps = ev.payload["next_steps"].to_string();
                self.conn
                    .execute(
                        "INSERT INTO sessions (id, mode, goal, success_criteria, git_ref, status, next_steps_json, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
                         ON CONFLICT(id) DO UPDATE SET
                           mode=excluded.mode,
                           goal=excluded.goal,
                           success_criteria=excluded.success_criteria,
                           git_ref=excluded.git_ref,
                           status=excluded.status,
                           next_steps_json=excluded.next_steps_json,
                           updated_at=excluded.updated_at",
                        params![
                            ev.entity_id,
                            mode,
                            goal,
                            success_criteria,
                            ev.git_ref,
                            status,
                            next_steps,
                            ev.ts
                        ],
                    )
                    .map_err(|e| format!("Failed to apply session event: {}", e))?;
            }
            "evidence" => {
                let file_path = ev.payload["file_path"].as_str().unwrap_or("");
                let symbol = ev.payload["symbol"].as_str();
                let line_start = ev.payload["line_start"].as_i64();
                let line_end = ev.payload["line_end"].as_i64();
                let file_sha256 = ev.payload["file_sha256"].as_str().unwrap_or("");
                let block_sha256 = ev.payload["block_sha256"].as_str();
                let analyzer = ev.payload["analyzer"].as_str().unwrap_or("agent_reading");
                let summary = ev.payload["summary"].as_str().unwrap_or("");
                self.conn
                    .execute(
                        "INSERT OR REPLACE INTO evidence (id, file_path, symbol, line_start, line_end, git_ref, file_sha256, block_sha256, analyzer, summary, raw_json, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                        params![
                            ev.entity_id,
                            file_path,
                            symbol,
                            line_start,
                            line_end,
                            ev.git_ref,
                            file_sha256,
                            block_sha256,
                            analyzer,
                            summary,
                            payload_str,
                            ev.ts
                        ],
                    )
                    .map_err(|e| format!("Failed to apply evidence event: {}", e))?;
            }
            "claim" => {
                let dimension = ev.payload["dimension"].as_str().unwrap_or("general");
                let statement = ev.payload["statement"].as_str().unwrap_or("");
                let epistemic_kind = ev.payload["epistemic_kind"]
                    .as_str()
                    .unwrap_or("direct_evidence");
                let status = ev.payload["status"].as_str().unwrap_or("analyzed");
                let confidence = ev.payload["confidence"].as_f64().unwrap_or(0.8);
                let block_spec_json = ev
                    .payload
                    .get("block_spec")
                    .filter(|v| !v.is_null())
                    .map(|v| v.to_string());
                self.conn
                    .execute(
                        "INSERT INTO claims (id, dimension, statement, epistemic_kind, status, confidence, git_ref, updated_at, block_spec_json)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                         ON CONFLICT(id) DO UPDATE SET
                           dimension=excluded.dimension,
                           statement=excluded.statement,
                           epistemic_kind=excluded.epistemic_kind,
                           status=excluded.status,
                           confidence=excluded.confidence,
                           git_ref=excluded.git_ref,
                           updated_at=excluded.updated_at,
                           block_spec_json=COALESCE(excluded.block_spec_json, claims.block_spec_json)",
                        params![
                            ev.entity_id,
                            dimension,
                            statement,
                            epistemic_kind,
                            status,
                            confidence,
                            ev.git_ref,
                            ev.ts,
                            block_spec_json
                        ],
                    )
                    .map_err(|e| format!("Failed to apply claim event: {}", e))?;

                if let Some(ev_ids) = ev.payload["evidence_ids"].as_array() {
                    if !ev_ids.is_empty() && ev.action == "upserted" {
                        self.conn
                            .execute(
                                "DELETE FROM claim_evidence WHERE claim_id = ?1",
                                params![ev.entity_id],
                            )
                            .map_err(|e| format!("Failed to clear old claim_evidence: {}", e))?;
                    }
                    for eid in ev_ids {
                        if let Some(eid_str) = eid.as_str() {
                            self.conn
                                .execute(
                                    "INSERT OR IGNORE INTO claim_evidence (claim_id, evidence_id) VALUES (?1, ?2)",
                                    params![ev.entity_id, eid_str],
                                )
                                .map_err(|e| format!("Failed to link claim_evidence: {}", e))?;
                        }
                    }
                }
            }
            "relation" => {
                let from_ref = ev.payload["from_ref"].as_str().unwrap_or("");
                let to_ref = ev.payload["to_ref"].as_str().unwrap_or("");
                let epistemic_origin = ev.payload["epistemic_origin"]
                    .as_str()
                    .unwrap_or("static_reference");
                let semantic_type = ev.payload["semantic_type"].as_str().unwrap_or("depends_on");
                let evidence_id = ev.payload["evidence_id"].as_str();
                self.conn
                    .execute(
                        "INSERT OR REPLACE INTO relations (id, from_ref, to_ref, epistemic_origin, semantic_type, evidence_id, git_ref)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            ev.entity_id,
                            from_ref,
                            to_ref,
                            epistemic_origin,
                            semantic_type,
                            evidence_id,
                            ev.git_ref
                        ],
                    )
                    .map_err(|e| format!("Failed to apply relation event: {}", e))?;
            }
            "discrepancy" => {
                let status = ev.payload["status"]
                    .as_str()
                    .unwrap_or_else(|| match ev.action.as_str() {
                        "resolved" => "resolved",
                        "dismissed" => "dismissed",
                        _ => "open",
                    });
                let resolution_note = ev.payload["resolution_note"].as_str();
                let resolution_rationale = ev.payload["resolution_rationale"]
                    .as_str()
                    .or(resolution_note);
                let resolving_evidence_id = ev.payload["resolving_evidence_id"].as_str();
                let resolution_kind = ev.payload["resolution_kind"].as_str();
                let resolved_at = ev.payload["resolved_at"].as_str().or_else(|| {
                    if matches!(status, "resolved" | "dismissed") {
                        Some(ev.ts.as_str())
                    } else {
                        None
                    }
                });

                if matches!(ev.action.as_str(), "resolved" | "dismissed" | "status_changed")
                    || (ev.payload.get("claim_a_id").is_none()
                        && ev.payload.get("description").is_none())
                {
                    self.conn
                        .execute(
                            "UPDATE discrepancies
                             SET status = ?2,
                                 resolution_note = COALESCE(?3, resolution_note),
                                 resolution_rationale = COALESCE(?4, resolution_rationale),
                                 resolving_evidence_id = COALESCE(?5, resolving_evidence_id),
                                 resolved_at = COALESCE(?6, resolved_at),
                                 resolution_kind = COALESCE(?7, resolution_kind),
                                 updated_at = ?8
                             WHERE id = ?1",
                            params![
                                ev.entity_id,
                                status,
                                resolution_note,
                                resolution_rationale,
                                resolving_evidence_id,
                                resolved_at,
                                resolution_kind,
                                ev.ts
                            ],
                        )
                        .map_err(|e| format!("Failed to update discrepancy event: {}", e))?;
                } else {
                    let kind = ev.payload["kind"].as_str().unwrap_or("ambiguity");
                    let claim_a_id = ev.payload["claim_a_id"].as_str().unwrap_or("");
                    let claim_b_id = ev.payload["claim_b_id"].as_str();
                    let description = ev.payload["description"].as_str().unwrap_or("");
                    self.conn
                        .execute(
                            "INSERT INTO discrepancies (id, kind, claim_a_id, claim_b_id, description, status, resolution_note, resolution_rationale, resolving_evidence_id, resolved_at, resolution_kind, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                             ON CONFLICT(id) DO UPDATE SET
                               kind=excluded.kind,
                               claim_a_id=CASE WHEN excluded.claim_a_id = '' THEN discrepancies.claim_a_id ELSE excluded.claim_a_id END,
                               claim_b_id=COALESCE(excluded.claim_b_id, discrepancies.claim_b_id),
                               description=CASE WHEN excluded.description = '' THEN discrepancies.description ELSE excluded.description END,
                               status=excluded.status,
                               resolution_note=COALESCE(excluded.resolution_note, discrepancies.resolution_note),
                               resolution_rationale=COALESCE(excluded.resolution_rationale, discrepancies.resolution_rationale),
                               resolving_evidence_id=COALESCE(excluded.resolving_evidence_id, discrepancies.resolving_evidence_id),
                               resolved_at=COALESCE(excluded.resolved_at, discrepancies.resolved_at),
                               resolution_kind=COALESCE(excluded.resolution_kind, discrepancies.resolution_kind),
                               updated_at=excluded.updated_at",
                            params![
                                ev.entity_id,
                                kind,
                                claim_a_id,
                                claim_b_id,
                                description,
                                status,
                                resolution_note,
                                resolution_rationale,
                                resolving_evidence_id,
                                resolved_at,
                                resolution_kind,
                                ev.ts
                            ],
                        )
                        .map_err(|e| format!("Failed to apply discrepancy event: {}", e))?;
                }
            }
            "twin_projection" => {
                let twin_path = ev.payload["twin_path"].as_str().unwrap_or("");
                let file_sha256 = ev.payload["file_sha256"].as_str().unwrap_or("");
                let units_json = ev.payload["units"].to_string();
                let validity = ev.payload["validity"].as_str().unwrap_or("fresh");
                self.conn
                    .execute(
                        "INSERT OR REPLACE INTO twin_projections (source_path, twin_path, git_ref, file_sha256, units_json, validity, synced_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            ev.entity_id,
                            twin_path,
                            ev.git_ref,
                            file_sha256,
                            units_json,
                            validity,
                            ev.ts
                        ],
                    )
                    .map_err(|e| format!("Failed to apply twin_projection event: {}", e))?;
            }
            "state_machine" => {
                if matches!(ev.action.as_str(), "status_changed" | "invalidated")
                    && ev.payload.get("name").is_none()
                {
                    let status = ev.payload["status"].as_str().unwrap_or("stale");
                    let reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "UPDATE state_machines SET status = ?2, invalidation_reason = COALESCE(?3, invalidation_reason), updated_at = ?4 WHERE id = ?1",
                            params![ev.entity_id, status, reason, ev.ts],
                        )
                        .map_err(|e| format!("Failed to update state_machine status: {}", e))?;
                } else {
                    let name = ev.payload["name"].as_str().unwrap_or("");
                    let symbol_identity = ev.payload["symbol_identity"].as_str().unwrap_or("");
                    let related_json = ev.payload.get("related_identities").map(|v| v.to_string());
                    let states_json = ev.payload.get("states").map(|v| v.to_string()).unwrap_or_else(|| "[]".into());
                    let transitions_json = ev.payload.get("transitions").map(|v| v.to_string()).unwrap_or_else(|| "[]".into());
                    let invariants_json = ev.payload.get("invariants").map(|v| v.to_string()).unwrap_or_else(|| "[]".into());
                    let status = ev.payload["status"].as_str().unwrap_or("analyzed");
                    let verification_basis = ev.payload["verification_basis"].as_str();
                    let verification_scope = ev.payload["verification_scope"].as_str();
                    let verified_aspects_json = ev.payload.get("verified_aspects").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let verification_evidence_refs_json = ev.payload.get("verification_evidence_refs").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let invalidation_reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "INSERT INTO state_machines (id, name, symbol_identity, related_identities_json, states_json, transitions_json, invariants_json, status, verification_basis, verification_scope, verified_aspects_json, verification_evidence_refs_json, invalidation_reason, git_ref, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                             ON CONFLICT(id) DO UPDATE SET
                               name=excluded.name,
                               symbol_identity=excluded.symbol_identity,
                               related_identities_json=excluded.related_identities_json,
                               states_json=excluded.states_json,
                               transitions_json=excluded.transitions_json,
                               invariants_json=excluded.invariants_json,
                               status=excluded.status,
                               verification_basis=excluded.verification_basis,
                               verification_scope=excluded.verification_scope,
                               verified_aspects_json=excluded.verified_aspects_json,
                               verification_evidence_refs_json=excluded.verification_evidence_refs_json,
                               invalidation_reason=COALESCE(excluded.invalidation_reason, state_machines.invalidation_reason),
                               git_ref=excluded.git_ref,
                               updated_at=excluded.updated_at",
                            params![
                                ev.entity_id,
                                name,
                                symbol_identity,
                                related_json,
                                states_json,
                                transitions_json,
                                invariants_json,
                                status,
                                verification_basis,
                                verification_scope,
                                verified_aspects_json,
                                verification_evidence_refs_json,
                                invalidation_reason,
                                ev.git_ref,
                                ev.ts
                            ],
                        )
                        .map_err(|e| format!("Failed to apply state_machine event: {}", e))?;
                    self.sync_spec_evidence(&ev.entity_id, &ev.action, &ev.payload)?;
                }
            }
            "failure_mode" => {
                if matches!(ev.action.as_str(), "status_changed" | "invalidated")
                    && ev.payload.get("trigger").is_none()
                {
                    let status = ev.payload["status"].as_str().unwrap_or("stale");
                    let reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "UPDATE failure_modes SET status = ?2, invalidation_reason = COALESCE(?3, invalidation_reason), updated_at = ?4 WHERE id = ?1",
                            params![ev.entity_id, status, reason, ev.ts],
                        )
                        .map_err(|e| format!("Failed to update failure_mode status: {}", e))?;
                } else {
                    let symbol_identity = ev.payload["symbol_identity"].as_str().unwrap_or("");
                    let related_json = ev.payload.get("related_identities").map(|v| v.to_string());
                    let trigger = ev.payload["trigger"].as_str().unwrap_or("");
                    let failure_behavior = ev.payload["failure_behavior"].as_str().unwrap_or("");
                    let recovery_status = ev.payload["recovery_status"].as_str().unwrap_or("none_observed");
                    let recovery_strategy = ev.payload["recovery_strategy"].as_str();
                    let severity = ev.payload["severity"].as_str().unwrap_or("medium");
                    let status = ev.payload["status"].as_str().unwrap_or("analyzed");
                    let verification_basis = ev.payload["verification_basis"].as_str();
                    let verification_scope = ev.payload["verification_scope"].as_str();
                    let verified_aspects_json = ev.payload.get("verified_aspects").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let verification_evidence_refs_json = ev.payload.get("verification_evidence_refs").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let invalidation_reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "INSERT INTO failure_modes (id, symbol_identity, related_identities_json, trigger, failure_behavior, recovery_status, recovery_strategy, severity, status, verification_basis, verification_scope, verified_aspects_json, verification_evidence_refs_json, invalidation_reason, git_ref, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                             ON CONFLICT(id) DO UPDATE SET
                               symbol_identity=excluded.symbol_identity,
                               related_identities_json=excluded.related_identities_json,
                               trigger=excluded.trigger,
                               failure_behavior=excluded.failure_behavior,
                               recovery_status=excluded.recovery_status,
                               recovery_strategy=excluded.recovery_strategy,
                               severity=excluded.severity,
                               status=excluded.status,
                               verification_basis=excluded.verification_basis,
                               verification_scope=excluded.verification_scope,
                               verified_aspects_json=excluded.verified_aspects_json,
                               verification_evidence_refs_json=excluded.verification_evidence_refs_json,
                               invalidation_reason=COALESCE(excluded.invalidation_reason, failure_modes.invalidation_reason),
                               git_ref=excluded.git_ref,
                               updated_at=excluded.updated_at",
                            params![
                                ev.entity_id,
                                symbol_identity,
                                related_json,
                                trigger,
                                failure_behavior,
                                recovery_status,
                                recovery_strategy,
                                severity,
                                status,
                                verification_basis,
                                verification_scope,
                                verified_aspects_json,
                                verification_evidence_refs_json,
                                invalidation_reason,
                                ev.git_ref,
                                ev.ts
                            ],
                        )
                        .map_err(|e| format!("Failed to apply failure_mode event: {}", e))?;
                    self.sync_spec_evidence(&ev.entity_id, &ev.action, &ev.payload)?;
                }
            }
            "logic_spec" => {
                if matches!(ev.action.as_str(), "status_changed" | "invalidated")
                    && ev.payload.get("title").is_none()
                {
                    let status = ev.payload["status"].as_str().unwrap_or("stale");
                    let reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "UPDATE logic_specs SET status = ?2, invalidation_reason = COALESCE(?3, invalidation_reason), updated_at = ?4 WHERE id = ?1",
                            params![ev.entity_id, status, reason, ev.ts],
                        )
                        .map_err(|e| format!("Failed to update logic_spec status: {}", e))?;
                } else {
                    let symbol_identity = ev.payload["symbol_identity"].as_str().unwrap_or("");
                    let related_json = ev.payload.get("related_identities").map(|v| v.to_string());
                    let title = ev.payload["title"].as_str().unwrap_or("");
                    let given_clause = ev.payload["given_clause"].as_str().unwrap_or("");
                    let when_clause = ev.payload["when_clause"].as_str().unwrap_or("");
                    let then_clause = ev.payload["then_clause"].as_str().unwrap_or("");
                    let status = ev.payload["status"].as_str().unwrap_or("analyzed");
                    let verification_basis = ev.payload["verification_basis"].as_str();
                    let verification_scope = ev.payload["verification_scope"].as_str();
                    let verified_aspects_json = ev.payload.get("verified_aspects").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let verification_evidence_refs_json = ev.payload.get("verification_evidence_refs").filter(|v| !v.is_null()).map(|v| v.to_string());
                    let invalidation_reason = ev.payload["invalidation_reason"].as_str();
                    self.conn
                        .execute(
                            "INSERT INTO logic_specs (id, symbol_identity, related_identities_json, title, given_clause, when_clause, then_clause, status, verification_basis, verification_scope, verified_aspects_json, verification_evidence_refs_json, invalidation_reason, git_ref, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                             ON CONFLICT(id) DO UPDATE SET
                               symbol_identity=excluded.symbol_identity,
                               related_identities_json=excluded.related_identities_json,
                               title=excluded.title,
                               given_clause=excluded.given_clause,
                               when_clause=excluded.when_clause,
                               then_clause=excluded.then_clause,
                               status=excluded.status,
                               verification_basis=excluded.verification_basis,
                               verification_scope=excluded.verification_scope,
                               verified_aspects_json=excluded.verified_aspects_json,
                               verification_evidence_refs_json=excluded.verification_evidence_refs_json,
                               invalidation_reason=COALESCE(excluded.invalidation_reason, logic_specs.invalidation_reason),
                               git_ref=excluded.git_ref,
                               updated_at=excluded.updated_at",
                            params![
                                ev.entity_id,
                                symbol_identity,
                                related_json,
                                title,
                                given_clause,
                                when_clause,
                                then_clause,
                                status,
                                verification_basis,
                                verification_scope,
                                verified_aspects_json,
                                verification_evidence_refs_json,
                                invalidation_reason,
                                ev.git_ref,
                                ev.ts
                            ],
                        )
                        .map_err(|e| format!("Failed to apply logic_spec event: {}", e))?;
                    self.sync_spec_evidence(&ev.entity_id, &ev.action, &ev.payload)?;
                }
            }
            "system_surface" => {
                self.conn
                    .execute("DELETE FROM system_surface_artifacts", [])
                    .map_err(|e| format!("Failed to clear system_surface_artifacts: {}", e))?;
                self.conn
                    .execute("DELETE FROM system_surface_observations", [])
                    .map_err(|e| format!("Failed to clear system_surface_observations: {}", e))?;
                if let Some(arts) = ev.payload["artifacts"].as_array() {
                    for a in arts {
                        let path = a["path"].as_str().unwrap_or("");
                        let primary_role = a["primary_role"].as_str().unwrap_or("source");
                        let sha256 = a["sha256"].as_str().unwrap_or("");
                        let bytes = a["bytes"].as_i64().unwrap_or(0);
                        self.conn
                            .execute(
                                "INSERT OR REPLACE INTO system_surface_artifacts (path, primary_role, sha256, bytes, git_ref, scanned_at)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                                params![path, primary_role, sha256, bytes, ev.git_ref, ev.ts],
                            )
                            .map_err(|e| format!("Failed to apply system_surface artifact: {}", e))?;
                    }
                }
                if let Some(obs) = ev.payload["observations"].as_array() {
                    for (idx, o) in obs.iter().enumerate() {
                        let kind = o["kind"].as_str().unwrap_or("");
                        let file_path = o["file_path"].as_str().unwrap_or("");
                        let line = o["line"].as_i64().unwrap_or(0);
                        let sym_val = o["symbol_or_value"].as_str().unwrap_or("");
                        let detail = o["detail"].as_str().unwrap_or("");
                        let oid = format!("{}#{}#{}#{}#{}", file_path, line, kind, sym_val, idx);
                        self.conn
                            .execute(
                                "INSERT OR REPLACE INTO system_surface_observations (id, kind, file_path, line, symbol_or_value, detail, git_ref, scanned_at)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                                params![oid, kind, file_path, line, sym_val, detail, ev.git_ref, ev.ts],
                            )
                            .map_err(|e| format!("Failed to apply system_surface observation: {}", e))?;
                    }
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn sync_spec_evidence(&self, spec_id: &str, action: &str, payload: &Value) -> Result<(), String> {
        if let Some(links) = payload["evidence_links"].as_array() {
            if matches!(action, "upserted" | "invalidated") && !links.is_empty() {
                self.conn
                    .execute("DELETE FROM spec_evidence WHERE spec_id = ?1", params![spec_id])
                    .map_err(|e| format!("Failed to clear old spec_evidence: {}", e))?;
            }
            for link in links {
                if let Some(ev_id) = link["evidence_id"].as_str() {
                    let sym_id = link["symbol_identity"].as_str();
                    let aspect = link["covers_aspect"].as_str().unwrap_or("whole_entity");
                    self.conn
                        .execute(
                            "INSERT OR IGNORE INTO spec_evidence (spec_id, evidence_id, symbol_identity, covers_aspect) VALUES (?1, ?2, ?3, ?4)",
                            params![spec_id, ev_id, sym_id, aspect],
                        )
                        .map_err(|e| format!("Failed to link spec_evidence: {}", e))?;
                }
            }
        }
        Ok(())
    }

    pub fn detect_and_mark_stale(
        &mut self,
        profile: &ProjectProfile,
        git_ref: &str,
    ) -> Result<Vec<String>, String> {
        let repo_root = Path::new(&profile.repo_path);
        let mut newly_stale = Vec::new();
        let mut stale_batch: Vec<BatchEventSpec> = Vec::new();

        // 1. Check claims backed by evidence files/blocks
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT c.id, c.dimension, c.statement, c.epistemic_kind, c.status, c.confidence,
                                 e.file_path, e.file_sha256, e.block_sha256, e.symbol, e.line_start, e.line_end, e.raw_json
                 FROM claims c
                 JOIN claim_evidence ce ON ce.claim_id = c.id
                 JOIN evidence e ON e.id = ce.evidence_id
                 WHERE c.status NOT IN ('stale', 'invalidated')",
            )
            .map_err(|e| format!("Query error: {}", e))?;

        let rows: Vec<(
            String,
            String,
            String,
            String,
            String,
            f64,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<i64>,
            Option<String>,
        )> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                ))
            })
            .map_err(|e| format!("Query map error: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Row collect error: {}", e))?;
        drop(stmt);

        let mut marked_claims = HashMap::new();
        for (
            claim_id,
            dim,
            statement,
            ekind,
            _status,
            conf,
            file_path,
            recorded_file_sha,
            recorded_block_sha,
            symbol,
            line_start,
            line_end,
            payload_json,
        ) in rows
        {
            if marked_claims.contains_key(&claim_id) {
                continue;
            }
            let safe_opt = resolve_safe_read_path(repo_root, &file_path).ok();
            let current_file_sha = match &safe_opt {
                Some(safe_path) => sha256_file(safe_path).unwrap_or_else(|_| "MISSING".to_string()),
                None => "UNSAFE_OR_MISSING".to_string(),
            };
            if current_file_sha == recorded_file_sha {
                continue;
            }

            let recorded_symbol_identity = payload_json
                .as_deref()
                .and_then(|pj| serde_json::from_str::<Value>(pj).ok())
                .and_then(|v| v.get("symbol_identity").and_then(|s| s.as_str()).map(|s| s.to_string()));

            // File hash changed; if evidence has a block_sha256, check whether the specific block/identity actually changed
            let mut block_unchanged = false;
            if let (Some(safe_path), Some(bsha)) = (&safe_opt, &recorded_block_sha) {
                if let Some(sid) = &recorded_symbol_identity {
                    if let Ok(rep) = extract_file_blocks(repo_root, &file_path) {
                        if let Some(b) = rep.blocks.into_iter().find(|b| &b.symbol_identity == sid) {
                            if &b.block_sha256 == bsha {
                                block_unchanged = true;
                            } else if let Ok(cur_b_range) = sha256_line_range(
                                safe_path,
                                b.line_start as u64,
                                b.line_end as u64,
                            ) {
                                if &cur_b_range == bsha {
                                    block_unchanged = true;
                                }
                            }
                        }
                    }
                } else {
                    if let (Some(ls), Some(le)) = (line_start, line_end) {
                        if ls > 0 && le >= ls {
                            if let Ok(cur_range_sha) =
                                sha256_line_range(safe_path, ls as u64, le as u64)
                            {
                                if &cur_range_sha == bsha {
                                    block_unchanged = true;
                                }
                            }
                        }
                    }
                    if !block_unchanged {
                        if let Some(sym) = &symbol {
                            if let Ok(rep) = extract_file_blocks(repo_root, &file_path) {
                                let matching: Vec<_> = rep
                                    .blocks
                                    .into_iter()
                                    .filter(|b| {
                                        b.symbol == *sym || b.symbol.ends_with(&format!(".{}", sym))
                                    })
                                    .collect();
                                if matching.len() == 1 {
                                    let b = &matching[0];
                                    if &b.block_sha256 == bsha {
                                        block_unchanged = true;
                                    } else if let Ok(cur_b_range) = sha256_line_range(
                                        safe_path,
                                        b.line_start as u64,
                                        b.line_end as u64,
                                    ) {
                                        if &cur_b_range == bsha {
                                            block_unchanged = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if !block_unchanged {
                marked_claims.insert(claim_id.clone(), true);
                newly_stale.push(format!("claim:{} (file {} changed)", claim_id, file_path));
                stale_batch.push(BatchEventSpec {
                    session_id: "system-drift-check".into(),
                    entity_type: "claim".into(),
                    entity_id: claim_id.clone(),
                    action: "status_changed".into(),
                    payload: json!({
                        "dimension": dim,
                        "statement": statement,
                        "epistemic_kind": ekind,
                        "status": "stale",
                        "confidence": conf,
                        "reason": format!("Source block/file {} hash changed", file_path)
                    }),
                    git_ref: git_ref.to_string(),
                    explicit_ts: None,
                });
            }
        }

        // 2. Check twin_projections
        let mut tstmt = self
            .conn
            .prepare(
                "SELECT source_path, twin_path, file_sha256, units_json FROM twin_projections WHERE validity = 'fresh'",
            )
            .map_err(|e| format!("Twin query error: {}", e))?;
        let trows: Vec<(String, String, String, String)> = tstmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| format!("Twin map error: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Twin collect error: {}", e))?;
        drop(tstmt);

        for (src, twin_path, recorded_sha, units_json) in trows {
            let current_sha = match resolve_safe_read_path(repo_root, &src) {
                Ok(safe_path) => sha256_file(&safe_path).unwrap_or_else(|_| "MISSING".to_string()),
                Err(_) => "UNSAFE_OR_MISSING".to_string(),
            };
            if current_sha != recorded_sha {
                newly_stale.push(format!("twin:{} (source {} changed)", twin_path, src));
                let units: Value = serde_json::from_str(&units_json).unwrap_or(json!([]));
                stale_batch.push(BatchEventSpec {
                    session_id: "system-drift-check".into(),
                    entity_type: "twin_projection".into(),
                    entity_id: src.clone(),
                    action: "status_changed".into(),
                    payload: json!({
                        "twin_path": twin_path,
                        "file_sha256": recorded_sha,
                        "units": units,
                        "validity": "stale"
                    }),
                    git_ref: git_ref.to_string(),
                    explicit_ts: None,
                });
            }
        }

        // 3. Check Stage 2B specs (state_machines, failure_modes, logic_specs) via spec_evidence
        for (entity_type, table_name) in [
            ("state_machine", "state_machines"),
            ("failure_mode", "failure_modes"),
            ("logic_spec", "logic_specs"),
        ] {
            let mut sstmt = self
                .conn
                .prepare(&format!(
                    "SELECT id FROM {} WHERE status IN ('analyzed', 'verified')",
                    table_name
                ))
                .map_err(|e| format!("Spec query error ({}): {}", table_name, e))?;
            let spec_ids: Vec<String> = sstmt
                .query_map([], |r| r.get(0))
                .map_err(|e| format!("Spec map error ({}): {}", table_name, e))?
                .filter_map(|r| r.ok())
                .collect();
            drop(sstmt);

            for spec_id in spec_ids {
                let mut estmt = self
                    .conn
                    .prepare(
                        "SELECT se.symbol_identity, e.file_path, e.file_sha256, e.block_sha256, e.symbol, e.line_start, e.line_end, e.raw_json
                         FROM spec_evidence se
                         JOIN evidence e ON e.id = se.evidence_id
                         WHERE se.spec_id = ?1",
                    )
                    .map_err(|e| format!("spec_evidence query error: {}", e))?;
                let ev_rows: Vec<(
                    Option<String>,
                    String,
                    String,
                    Option<String>,
                    Option<String>,
                    Option<i64>,
                    Option<i64>,
                    String,
                )> = estmt
                    .query_map(params![spec_id], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    })
                    .map_err(|e| format!("spec_evidence map error: {}", e))?
                    .filter_map(|r| r.ok())
                    .collect();
                drop(estmt);

                let mut drift_reason: Option<String> = if ev_rows.is_empty() {
                    Some("no linked spec_evidence".to_string())
                } else {
                    None
                };

                for (se_sym_id, file_path, recorded_file_sha, recorded_block_sha, symbol, line_start, line_end, raw_json) in ev_rows {
                    let current_file_sha = match resolve_safe_read_path(repo_root, &file_path) {
                        Ok(safe_path) => sha256_file(&safe_path).unwrap_or_else(|_| "MISSING".to_string()),
                        Err(_) => "UNSAFE_OR_MISSING".to_string(),
                    };
                    if current_file_sha == recorded_file_sha {
                        continue;
                    }

                    let mut block_unchanged = false;
                    if let Ok(safe_path) = resolve_safe_read_path(repo_root, &file_path) {
                        let parsed_raw = serde_json::from_str::<Value>(&raw_json).ok();
                        let range_sha = parsed_raw
                            .as_ref()
                            .and_then(|v| v["range_sha256"].as_str())
                            .map(|s| s.to_string());

                        if let Some(rec_bsha) = recorded_block_sha.as_ref() {
                            let ev_sym_id = se_sym_id.or_else(|| {
                                parsed_raw
                                    .as_ref()
                                    .and_then(|v| v["symbol_identity"].as_str().map(|s| s.to_string()))
                            });
                            if let Some(sym_id) = ev_sym_id {
                                if let Ok(rep) = extract_file_blocks(repo_root, &file_path) {
                                    if let Some(found) = rep.blocks.iter().find(|b| b.symbol_identity == sym_id) {
                                        if found.block_sha256 == *rec_bsha {
                                            block_unchanged = true;
                                        }
                                    }
                                }
                            } else if let Some(sym) = symbol.as_ref() {
                                if let Ok(rep) = extract_file_blocks(repo_root, &file_path) {
                                    let matching: Vec<_> = rep
                                        .blocks
                                        .iter()
                                        .filter(|b| b.symbol == *sym || b.symbol.ends_with(&format!(".{}", sym)))
                                        .collect();
                                    if matching.len() == 1 && matching[0].block_sha256 == *rec_bsha {
                                        block_unchanged = true;
                                    }
                                }
                            } else if let (Some(ls), Some(le)) = (line_start, line_end) {
                                if ls > 0 && le >= ls {
                                    if let Ok(curr_bsha) = sha256_line_range(&safe_path, ls as u64, le as u64) {
                                        if curr_bsha == *rec_bsha {
                                            block_unchanged = true;
                                        }
                                    }
                                }
                            }
                        } else if let (Some(rec_rsha), Some(ls), Some(le)) = (range_sha.as_ref(), line_start, line_end) {
                            if ls > 0 && le >= ls {
                                if let Ok(curr_rsha) = sha256_line_range(&safe_path, ls as u64, le as u64) {
                                    if curr_rsha == *rec_rsha {
                                        block_unchanged = true;
                                    }
                                }
                            }
                        }
                    }

                    if !block_unchanged {
                        drift_reason = Some(format!("anchored block/file {} changed or disappeared", file_path));
                        break;
                    }
                }

                if let Some(reason) = drift_reason {
                    newly_stale.push(format!("{}:{} ({})", entity_type, spec_id, reason));
                    stale_batch.push(BatchEventSpec {
                        session_id: "system-drift-check".into(),
                        entity_type: entity_type.to_string(),
                        entity_id: spec_id.clone(),
                        action: "status_changed".into(),
                        payload: json!({
                            "status": "stale",
                            "reason": reason
                        }),
                        git_ref: git_ref.to_string(),
                        explicit_ts: None,
                    });
                }
            }
        }

        if !stale_batch.is_empty() {
            self.record_events_batch(stale_batch)?;
        }

        Ok(newly_stale)
    }

    pub fn resume_summary(&self) -> Result<Value, String> {
        let mut status_counts: HashMap<String, i64> = HashMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT status, COUNT(*) FROM claims GROUP BY status")
            .map_err(|e| format!("Count claims error: {}", e))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| format!("Map claims error: {}", e))?;
        for row in rows {
            let (st, cnt) = row.map_err(|e| format!("Row error: {}", e))?;
            status_counts.insert(st, cnt);
        }

        let evidence_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM evidence", [], |r| r.get(0))
            .unwrap_or(0);
        let relations_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM relations", [], |r| r.get(0))
            .unwrap_or(0);
        let open_discrepancies: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM discrepancies WHERE status = 'open'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let total_events: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM history_events", [], |r| r.get(0))
            .unwrap_or(0);

        let mut cstmt = self
            .conn
            .prepare(
                "SELECT id, dimension, statement, epistemic_kind, status, git_ref FROM claims ORDER BY updated_at DESC LIMIT 25",
            )
            .map_err(|e| format!("Claims list error: {}", e))?;
        let active_claims: Vec<Value> = cstmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "dimension": r.get::<_, String>(1)?,
                    "statement": r.get::<_, String>(2)?,
                    "epistemic_kind": r.get::<_, String>(3)?,
                    "status": r.get::<_, String>(4)?,
                    "git_ref": r.get::<_, String>(5)?,
                }))
            })
            .map_err(|e| format!("Map active claims error: {}", e))?
            .filter_map(|r| r.ok())
            .collect();

        let mut tstmt = self
            .conn
            .prepare("SELECT source_path, twin_path, validity, git_ref FROM twin_projections")
            .map_err(|e| format!("Twins list error: {}", e))?;
        let twins: Vec<Value> = tstmt
            .query_map([], |r| {
                Ok(json!({
                    "source_path": r.get::<_, String>(0)?,
                    "twin_path": r.get::<_, String>(1)?,
                    "validity": r.get::<_, String>(2)?,
                    "git_ref": r.get::<_, String>(3)?,
                }))
            })
            .map_err(|e| format!("Map twins error: {}", e))?
            .filter_map(|r| r.ok())
            .collect();

        Ok(json!({
            "total_events": total_events,
            "evidence_count": evidence_count,
            "relations_count": relations_count,
            "open_discrepancies": open_discrepancies,
            "claims_by_status": status_counts,
            "recent_claims": active_claims,
            "twin_projections": twins,
        }))
    }

    pub fn claims_for_file(&self, file_path: &str) -> Result<Vec<Value>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT c.id, c.dimension, c.statement, c.epistemic_kind, c.status, c.confidence, e.id, e.line_start, e.line_end, e.symbol, e.block_sha256, e.summary, c.block_spec_json, e.raw_json
                 FROM claims c
                 JOIN claim_evidence ce ON ce.claim_id = c.id
                 JOIN evidence e ON e.id = ce.evidence_id
                 WHERE e.file_path = ?1
                 ORDER BY COALESCE(e.line_start, 0) ASC, c.id ASC",
            )
            .map_err(|e| format!("claims_for_file query error: {}", e))?;

        let raw_rows: Vec<(String, String, String, String, String, f64, String, Option<i64>, Option<i64>, Option<String>, Option<String>, String, Option<String>, String)> = stmt
            .query_map(params![file_path], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                ))
            })
            .map_err(|e| format!("claims_for_file map error: {}", e))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let mut out = Vec::new();
        for (cid, dim, statement, ekind, status, conf, ev_id, ls, le, sym, bsha, ev_sum, spec_str, raw_json_str) in raw_rows {
            let block_spec: Value = spec_str
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null);
            let ev_raw: Value = serde_json::from_str(&raw_json_str).unwrap_or(Value::Null);
            let sym_id = ev_raw["symbol_identity"].as_str().map(|s| s.to_string());

            let mut rstmt = self
                .conn
                .prepare("SELECT from_ref, to_ref, epistemic_origin, semantic_type FROM relations WHERE evidence_id = ?1 ORDER BY from_ref ASC, to_ref ASC")
                .map_err(|e| format!("relations query error: {}", e))?;
            let rels: Vec<Value> = rstmt
                .query_map(params![ev_id], |r| {
                    Ok(json!({
                        "from_ref": r.get::<_, String>(0)?,
                        "to_ref": r.get::<_, String>(1)?,
                        "epistemic_origin": r.get::<_, String>(2)?,
                        "semantic_type": r.get::<_, String>(3)?,
                    }))
                })
                .map_err(|e| format!("relations map error: {}", e))?
                .filter_map(|r| r.ok())
                .collect();

            out.push(json!({
                "claim_id": cid,
                "dimension": dim,
                "statement": statement,
                "epistemic_kind": ekind,
                "status": status,
                "confidence": conf,
                "line_start": ls,
                "line_end": le,
                "symbol": sym,
                "symbol_identity": sym_id,
                "block_sha256": bsha,
                "evidence_summary": ev_sum,
                "block_spec": block_spec,
                "relations": rels,
            }));
        }

        Ok(out)
    }

    fn load_spec_evidences_for_twin(&self, spec_id: &str) -> Result<Vec<Value>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT se.evidence_id, se.symbol_identity, se.covers_aspect, e.file_path, e.line_start, e.line_end, e.block_sha256, e.summary, e.raw_json
                 FROM spec_evidence se
                 JOIN evidence e ON e.id = se.evidence_id
                 WHERE se.spec_id = ?1
                 ORDER BY e.file_path ASC, COALESCE(e.line_start, 0) ASC, se.evidence_id ASC",
            )
            .map_err(|e| format!("spec_evidence twin query error: {}", e))?;
        let rows = stmt
            .query_map(params![spec_id], |r| {
                let raw_str: String = r.get(8)?;
                let raw_val: Value = serde_json::from_str(&raw_str).unwrap_or(Value::Null);
                Ok(json!({
                    "evidence_id": r.get::<_, String>(0)?,
                    "symbol_identity": r.get::<_, Option<String>>(1)?,
                    "covers_aspect": r.get::<_, String>(2)?,
                    "file_path": r.get::<_, String>(3)?,
                    "line_start": r.get::<_, Option<i64>>(4)?,
                    "line_end": r.get::<_, Option<i64>>(5)?,
                    "block_sha256": r.get::<_, Option<String>>(6)?,
                    "range_sha256": raw_val["range_sha256"],
                    "summary": r.get::<_, String>(7)?,
                }))
            })
            .map_err(|e| format!("spec_evidence twin map error: {}", e))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    fn spec_matches_file(
        primary_sym: &str,
        evidences: &[Value],
        file_path: &str,
    ) -> bool {
        let prefix = format!("{}::", file_path);
        if primary_sym.starts_with(&prefix) {
            return true;
        }
        evidences
            .iter()
            .any(|ev| ev["file_path"].as_str() == Some(file_path))
    }

    pub fn stage2b_for_file(&self, file_path: &str) -> Result<Value, String> {
        // 1. logic_specs
        let mut logic_specs = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, symbol_identity, related_identities_json, title, given_clause, when_clause, then_clause, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref
                     FROM logic_specs ORDER BY id ASC",
                )
                .map_err(|e| format!("logic_specs twin query error: {}", e))?;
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
                    ))
                })
                .map_err(|e| format!("logic_specs twin map error: {}", e))?;
            for row in rows.flatten() {
                let evs = self.load_spec_evidences_for_twin(&row.0)?;
                if !Self::spec_matches_file(&row.1, &evs, file_path) {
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
                    "invalidation_reason": row.11,
                    "git_ref": row.12,
                    "evidence_links": evs
                }));
            }
        }

        // 2. failure_modes
        let mut failure_modes = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, symbol_identity, related_identities_json, trigger, failure_behavior, recovery_status, recovery_strategy, severity, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref
                     FROM failure_modes ORDER BY id ASC",
                )
                .map_err(|e| format!("failure_modes twin query error: {}", e))?;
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
                    ))
                })
                .map_err(|e| format!("failure_modes twin map error: {}", e))?;
            for row in rows.flatten() {
                let evs = self.load_spec_evidences_for_twin(&row.0)?;
                if !Self::spec_matches_file(&row.1, &evs, file_path) {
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
                    "invalidation_reason": row.12,
                    "git_ref": row.13,
                    "evidence_links": evs
                }));
            }
        }

        // 3. state_machines
        let mut state_machines = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, name, symbol_identity, related_identities_json, states_json, transitions_json, invariants_json, status, verification_basis, verification_scope, verified_aspects_json, invalidation_reason, git_ref
                     FROM state_machines ORDER BY id ASC",
                )
                .map_err(|e| format!("state_machines twin query error: {}", e))?;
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
                    ))
                })
                .map_err(|e| format!("state_machines twin map error: {}", e))?;
            for row in rows.flatten() {
                let evs = self.load_spec_evidences_for_twin(&row.0)?;
                if !Self::spec_matches_file(&row.2, &evs, file_path) {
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
                    "invalidation_reason": row.11,
                    "git_ref": row.12,
                    "evidence_links": evs
                }));
            }
        }

        // 4. discrepancies (linked via claim_a_id/claim_b_id evidence or resolving_evidence_id)
        let mut discrepancies = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, kind, claim_a_id, claim_b_id, description, status, resolution_note, resolution_rationale, resolving_evidence_id, resolved_at, resolution_kind
                     FROM discrepancies ORDER BY id ASC",
                )
                .map_err(|e| format!("discrepancies twin query error: {}", e))?;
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
                        r.get::<_, Option<String>>(10)?,
                    ))
                })
                .map_err(|e| format!("discrepancies twin map error: {}", e))?;
            for row in rows.flatten() {
                let mut matched = false;
                let mut resolving_ev: Option<Value> = None;

                if let Some(ref res_ev_id) = row.8 {
                    if let Ok(ev_row) = self.conn.query_row(
                        "SELECT file_path, line_start, line_end, symbol, summary FROM evidence WHERE id = ?1",
                        params![res_ev_id],
                        |r| {
                            Ok(json!({
                                "evidence_id": res_ev_id,
                                "file_path": r.get::<_, String>(0)?,
                                "line_start": r.get::<_, Option<i64>>(1)?,
                                "line_end": r.get::<_, Option<i64>>(2)?,
                                "symbol": r.get::<_, Option<String>>(3)?,
                                "summary": r.get::<_, String>(4)?,
                            }))
                        },
                    ) {
                        if ev_row["file_path"].as_str() == Some(file_path) {
                            matched = true;
                        }
                        resolving_ev = Some(ev_row);
                    }
                }

                if !matched {
                    let mut cids = vec![row.2.clone()];
                    if let Some(ref cb) = row.3 {
                        cids.push(cb.clone());
                    }
                    for cid in cids {
                        let count: i64 = self
                            .conn
                            .query_row(
                                "SELECT COUNT(*) FROM claim_evidence ce JOIN evidence e ON e.id = ce.evidence_id WHERE ce.claim_id = ?1 AND e.file_path = ?2",
                                params![cid, file_path],
                                |r| r.get(0),
                            )
                            .unwrap_or(0);
                        if count > 0 {
                            matched = true;
                            break;
                        }
                    }
                }

                if matched {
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
                        "resolving_evidence": resolving_ev,
                        "resolved_at": row.9,
                        "resolution_kind": row.10,
                    }));
                }
            }
        }

        Ok(json!({
            "logic_specs": logic_specs,
            "failure_modes": failure_modes,
            "state_machines": state_machines,
            "discrepancies": discrepancies,
        }))
    }
}
