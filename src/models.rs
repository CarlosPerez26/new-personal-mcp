use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    InRepo,
    External,
}

impl Default for StorageMode {
    fn default() -> Self {
        Self::InRepo
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectProfile {
    pub project_id: String,
    pub repo_path: String,
    pub storage_mode: StorageMode,
    pub storage_dir: String,
    pub db_path: String,
    pub events_path: String,
    pub detected_manifests: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NextStep {
    pub tool: String,
    pub reason: String,
    pub suggested_args: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolEnvelope {
    pub ok: bool,
    pub tool: String,
    pub project_id: String,
    pub git_ref: String,
    pub data: Value,
    pub next_steps: Vec<NextStep>,
    pub warnings: Vec<String>,
}

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEvent {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub event_id: String,
    pub session_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub action: String,
    pub payload: Value,
    pub git_ref: String,
    pub ts: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceInput {
    pub file_path: String,
    pub line_start: Option<u64>,
    pub line_end: Option<u64>,
    pub symbol: Option<String>,
    #[serde(default)]
    pub symbol_identity: Option<String>,
    pub summary: String,
    pub analyzer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BlockSpec {
    pub responsibility: String,
    pub inputs: String,
    pub outputs: String,
    pub logic_and_invariants: String,
    pub execution_model: String,
    pub side_effects: String,
    pub failure_recovery: String,
    pub audit_notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelationInput {
    pub from_ref: String,
    pub to_ref: String,
    pub epistemic_origin: String,
    pub semantic_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscrepancyInput {
    pub kind: String,
    pub claim_b_id: Option<String>,
    pub description: String,
}
