use new_personal_mcp::engine::dispatch_tool;
use new_personal_mcp::mcp::handle_jsonrpc_message;
use serde_json::json;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[test]
fn end_to_end_mvp_flow_drift_and_rebuild() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();

    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();

    // 1. profile_init
    let init_res = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "in_repo"
        }),
    )
    .expect("profile_init failed");
    assert!(init_res.ok);
    assert_eq!(init_res.next_steps[0].tool, "panoramic_scan");
    assert!(repo.join(".personal-mcp/profile.json").exists());
    assert!(repo.join(".gitignore").exists());

    // 2. panoramic_scan
    let scan_res = dispatch_tool(
        "panoramic_scan",
        &json!({
            "repo_path": repo_str
        }),
    )
    .expect("panoramic_scan failed");
    assert!(scan_res.ok);
    assert_eq!(scan_res.next_steps[0].tool, "record_claim");
    let total_files = scan_res.data["total_scanned_files"].as_u64().unwrap();
    assert!(total_files >= 2);

    // 3. record_claim
    let claim_res = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "El punto de entrada imprime un saludo por consola.",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{
                "file_path": "src/main.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "main",
                "summary": "Invoca println!(\"hello\")"
            }],
            "relations": [{
                "from_ref": "src/main.rs::main",
                "to_ref": "std::io::stdout",
                "epistemic_origin": "static_reference",
                "semantic_type": "writes"
            }]
        }),
    )
    .expect("record_claim failed");
    assert!(claim_res.ok);
    assert_eq!(claim_res.next_steps[0].tool, "twin_sync");

    // 4. twin_sync
    let twin_res = dispatch_tool(
        "twin_sync",
        &json!({
            "repo_path": repo_str,
            "target_file": "src/main.rs"
        }),
    )
    .expect("twin_sync failed");
    assert!(twin_res.ok);
    assert_eq!(twin_res.data["validity"], "fresh");
    assert!(repo.join("src/main.rs.md").exists());

    // 5. Modify source file -> expect stale detection on context_resume & twin_sync check_only
    fs::write(
        repo.join("src/main.rs"),
        "fn main() {\n    println!(\"hello v2\");\n}\n",
    )
    .unwrap();

    let check_res = dispatch_tool(
        "twin_sync",
        &json!({
            "repo_path": repo_str,
            "target_file": "src/main.rs",
            "check_only": true
        }),
    )
    .expect("twin_sync check_only failed");
    assert_eq!(check_res.data["drift_detected"], true);
    assert_eq!(check_res.data["validity"], "stale");

    // 6. Delete knowledge.db and verify auto-rebuild from events.jsonl
    let db_path = repo.join(".personal-mcp/knowledge.db");
    assert!(Path::new(&db_path).exists());
    fs::remove_file(&db_path).unwrap();
    assert!(!Path::new(&db_path).exists());

    let resume_res = dispatch_tool(
        "context_resume",
        &json!({
            "repo_path": repo_str
        }),
    )
    .expect("context_resume failed");
    assert!(resume_res.ok);
    assert_eq!(resume_res.data["db_rebuilt_from_events"], true);
    assert!(Path::new(&db_path).exists());
    let stale_list = resume_res.data["newly_marked_stale"].as_array().unwrap();
    assert!(!stale_list.is_empty());
}

#[test]
fn mcp_jsonrpc_initialize_and_tools_list() {
    let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let init_resp = handle_jsonrpc_message(init_req).expect("should return response");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "new-personal-mcp");

    let list_req = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
    let list_resp = handle_jsonrpc_message(list_req).expect("should return tools list");
    let tools = list_resp["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
}
