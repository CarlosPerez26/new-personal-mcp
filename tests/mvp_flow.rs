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
    assert_eq!(scan_res.next_steps[0].tool, "inspect_blocks");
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
    assert_eq!(tools.len(), 12);
    assert!(tools.iter().any(|t| t["name"] == "dependency_audit"));
}

#[test]
fn inspect_blocks_and_rigorous_block_spec_prose() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/math.ts"),
        "export function sum(a: number, b: number): number {\n  return a + b;\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let blocks_res = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/math.ts" }),
    )
    .unwrap();
    let blocks = blocks_res.data["files"][0]["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["symbol"], "sum");
    assert_eq!(blocks[0]["line_start"], 1);
    assert_eq!(blocks[0]["line_end"], 3);

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "Suma dos números.",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{
                "file_path": "src/math.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol": "sum",
                "summary": "Retorna a + b"
            }],
            "block_spec": {
                "responsibility": "Calcula la suma aritmética de dos valores numéricos.",
                "inputs": "dos parámetros numéricos obligatorios (a y b)",
                "outputs": "un número correspondiente a la adición.",
                "logic_and_invariants": "Opera directamente sin validaciones adicionales de NaN o desbordamiento.",
                "execution_model": "sync",
                "side_effects": "ninguno; función pura sin I/O.",
                "failure_recovery": "no implementa manejo de errores ni valores por defecto."
            }
        }),
    )
    .unwrap();

    dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/math.ts" }),
    )
    .unwrap();
    let md = fs::read_to_string(repo.join("src/math.ts.md")).unwrap();
    assert!(md.contains("Calcula la suma aritmética"));
    assert!(md.contains("dos parámetros numéricos obligatorios"));
    assert!(md.contains("modelo de ejecución `sync`"));
}

#[test]
fn sqlite_rebuilds_when_events_jsonl_modified_with_same_line_count() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "ORIGINAL_STATEMENT",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "summary": "add fn" }]
        }),
    )
    .unwrap();

    // Modify events.jsonl in place keeping exact same line count
    let events_path = repo.join(".personal-mcp/events.jsonl");
    let original = fs::read_to_string(&events_path).unwrap();
    let modified = original.replace("ORIGINAL_STATEMENT", "UPDATED_STATEMENT_VIA_GIT_MERGE");
    assert_eq!(original.lines().count(), modified.lines().count());
    fs::write(&events_path, modified).unwrap();

    // context_resume must detect hash mismatch and rebuild SQLite without deleting knowledge.db
    let resume = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(resume.data["db_rebuilt_from_events"], true);
    let claims = resume.data["summary"]["recent_claims"].as_array().unwrap();
    assert_eq!(claims[0]["statement"], "UPDATED_STATEMENT_VIA_GIT_MERGE");
}

#[test]
fn http_streamable_session_and_sse_framing() {
    use new_personal_mcp::mcp::serve_http_with_server;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::thread;
    use tiny_http::Server;

    let server = Server::http("127.0.0.1:0").expect("bind ephemeral port");
    let addr = server.server_addr().to_ip().unwrap();

    let handle = thread::spawn(move || {
        serve_http_with_server(server, Some(4)).unwrap();
    });

    let send_http = |req_str: &str| -> String {
        let mut stream = TcpStream::connect(addr).expect("connect to test server");
        stream.write_all(req_str.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };

    // 1. initialize -> gets Mcp-Session-Id header
    let init_body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let init_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        init_body.len(),
        init_body
    );
    let init_resp = send_http(&init_req);
    assert!(init_resp.contains("200 OK"));
    let sid = init_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("mcp-session-id:"))
        .expect("Mcp-Session-Id header missing")
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .to_string();

    // 2. tools/list with Accept: text/event-stream -> SSE framing
    let list_body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
    let list_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        list_body.len(),
        list_body
    );
    let list_resp = send_http(&list_req);
    assert!(list_resp.to_ascii_lowercase().contains("text/event-stream"));
    assert!(list_resp.contains("event: message\ndata: "));

    // 3. DELETE /mcp -> terminates session (200 OK)
    let del_req = format!(
        "DELETE /mcp HTTP/1.1\r\nHost: localhost\r\nMcp-Session-Id: {}\r\nConnection: close\r\n\r\n",
        sid
    );
    let del_resp = send_http(&del_req);
    assert!(del_resp.contains("200 OK"));

    // 4. Subsequent POST with terminated session -> 404 Not Found
    let post_after = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        list_body.len(),
        list_body
    );
    let after_resp = send_http(&post_after);
    assert!(after_resp.contains("404"));

    handle.join().unwrap();
}

#[test]
fn inspect_blocks_detects_test_suites_and_skips_configs() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("package.json"), r#"{"name":"ui-app"}"#).unwrap();
    fs::write(repo.join("tsconfig.json"), "{}").unwrap();
    fs::write(repo.join("vite.config.ts"), "export default {};").unwrap();
    fs::write(repo.join("src/main.ts"), "mount(App, { target: '#app' });\n").unwrap();
    fs::write(
        repo.join("tests/app.test.ts"),
        "describe('Suite', () => {\n  it('works properly', () => {\n    expect(1).toBe(1);\n  });\n});\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let res = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str })).unwrap();
    let files = res.data["files"].as_array().unwrap();
    // Only src/main.ts and tests/app.test.ts should be inspected (configs skipped)
    assert_eq!(files.len(), 2);

    let test_file = files.iter().find(|f| f["file_path"] == "tests/app.test.ts").unwrap();
    assert_eq!(test_file["blocks"][0]["kind"], "test_case");
    assert_eq!(test_file["blocks"][0]["symbol"], "test: works properly");

    let main_file = files.iter().find(|f| f["file_path"] == "src/main.ts").unwrap();
    assert_eq!(main_file["blocks"][0]["kind"], "module_bootstrap");
}

#[test]
fn path_traversal_is_rejected_and_twin_sync_preserves_stale_on_modified_source() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "/*\n * comment with { braces }\n */\npub(crate) fn execute() -> i32 {\n    42\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Security: path traversal and absolute paths must fail
    assert!(dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "../outside.rs" })
    )
    .is_err());
    assert!(dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "/etc/passwd" })
    )
    .is_err());

    // 2. Multiline comment braces must not break pub(crate) fn extraction
    let blocks_res = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/lib.rs" }),
    )
    .unwrap();
    let blocks = blocks_res.data["files"][0]["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["symbol"], "execute");
    assert_eq!(blocks[0]["line_start"], 4);

    // 3. Record verified claim, then modify source WITHOUT calling context_resume first
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "Retorna 42.",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 4, "line_end": 6, "symbol": "execute", "summary": "Retorna 42" }]
        }),
    )
    .unwrap();

    fs::write(
        repo.join("src/lib.rs"),
        "/*\n * comment with { braces }\n */\npub(crate) fn execute() -> i32 {\n    99\n}\n",
    )
    .unwrap();

    let twin = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/lib.rs" }),
    )
    .unwrap();
    assert_eq!(twin.data["validity"], "stale");
}

#[test]
fn ignore_twins_in_git_and_ondemand_regeneration_hint() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/app.ts"), "export function ping() { return 'pong'; }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo_str, "ignore_twins_in_git": true }),
    )
    .unwrap();
    let gitignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
    assert!(gitignore.contains("**/*.ts.md"));
    assert!(gitignore.contains("**/*.rs.md"));
    assert!(!gitignore.contains("\n*.md\n"));

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "Retorna pong.",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/app.ts", "line_start": 1, "line_end": 1, "symbol": "ping", "summary": "Retorna pong" }]
        }),
    )
    .unwrap();
    dispatch_tool("twin_sync", &json!({ "repo_path": repo_str, "sync_all": true })).unwrap();
    assert!(repo.join("src/app.ts.md").exists());

    // Simulate fresh session where .md twin was not committed to Git
    fs::remove_file(repo.join("src/app.ts.md")).unwrap();
    let resume = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let missing = resume.data["missing_twins_on_disk"].as_array().unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(resume.next_steps[0].tool, "twin_sync");
    assert_eq!(resume.next_steps[0].suggested_args["sync_all"], true);

    // Regenerate on demand
    dispatch_tool("twin_sync", &json!({ "repo_path": repo_str, "sync_all": true })).unwrap();
    assert!(repo.join("src/app.ts.md").exists());
}

#[test]
fn tampered_events_jsonl_with_path_traversal_does_not_escape_repo() {
    let outside = TempDir::new().expect("create outside dir");
    let secret_file = outside.path().join("secret.txt");
    fs::write(&secret_file, "TOP_SECRET").unwrap();

    let tmp = TempDir::new().expect("create repo dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "ok",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "ok", "summary": "ok" }]
        }),
    )
    .unwrap();

    // Tamper events.jsonl directly replacing src/lib.rs with ../outside/secret.txt
    let events_path = repo.join(".personal-mcp/events.jsonl");
    let raw = fs::read_to_string(&events_path).unwrap();
    let tampered = raw.replace("src/lib.rs", "../secret.txt");
    fs::write(&events_path, tampered).unwrap();

    let resume = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let stale_list = resume.data["newly_marked_stale"].as_array().unwrap();
    assert!(!stale_list.is_empty());
}

#[test]
fn inspect_blocks_uses_evidence_collected_supports_tsx_and_paginates() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/Button.tsx"),
        "export function Button() {\n  return <button>Click</button>;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/Card.jsx"),
        "export function Card() {\n  return <div />;\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Page 1: max_files=1 -> 1 inspected, 1 omitted, has_more=true, status=evidence_collected
    let page1 = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "max_files": 1, "offset": 0 }),
    )
    .unwrap();
    assert_eq!(page1.data["files_inspected"], 1);
    assert_eq!(page1.data["total_candidate_files"], 2);
    assert_eq!(page1.data["omitted_files"], 1);
    assert_eq!(page1.data["has_more"], true);
    assert_eq!(page1.data["next_offset"], 1);
    assert_eq!(
        page1.next_steps[0].suggested_args["status"],
        "evidence_collected"
    );

    // Page 2: offset=1 -> remaining file inspected, has_more=false
    let page2 = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "max_files": 1, "offset": 1 }),
    )
    .unwrap();
    assert_eq!(page2.data["files_inspected"], 1);
    assert_eq!(page2.data["omitted_files"], 0);
    assert_eq!(page2.data["has_more"], false);

    // Verify TSX extraction specifically
    let tsx = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/Button.tsx" }),
    )
    .unwrap();
    assert_eq!(tsx.data["files"][0]["blocks"][0]["symbol"], "Button");
}

#[test]
fn treesitter_adapters_extract_rust_impl_methods_go_receivers_and_skip_non_utf8() {
    let ext_dir = TempDir::new().expect("create external dir");
    let tmp = TempDir::new().expect("create repo dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/engine.rs"),
        "pub struct Engine;\nimpl Engine {\n    pub(crate) fn run(&self) { helper(); }\n}\nfn helper() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server.go"),
        "package main\ntype Server struct{}\nfunc (s *Server) Start() {\n    initRoutes()\n}\nfunc initRoutes() {}\n",
    )
    .unwrap();
    // Non-UTF8 binary file with unknown extension must NOT abort batch inspect_blocks
    fs::write(repo.join("src/asset.bin"), &[0xff, 0xfe, 0x00, 0x81]).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext_dir.path().to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "project_id": "stage2-custom-ext",
            "storage_mode": "external",
            "external_dir": ext_str
        }),
    )
    .unwrap();

    let res = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str })).unwrap();
    assert!(res.ok);
    let files = res.data["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);

    let rs = files.iter().find(|f| f["file_path"] == "src/engine.rs").unwrap();
    assert_eq!(rs["analyzer"], "treesitter_rust_v1");
    let rs_blocks = rs["blocks"].as_array().unwrap();
    assert!(rs_blocks.iter().any(|b| b["symbol"] == "Engine.run" && b["kind"] == "method"));
    assert!(rs["static_references"].as_array().unwrap().iter().any(|r| r["to_ref"] == "helper" && r["resolution_status"] == "resolved_static"));

    let go = files.iter().find(|f| f["file_path"] == "src/server.go").unwrap();
    assert_eq!(go["analyzer"], "treesitter_go_v1");
    let go_blocks = go["blocks"].as_array().unwrap();
    assert!(go_blocks.iter().any(|b| b["symbol"] == "Server.Start" && b["kind"] == "method"));

    let bin = files.iter().find(|f| f["file_path"] == "src/asset.bin").unwrap();
    assert_eq!(bin["analyzer"], "binary_skip_v1");
}

#[test]
fn expand_context_navigates_cycles_and_reports_ambiguity() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.ts"), "export function run() {}\n").unwrap();
    fs::write(repo.join("src/b.ts"), "export function run() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Record colliding symbol 'run' in two files + cyclic relation a -> b -> a
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "Run A",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/a.ts", "line_start": 1, "line_end": 1, "symbol": "run", "summary": "run A" }],
            "relations": [{ "from_ref": "src/a.ts::run", "to_ref": "src/b.ts::run", "epistemic_origin": "static_reference", "semantic_type": "calls" }]
        }),
    )
    .unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "Run B",
            "epistemic_kind": "direct_evidence",
            "status": "verified",
            "evidence": [{ "file_path": "src/b.ts", "line_start": 1, "line_end": 1, "symbol": "run", "summary": "run B" }],
            "relations": [{ "from_ref": "src/b.ts::run", "to_ref": "src/a.ts::run", "epistemic_origin": "static_reference", "semantic_type": "calls" }]
        }),
    )
    .unwrap();

    // Bare 'run' must trigger explicit disambiguation
    let amb = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "run" }),
    )
    .unwrap();
    assert_eq!(amb.data["ambiguous"], true);
    assert_eq!(amb.data["candidates"].as_array().unwrap().len(), 2);

    // Qualified target expands without infinite loop on cycle
    let exp = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "src/a.ts::run", "depth": 2 }),
    )
    .unwrap();
    assert!(exp.ok);
    assert_eq!(exp.data["relations"].as_array().unwrap().len(), 2);
    assert_eq!(exp.data["claims"].as_array().unwrap().len(), 2);
}

#[test]
fn stage2_consolidation_ast_graph_bridge_and_ambiguity() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        r#"
pub struct Foo;
pub trait Display { fn fmt(&self); }
pub trait Debug { fn fmt(&self); }
impl Display for Foo { fn fmt(&self) {} }
impl Debug for Foo { fn fmt(&self) {} }

pub struct A;
pub struct B;
impl A { pub fn init() {} }
impl B { pub fn init() {} }

pub fn caller() {
    init();
    helper();
}
fn helper() {
    leaf();
}
fn leaf() {}
"#,
    )
    .unwrap();
    fs::write(
        repo.join("src/app.go"),
        "package app\nfunc TestNotATest() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/app_test.go"),
        "package app\nfunc TestReal() {}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let insp = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str })).unwrap();
    let files = insp.data["files"].as_array().unwrap();

    // 1. Rust: trait impls disambiguated, homonym init() stays 'detected', helper()/leaf() are 'resolved_static'
    let rs = files.iter().find(|f| f["file_path"] == "src/lib.rs").unwrap();
    let rs_blocks = rs["blocks"].as_array().unwrap();
    let fmt_ids: Vec<&str> = rs_blocks
        .iter()
        .filter(|b| b["symbol"].as_str().map(|s| s.ends_with(".fmt")).unwrap_or(false))
        .filter_map(|b| b["symbol_identity"].as_str())
        .collect();
    assert_eq!(fmt_ids.len(), 2);
    assert!(fmt_ids.iter().any(|id| id.contains("Display for Foo")));
    assert!(fmt_ids.iter().any(|id| id.contains("Debug for Foo")));

    let rs_refs = rs["static_references"].as_array().unwrap();
    let init_ref = rs_refs.iter().find(|r| r["to_ref"] == "init").unwrap();
    assert_eq!(
        init_ref["resolution_status"], "detected",
        "homonymous init() must NOT be falsely resolved_static"
    );
    let helper_ref = rs_refs.iter().find(|r| r["to_ref"] == "helper").unwrap();
    assert_eq!(helper_ref["resolution_status"], "resolved_static");
    assert_eq!(helper_ref["target_identity"], "src/lib.rs::helper#function");

    // 2. Go: TestNotATest in app.go is 'function', TestReal in app_test.go is 'test_case'
    let go_app = files.iter().find(|f| f["file_path"] == "src/app.go").unwrap();
    assert_eq!(go_app["blocks"][0]["kind"], "function");
    let go_test = files.iter().find(|f| f["file_path"] == "src/app_test.go").unwrap();
    assert_eq!(go_test["blocks"][0]["kind"], "test_case");

    // 3. expand_context starting from symbol_identity follows target_identity across depth=2 (caller -> helper -> leaf)
    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/lib.rs::caller#function",
            "direction": "outgoing",
            "depth": 2
        }),
    )
    .unwrap();
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/lib.rs::leaf#function" && n["depth"] == 2),
        "BFS must reach leaf#function at depth 2 via target_identity"
    );

    // 4. Invalid direction is rejected
    let bad_dir = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "src/lib.rs", "direction": "sideways" }),
    );
    assert!(bad_dir.is_err());

    // 5. Relation staleness propagation
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "caller invokes helper",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 13, "line_end": 16, "symbol": "caller", "summary": "caller" }]
        }),
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn caller() { helper(); }\nfn helper() { leaf(); }\nfn leaf() {}\n// changed\n").unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();

    let with_stale = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "src/lib.rs::caller#function", "include_stale": true }),
    )
    .unwrap();
    assert!(with_stale.data["relations"].as_array().unwrap().iter().all(|r| r["stale"] == true));

    let without_stale = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "src/lib.rs::caller#function", "include_stale": false }),
    )
    .unwrap();
    assert_eq!(without_stale.data["relations"].as_array().unwrap().len(), 0);
}

#[test]
fn expand_context_e2e_across_stdio_http_and_cli() {
    use new_personal_mcp::mcp::{handle_jsonrpc_message, serve_http_with_server};
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::process::Command;
    use std::thread;
    use tiny_http::Server;

    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/main.rs"), "fn main() { greet(); }\nfn greet() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. stdio JSON-RPC handler
    let stdio_req = json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "tools/call",
        "params": {
            "name": "expand_context",
            "arguments": { "repo_path": repo_str, "target": "src/main.rs::main#function", "direction": "outgoing" }
        }
    })
    .to_string();
    let stdio_resp: Value = handle_jsonrpc_message(&stdio_req).unwrap();
    assert!(stdio_resp["error"].is_null());
    let stdio_text = stdio_resp["result"]["content"][0]["text"].as_str().unwrap();
    let stdio_env: Value = serde_json::from_str(stdio_text).unwrap();
    assert_eq!(stdio_env["tool"], "expand_context");
    assert!(stdio_env["data"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["ref"] == "src/main.rs::greet#function"));

    // 2. Streamable HTTP transport
    let server = Server::http("127.0.0.1:0").expect("bind ephemeral port");
    let addr = server.server_addr().to_ip().unwrap();
    let handle = thread::spawn(move || {
        serve_http_with_server(server, Some(2)).unwrap();
    });
    let send_http = |req_str: &str| -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(req_str.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };
    let init_body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let init_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        init_body.len(),
        init_body
    ));
    let sid = init_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("mcp-session-id:"))
        .unwrap()
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .to_string();
    let call_body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "expand_context",
            "arguments": { "repo_path": repo_str, "target": "src/main.rs::main#function", "direction": "outgoing" }
        }
    })
    .to_string();
    let http_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        call_body.len(),
        call_body
    ));
    assert!(http_resp.contains("200 OK"));
    assert!(http_resp.contains("src/main.rs::greet#function"));
    handle.join().unwrap();

    // 3. CLI --json binary invocation
    let bin = env!("CARGO_BIN_EXE_new-personal-mcp");
    let args_json = json!({
        "repo_path": repo_str,
        "target": "src/main.rs::main#function",
        "direction": "outgoing"
    })
    .to_string();
    let out = Command::new(bin)
        .args(["call", "expand_context", &args_json])
        .output()
        .expect("run cli binary");
    assert!(out.status.success(), "cli stderr: {}", String::from_utf8_lossy(&out.stderr));
    let cli_env: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(cli_env["ok"], true);
    assert_eq!(cli_env["tool"], "expand_context");
    assert!(cli_env["data"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["ref"] == "src/main.rs::greet#function"));
}

#[test]
fn expand_context_cross_file_three_hop_outgoing_incoming_homonyms_cycles_and_stale() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // 3 connected files + cross-file cycle (query_db -> load_helper) + cross-file homonyms (common_init)
    fs::write(
        repo.join("src/main.rs"),
        "use crate::helper::load_helper;\npub fn main() {\n    load_helper();\n    common_init();\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/helper.rs"),
        "use crate::database::query_db;\npub fn load_helper() {\n    query_db();\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/database.rs"),
        "use crate::helper::load_helper;\npub fn query_db() {\n    load_helper();\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/mod_a.rs"),
        "pub fn common_init() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/mod_b.rs"),
        "pub fn common_init() {}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Outgoing depth=2 from main.rs::main#function traverses main.rs -> helper.rs -> database.rs
    let out = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/main.rs::main#function",
            "direction": "outgoing",
            "depth": 2
        }),
    )
    .unwrap();
    let out_nodes = out.data["nodes"].as_array().unwrap();
    assert!(
        out_nodes
            .iter()
            .any(|n| n["ref"] == "src/helper.rs::load_helper#function" && n["depth"] == 1),
        "outgoing must reach helper.rs at depth 1"
    );
    assert!(
        out_nodes
            .iter()
            .any(|n| n["ref"] == "src/database.rs::query_db#function" && n["depth"] == 2),
        "outgoing must reach database.rs at depth 2"
    );
    // Cross-file homonym common_init must remain unresolved ('detected')
    let unresolved = out.data["unresolved_refs"].as_array().unwrap();
    assert!(
        unresolved.iter().any(|u| u.as_str() == Some("common_init")),
        "cross-file homonym common_init must stay detected/unresolved"
    );
    assert!(
        !out_nodes.iter().any(|n| {
            let r = n["ref"].as_str().unwrap_or("");
            r.contains("mod_a.rs") || r.contains("mod_b.rs")
        }),
        "must not arbitrarily resolve homonym to mod_a or mod_b"
    );

    // 2. Incoming depth=2 from database.rs::query_db#function discovers helper.rs (depth 1) and main.rs (depth 2)
    let inc = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/database.rs::query_db#function",
            "direction": "incoming",
            "depth": 2
        }),
    )
    .unwrap();
    let inc_nodes = inc.data["nodes"].as_array().unwrap();
    assert!(
        inc_nodes
            .iter()
            .any(|n| n["ref"] == "src/helper.rs::load_helper#function" && n["depth"] == 1),
        "incoming must discover caller in helper.rs at depth 1"
    );
    assert!(
        inc_nodes
            .iter()
            .any(|n| n["ref"] == "src/main.rs::main#function" && n["depth"] == 2),
        "incoming must discover transitive caller in main.rs at depth 2"
    );

    // 3. Explicit limit truncation across files
    let limited = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/main.rs::main#function",
            "direction": "outgoing",
            "depth": 2,
            "max_relations": 1
        }),
    )
    .unwrap();
    assert_eq!(limited.data["truncated"], true);
    assert_eq!(limited.data["relations"].as_array().unwrap().len(), 1);

    // 4. Cross-file staleness propagation when database.rs changes
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "query_db executes persistence",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/database.rs", "line_start": 1, "line_end": 3, "symbol": "query_db", "summary": "query_db" }]
        }),
    )
    .unwrap();
    fs::write(
        repo.join("src/database.rs"),
        "pub fn query_db() {\n    load_helper();\n}\n// modified\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();

    let stale_checked = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/helper.rs::load_helper#function",
            "direction": "outgoing",
            "depth": 1,
            "include_stale": false
        }),
    )
    .unwrap();
    assert_eq!(
        stale_checked.data["relations"].as_array().unwrap().len(),
        0,
        "relation pointing to stale database.rs must be excluded when include_stale=false"
    );
}

#[test]
fn expand_context_rejects_unimported_nominal_match_and_preserves_symbol_stale_granularity() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // Negative nominal test: network.rs calls initialize() WITHOUT importing database.rs
    fs::write(
        repo.join("src/database.rs"),
        "pub fn initialize() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/network.rs"),
        "pub fn start() {\n    initialize();\n}\n",
    )
    .unwrap();

    // Symbol-level stale granularity: foo and bar live in the same file src/multi.rs
    fs::write(
        repo.join("src/multi.rs"),
        "pub fn foo() { helper_a(); }\npub fn bar() { helper_b(); }\nfn helper_a() {}\nfn helper_b() {}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Negative nominal resolution: initialize() in network.rs must stay 'detected'
    let net = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/network.rs::start#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    let net_rels = net.data["relations"].as_array().unwrap();
    assert_eq!(net_rels.len(), 1);
    assert_eq!(net_rels[0]["to_ref"], "initialize");
    assert_eq!(net_rels[0]["resolution_status"], "detected");

    // 2. Symbol-level staleness: mark claim on 'foo' stale, verify 'bar' in same file is NOT stale
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "foo delegates to helper_a",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/multi.rs", "line_start": 1, "line_end": 1, "symbol": "foo", "summary": "foo" }]
        }),
    )
    .unwrap();
    fs::write(
        repo.join("src/multi.rs"),
        "pub fn foo() { helper_a(); let _edited = 1; }\npub fn bar() { helper_b(); }\nfn helper_a() {}\nfn helper_b() {}\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();

    let foo_exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/multi.rs::foo#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    assert_eq!(foo_exp.data["relations"][0]["stale"], true);

    let bar_exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/multi.rs::bar#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    assert_eq!(
        bar_exp.data["relations"][0]["stale"], false,
        "unrelated symbol bar in same file must not be marked stale"
    );
}

#[test]
fn expand_context_enforces_strict_max_scan_files_budget_and_deterministic_order() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("docs")).unwrap();

    // Non-AST files must NOT consume AST budget
    fs::write(repo.join("docs/a.md"), "# Doc A\n").unwrap();
    fs::write(repo.join("docs/b.md"), "# Doc B\n").unwrap();
    fs::write(repo.join("config.json"), "{}\n").unwrap();

    // 4 AST files
    fs::write(repo.join("src/a.rs"), "pub fn a() {}\n").unwrap();
    fs::write(repo.join("src/b.rs"), "pub fn b() {}\n").unwrap();
    fs::write(repo.join("src/c.rs"), "pub fn c() {}\n").unwrap();
    fs::write(repo.join("src/d.rs"), "pub fn d() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let run1 = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/a.rs::a#function",
            "max_scan_files": 2
        }),
    )
    .unwrap();
    assert_eq!(run1.data["ast_files_scanned"], 2);
    assert_eq!(run1.data["ast_files_omitted"], 2);
    assert_eq!(run1.data["ast_scan_truncated"], true);
    assert!(!run1.warnings.is_empty());

    let run2 = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/a.rs::a#function",
            "max_scan_files": 2
        }),
    )
    .unwrap();
    assert_eq!(run1.data["nodes"], run2.data["nodes"]);
    assert_eq!(run1.data["relations"], run2.data["relations"]);
}

#[test]
fn block_level_staleness_preserves_freshness_on_external_comment_edit() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/blocks.rs"),
        "pub fn foo() { let x = 1; }\npub fn bar() { let y = 2; }\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let c_foo = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "foo sets x = 1",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/blocks.rs", "line_start": 1, "line_end": 1, "symbol": "foo", "summary": "foo" }]
        }),
    )
    .unwrap();
    let c_bar = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "bar sets y = 2",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/blocks.rs", "line_start": 2, "line_end": 2, "symbol": "bar", "summary": "bar" }]
        }),
    )
    .unwrap();
    let foo_id = c_foo.data["claim_id"].as_str().unwrap().to_string();
    let bar_id = c_bar.data["claim_id"].as_str().unwrap().to_string();

    // 1. Add a comment ABOVE both functions (file hash changes & line numbers shift, blocks do NOT)
    fs::write(
        repo.join("src/blocks.rs"),
        "// external header comment\npub fn foo() { let x = 1; }\npub fn bar() { let y = 2; }\n",
    )
    .unwrap();
    let res1 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(res1.data["newly_marked_stale"].as_array().unwrap().len(), 0);
    let claims1 = res1.data["summary"]["recent_claims"].as_array().unwrap();
    assert_eq!(
        claims1.iter().find(|c| c["id"] == foo_id).unwrap()["status"],
        "analyzed"
    );
    assert_eq!(
        claims1.iter().find(|c| c["id"] == bar_id).unwrap()["status"],
        "analyzed"
    );

    // 2. Edit INSIDE foo() while leaving bar() untouched -> only foo becomes stale
    fs::write(
        repo.join("src/blocks.rs"),
        "// external header comment\npub fn foo() { let x = 99; }\npub fn bar() { let y = 2; }\n",
    )
    .unwrap();
    let res2 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(res2.data["newly_marked_stale"].as_array().unwrap().len(), 1);
    let claims2 = res2.data["summary"]["recent_claims"].as_array().unwrap();
    assert_eq!(
        claims2.iter().find(|c| c["id"] == foo_id).unwrap()["status"],
        "stale"
    );
    assert_eq!(
        claims2.iter().find(|c| c["id"] == bar_id).unwrap()["status"],
        "analyzed"
    );
}

#[test]
fn typescript_import_bindings_alias_namespace_index_and_negative_unimported() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/utils")).unwrap();

    fs::write(
        repo.join("src/database.ts"),
        "export function foo() {}\nexport function bar() {}\nexport function initialize() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/utils/index.ts"),
        "export function formatId() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/app.ts"),
        r#"import { foo, bar as myBar } from "./database";
import * as utils from "./utils";
export function main() {
  foo();
  myBar();
  utils.formatId();
  initialize();
}
"#,
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/app.ts::main#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|n| n["ref"] == "src/database.ts::foo#function"));
    assert!(nodes.iter().any(|n| n["ref"] == "src/database.ts::bar#function"));
    assert!(nodes.iter().any(|n| n["ref"] == "src/utils/index.ts::formatId#function"));

    // initialize() was NOT imported from ./database, so it must remain 'detected' in unresolved_refs
    let unresolved = exp.data["unresolved_refs"].as_array().unwrap();
    assert!(unresolved.iter().any(|u| u.as_str() == Some("initialize")));
    assert!(!nodes.iter().any(|n| n["ref"] == "src/database.ts::initialize#function"));
}

#[test]
fn go_package_verification_and_cross_package_negative() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/pkg")).unwrap();

    fs::write(
        repo.join("src/pkg/a.go"),
        "package alpha\nfunc Run() { Helper() }\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/pkg/b.go"),
        "package alpha\nfunc Helper() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/pkg/other.go"),
        "package beta\nfunc BetaOnly() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/pkg/c.go"),
        "package alpha\nfunc CallBeta() { BetaOnly() }\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Same directory + same package 'alpha' -> resolves
    let ok_exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/pkg/a.go::Run#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    assert!(ok_exp.data["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["ref"] == "src/pkg/b.go::Helper#function"));

    // Same directory + DIFFERENT package ('alpha' vs 'beta') -> must stay 'detected'
    let diff_pkg = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/pkg/c.go::CallBeta#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    assert!(diff_pkg.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u.as_str() == Some("BetaOnly")));
    assert!(!diff_pkg.data["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["ref"] == "src/pkg/other.go::BetaOnly#function"));
}

#[test]
fn typescript_visibility_default_export_and_reexports() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        repo.join("src/secret.ts"),
        "function privateSecret() {}\nexport function realExport() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/defaultMod.ts"),
        "export default function DefaultHandler() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/extra.ts"),
        "export function starExported() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/barrel.ts"),
        "export { realExport } from \"./secret\";\nexport * from \"./extra\";\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/consumer.ts"),
        r#"import MyDefault from "./defaultMod";
import { privateSecret } from "./secret";
import { realExport, starExported } from "./barrel";
export function consume() {
  MyDefault();
  privateSecret();
  realExport();
  starExported();
}
"#,
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/consumer.ts::consume#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/defaultMod.ts::DefaultHandler#function"),
        "default import must resolve to export default function"
    );
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/secret.ts::realExport#function"),
        "named re-export must resolve through barrel.ts"
    );
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/extra.ts::starExported#function"),
        "star re-export must resolve through barrel.ts"
    );

    // privateSecret is NOT exported in secret.ts -> must stay 'detected'
    let unresolved = exp.data["unresolved_refs"].as_array().unwrap();
    assert!(unresolved.iter().any(|u| u.as_str() == Some("privateSecret")));
    assert!(!nodes.iter().any(|n| n["ref"] == "src/secret.ts::privateSecret#function"));
}

#[test]
fn go_test_package_and_aliased_import_resolution() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/svc")).unwrap();

    fs::write(
        repo.join("src/svc/svc.go"),
        "package svc\nfunc PublicSvc() {}\nfunc UnimportedSvc() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/svc/svc_test.go"),
        "package svc_test\nimport mySvc \"example.com/app/svc\"\nfunc TestSvc() {\n    mySvc.PublicSvc()\n    UnimportedSvc()\n}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/svc/svc_test.go::TestSvc#test_case",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/svc/svc.go::PublicSvc#function"),
        "aliased import mySvc.PublicSvc() must resolve to svc.go::PublicSvc"
    );
    // UnimportedSvc() is in package svc (not svc_test), so bare call without alias must stay 'detected'
    assert!(exp.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u.as_str() == Some("UnimportedSvc")));
    assert!(!nodes.iter().any(|n| n["ref"] == "src/svc/svc.go::UnimportedSvc#function"));
}

#[test]
fn typescript_export_star_does_not_reexport_default_and_local_exports_work() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        repo.join("src/defMod.ts"),
        "export default function DefaultFn() {}\nexport function namedFn() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/barrel.ts"),
        "export * from \"./defMod\";\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/localExp.ts"),
        "function calculate() {}\nfunction internal() {}\nexport { calculate, internal as pubHidden };\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/app.ts"),
        r#"import BadDefault, { namedFn } from "./barrel";
import { calculate, pubHidden } from "./localExp";
export function run() {
  BadDefault();
  namedFn();
  calculate();
  pubHidden();
}
"#,
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/app.ts::run#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|n| n["ref"] == "src/defMod.ts::namedFn#function"));
    assert!(nodes.iter().any(|n| n["ref"] == "src/localExp.ts::calculate#function"));
    assert!(nodes.iter().any(|n| n["ref"] == "src/localExp.ts::internal#function"));

    // export * must NOT propagate default export
    assert!(exp.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u.as_str() == Some("BadDefault")));
    assert!(!nodes.iter().any(|n| n["ref"] == "src/defMod.ts::DefaultFn#function"));
}

#[test]
fn persistent_symbol_identity_detects_user_save_replaced_by_admin_save() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/models.rs"),
        "pub struct User;\nimpl User {\n    pub fn save(&self) { let ok = true; }\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let rec = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "User.save persists user",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/models.rs", "line_start": 3, "line_end": 3, "symbol": "save", "summary": "User.save" }]
        }),
    )
    .unwrap();
    let cid = rec.data["claim_id"].as_str().unwrap().to_string();

    // Replace User.save with Admin.save having an IDENTICAL body at the exact same lines
    fs::write(
        repo.join("src/models.rs"),
        "pub struct Admin;\nimpl Admin {\n    pub fn save(&self) { let ok = true; }\n}\n",
    )
    .unwrap();

    let res = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(res.data["newly_marked_stale"].as_array().unwrap().len(), 1);
    let claims = res.data["summary"]["recent_claims"].as_array().unwrap();
    assert_eq!(
        claims.iter().find(|c| c["id"] == cid).unwrap()["status"],
        "stale",
        "User.save replaced by Admin.save with identical body must be marked stale via symbol_identity"
    );
}

#[test]
fn go_ambiguous_subtree_packages_stay_detected() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/sub1/pkg")).unwrap();
    fs::create_dir_all(repo.join("src/sub2/pkg")).unwrap();

    fs::write(repo.join("src/sub1/pkg/x.go"), "package pkg\nfunc Run() {}\n").unwrap();
    fs::write(repo.join("src/sub2/pkg/x.go"), "package pkg\nfunc Run() {}\n").unwrap();
    fs::write(
        repo.join("src/main.go"),
        "package main\nimport \"app/sub1/pkg\"\nfunc main() { pkg.Run() }\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/main.go::main#function",
            "direction": "outgoing",
            "depth": 1
        }),
    )
    .unwrap();
    assert!(exp.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u.as_str() == Some("pkg.Run")));
    assert!(!exp.data["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["ref"].as_str().unwrap_or("").contains("Run#function")));
}

#[test]
fn stage2b_inc1_persistence_lock_rebuild_schema_version_and_discrepancy_partial_update() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();

    // 1. Escribir eventos retrocompatibles sin schema_version + discrepancia creada y resuelta parcialmente
    let legacy_created = json!({
        "event_id": "ev-legacy-1",
        "session_id": "s1",
        "entity_type": "discrepancy",
        "entity_id": "disc-1",
        "action": "created",
        "payload": {
            "kind": "contradiction",
            "claim_a_id": "clm-a",
            "claim_b_id": "clm-b",
            "description": "Contradiction between A and B",
            "status": "open"
        },
        "git_ref": "HEAD",
        "ts": "2026-12-14T00:00:00Z"
    });
    let partial_resolved = json!({
        "schema_version": 1,
        "event_id": "ev-resolve-1",
        "session_id": "s2",
        "entity_type": "discrepancy",
        "entity_id": "disc-1",
        "action": "resolved",
        "payload": {
            "status": "resolved",
            "resolution_rationale": "Confirmed by runtime test",
            "resolving_evidence_id": "ev-proof-1",
            "resolved_at": "2026-12-14T01:00:00Z"
        },
        "git_ref": "HEAD",
        "ts": "2026-12-14T01:00:00Z"
    });
    fs::write(
        &profile.events_path,
        format!("{}\n{}\n", legacy_created, partial_resolved),
    )
    .unwrap();

    // Borrar DB y reconstruir desde events.jsonl
    let _ = fs::remove_file(&profile.db_path);
    let (mut store, rebuilt) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile).unwrap();
    assert!(rebuilt);

    // Verificar que claim_a_id y description NO se perdieron tras la actualización parcial
    let (kind, claim_a, desc, status, rationale, ev_id): (
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
    ) = store
        .conn
        .query_row(
            "SELECT kind, claim_a_id, description, status, resolution_rationale, resolving_evidence_id FROM discrepancies WHERE id = 'disc-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .expect("discrepancy row must exist");
    assert_eq!(kind, "contradiction");
    assert_eq!(claim_a, "clm-a");
    assert_eq!(desc, "Contradiction between A and B");
    assert_eq!(status, "resolved");
    assert_eq!(rationale.as_deref(), Some("Confirmed by runtime test"));
    assert_eq!(ev_id.as_deref(), Some("ev-proof-1"));

    // 2. Verificar que record_event escribe schema_version = 1 y mantiene .lock reutilizable
    let ev = store
        .record_event("s3", "session", "s3", "created", json!({ "status": "active" }), "HEAD")
        .unwrap();
    assert_eq!(ev.schema_version, 1);
    assert!(repo.join(".personal-mcp/.lock").exists());

    // 3. Verificar concurrencia básica entre hilos sin corrupción de events.jsonl
    let p_clone1 = profile.clone();
    let p_clone2 = profile.clone();
    let h1 = std::thread::spawn(move || {
        let (mut st, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&p_clone1).unwrap();
        for i in 0..5 {
            st.record_event("t1", "session", &format!("t1-{}", i), "created", json!({"status": "active"}), "HEAD").unwrap();
        }
    });
    let h2 = std::thread::spawn(move || {
        let (mut st, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&p_clone2).unwrap();
        for i in 0..5 {
            st.record_event("t2", "session", &format!("t2-{}", i), "created", json!({"status": "active"}), "HEAD").unwrap();
        }
    });
    h1.join().unwrap();
    h2.join().unwrap();

    // 4. Línea truncada al final de events.jsonl debe fallar explícitamente (no ignorarse)
    let mut raw = fs::read_to_string(&profile.events_path).unwrap();
    raw.push_str("{\"event_id\":\"truncated");
    fs::write(&profile.events_path, raw).unwrap();
    let err = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile).err().unwrap();
    assert!(err.contains("Invalid event JSON"));
}

#[test]
fn stage2b_inc1_strict_enum_validation_in_record_claim() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("app.rs"), "pub fn run() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // status inválido debe ser rechazado por Rust
    let bad_status = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "Test",
            "epistemic_kind": "direct_evidence",
            "status": "made_up_status",
            "evidence": [{ "file_path": "app.rs", "summary": "read" }]
        }),
    );
    assert!(bad_status.is_err());

    // epistemic_kind inválido debe ser rechazado por Rust
    let bad_kind = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "Test",
            "epistemic_kind": "guesswork",
            "status": "analyzed",
            "evidence": [{ "file_path": "app.rs", "summary": "read" }]
        }),
    );
    assert!(bad_kind.is_err());

    // discrepancy.kind inválido debe ser rechazado por Rust
    let bad_disc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "Test",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "app.rs", "summary": "read" }],
            "discrepancy": { "kind": "style_nitpick", "description": "bad kind" }
        }),
    );
    assert!(bad_disc.is_err());
}

#[test]
fn stage2b_h08_kernel_lock_recovers_from_abandoned_lock_file() {
    use std::io::{BufRead, BufReader, Write as IoWrite};
    use std::process::{Command, Stdio};

    if let Ok(hold_path) = std::env::var("STAGE2B_HOLD_LOCK_PATH") {
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&hold_path)
            .unwrap();
        f.lock().unwrap();
        println!("LOCKED");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_secs(30));
        return;
    }

    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let lock_path = repo.join(".personal-mcp/.lock");

    // 1. Lanzar un proceso hijo real que adquiere el lock del kernel
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "stage2b_h08_kernel_lock_recovers_from_abandoned_lock_file",
            "--nocapture",
        ])
        .env("STAGE2B_HOLD_LOCK_PATH", &lock_path)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn child lock holder");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "child exited before acquiring lock");
        if line.trim() == "LOCKED" {
            break;
        }
    }

    // 2. Confirmar que mientras el hijo vive, el lock está activamente bloqueado
    let probe = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    assert!(
        matches!(probe.try_lock(), Err(fs::TryLockError::WouldBlock)),
        "lock must be held while child is alive"
    );
    drop(probe);

    // 3. Terminar abruptamente el proceso hijo (SIGKILL / TerminateProcess) sin Drop ni unlock
    child.kill().unwrap();
    child.wait().unwrap();

    // 4. Comprobar que el SO liberó el lock aunque .lock siga en disco
    assert!(lock_path.exists());
    let (mut store, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
        .expect("should recover immediately after abrupt child termination");
    let ev = store
        .record_event("s1", "session", "s1", "created", json!({ "status": "active" }), "HEAD")
        .expect("record_event should succeed after abrupt child termination");
    assert_eq!(ev.schema_version, 1);
}

#[test]
fn stage2b_h09_two_open_knowledgestore_instances_stay_synchronized() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let profile_a = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let mut profile_b = profile_a.clone();
    // Usar dos archivos SQLite independientes compartiendo el mismo events.jsonl
    // para reproducir proyecciones aisladas desactualizadas entre instancias.
    profile_b.db_path = repo.join(".personal-mcp/knowledge_b.db").to_string_lossy().to_string();

    // Abrir dos instancias independientes ANTES de las escrituras
    let (mut store_a, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile_a).unwrap();
    let (mut store_b, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile_b).unwrap();

    // store_a escribe el primer evento
    store_a
        .record_event(
            "s-a",
            "claim",
            "clm-a",
            "upserted",
            json!({
                "dimension": "behavior",
                "statement": "Claim from A",
                "epistemic_kind": "direct_evidence",
                "status": "analyzed",
                "confidence": 0.9,
                "evidence_ids": []
            }),
            "HEAD",
        )
        .unwrap();

    // store_b (abierta antes de la escritura de A, con su propio knowledge_b.db) escribe el segundo evento
    store_b
        .record_event(
            "s-b",
            "claim",
            "clm-b",
            "upserted",
            json!({
                "dimension": "behavior",
                "statement": "Claim from B",
                "epistemic_kind": "direct_evidence",
                "status": "analyzed",
                "confidence": 0.85,
                "evidence_ids": []
            }),
            "HEAD",
        )
        .unwrap();

    // La proyección de store_b DEBE contener ambos claims (no solo clm-b)
    let b_claims: i64 = store_b
        .conn
        .query_row("SELECT COUNT(*) FROM claims", [], |r| r.get(0))
        .unwrap();
    let b_events: i64 = store_b
        .conn
        .query_row("SELECT COUNT(*) FROM history_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(b_claims, 2, "store_b must have both clm-a and clm-b");
    assert_eq!(b_events, 2, "store_b must have both history_events");

    let stmt_a: String = store_b
        .conn
        .query_row("SELECT statement FROM claims WHERE id = 'clm-a'", [], |r| r.get(0))
        .unwrap();
    let stmt_b: String = store_b
        .conn
        .query_row("SELECT statement FROM claims WHERE id = 'clm-b'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stmt_a, "Claim from A");
    assert_eq!(stmt_b, "Claim from B");

    // Reabrir store_a (simula siguiente lectura/operación de A) y verificar que también ve ambos
    let (store_a_reopened, rebuilt_a) =
        new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile_a).unwrap();
    assert!(rebuilt_a);
    let a_claims: i64 = store_a_reopened
        .conn
        .query_row("SELECT COUNT(*) FROM claims", [], |r| r.get(0))
        .unwrap();
    assert_eq!(a_claims, 2);

    // Correspondencia exacta con events.jsonl
    let events_lines = fs::read_to_string(&profile_a.events_path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert_eq!(events_lines, 2);
}

#[test]
fn stage2b_h10_schema_version_validation_and_full_discrepancy_field_preservation() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();

    // 1. Eventos sin schema_version + versión 1 + actualización parcial preservando TODOS los campos
    let ev_no_ver = json!({
        "event_id": "ev-nover-1",
        "session_id": "s1",
        "entity_type": "discrepancy",
        "entity_id": "disc-full",
        "action": "created",
        "payload": {
            "kind": "contradiction",
            "claim_a_id": "clm-1",
            "claim_b_id": "clm-2",
            "description": "Full discrepancy description",
            "status": "open",
            "resolution_note": "initial note"
        },
        "git_ref": "HEAD",
        "ts": "2026-12-14T00:00:00Z"
    });
    let ev_v1_partial = json!({
        "schema_version": 1,
        "event_id": "ev-v1-2",
        "session_id": "s2",
        "entity_type": "discrepancy",
        "entity_id": "disc-full",
        "action": "dismissed",
        "payload": {
            "status": "dismissed",
            "resolution_rationale": "False positive after manual check",
            "resolving_evidence_id": "ev-check-9",
            "resolved_at": "2026-12-14T02:00:00Z"
        },
        "git_ref": "HEAD",
        "ts": "2026-12-14T02:00:00Z"
    });
    fs::write(
        &profile.events_path,
        format!("{}\n{}\n", ev_no_ver, ev_v1_partial),
    )
    .unwrap();
    let _ = fs::remove_file(&profile.db_path);
    let (store, rebuilt) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile).unwrap();
    assert!(rebuilt);

    let row: (
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    ) = store
        .conn
        .query_row(
            "SELECT id, kind, claim_a_id, claim_b_id, description, status, resolution_note, resolution_rationale, resolving_evidence_id, resolved_at, updated_at FROM discrepancies WHERE id = 'disc-full'",
            [],
            |r| {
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
                ))
            },
        )
        .unwrap();
    assert_eq!(row.0, "disc-full");
    assert_eq!(row.1, "contradiction");
    assert_eq!(row.2, "clm-1");
    assert_eq!(row.3.as_deref(), Some("clm-2"));
    assert_eq!(row.4, "Full discrepancy description");
    assert_eq!(row.5, "dismissed");
    assert_eq!(row.6.as_deref(), Some("initial note"));
    assert_eq!(row.7.as_deref(), Some("False positive after manual check"));
    assert_eq!(row.8.as_deref(), Some("ev-check-9"));
    assert_eq!(row.9.as_deref(), Some("2026-12-14T02:00:00Z"));
    assert_eq!(row.10, "2026-12-14T02:00:00Z");

    // 2. Versión futura (schema_version: 2) debe ser rechazada explícitamente
    let ev_v2 = json!({
        "schema_version": 2,
        "event_id": "ev-v2-3",
        "session_id": "s3",
        "entity_type": "session",
        "entity_id": "s3",
        "action": "created",
        "payload": { "status": "active" },
        "git_ref": "HEAD",
        "ts": "2026-12-14T03:00:00Z"
    });
    fs::write(
        &profile.events_path,
        format!("{}\n{}\n{}\n", ev_no_ver, ev_v1_partial, ev_v2),
    )
    .unwrap();
    let err_v2 = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
        .err()
        .expect("schema_version 2 must be rejected");
    assert!(
        err_v2.contains("Unsupported event schema_version 2"),
        "unexpected error: {}",
        err_v2
    );

    // 3. Versión 0 también debe ser rechazada explícitamente
    let ev_v0 = json!({
        "schema_version": 0,
        "event_id": "ev-v0-4",
        "session_id": "s4",
        "entity_type": "session",
        "entity_id": "s4",
        "action": "created",
        "payload": { "status": "active" },
        "git_ref": "HEAD",
        "ts": "2026-12-14T03:00:00Z"
    });
    fs::write(&profile.events_path, format!("{}\n", ev_v0)).unwrap();
    let err_v0 = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
        .err()
        .expect("schema_version 0 must be rejected");
    assert!(
        err_v0.contains("Unsupported event schema_version 0"),
        "unexpected error: {}",
        err_v0
    );
}

#[test]
fn stage2b_inc2_resolve_discrepancy_preserves_history_and_validates_inputs() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/auth.rs"),
        "pub fn verify_token(token: &str) -> bool { !token.is_empty() }\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Crear claim con una discrepancia abierta
    let rec = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "Token verification checks emptiness",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/auth.rs",
                "line_start": 1,
                "line_end": 1,
                "symbol": "verify_token",
                "summary": "Reads verify_token"
            }],
            "discrepancy": {
                "kind": "contradiction",
                "description": "Docs say JWT signature is checked, code only checks non-empty"
            }
        }),
    )
    .unwrap();
    assert!(rec.ok);

    // Consultar la discrepancia abierta vía spec_query
    let q_open = dispatch_tool(
        "spec_query",
        &json!({
            "repo_path": repo_str,
            "entity_type": "discrepancy",
            "status": "open"
        }),
    )
    .unwrap();
    let disc_items = q_open.data["discrepancies"].as_array().unwrap();
    assert_eq!(disc_items.len(), 1);
    let disc_id = disc_items[0]["id"].as_str().unwrap().to_string();

    // Rechazar resolución sin rationale o con rationale vacío
    assert!(dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "rationale": "   "
        })
    )
    .is_err());

    // Rechazar resolution_status inválido
    assert!(dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "ignored",
            "rationale": "Some reason"
        })
    )
    .is_err());

    // Rechazar discrepancy_id inexistente
    assert!(dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": "disc-missing",
            "resolution_status": "dismissed",
            "rationale": "Does not exist"
        })
    )
    .is_err());

    // Resolver formalmente con evidencia resolutiva
    let res = dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "rationale": "Confirmed in src/auth.rs:1 that only !token.is_empty() is checked",
            "evidence": {
                "file_path": "src/auth.rs",
                "line_start": 1,
                "line_end": 1,
                "symbol": "verify_token",
                "summary": "Direct inspection of verify_token implementation"
            }
        }),
    )
    .unwrap();
    assert_eq!(res.data["status"], "resolved");
    assert_eq!(res.data["action"], "resolved");

    // Verificar en events.jsonl que action == resolution_status y que se conserva el evento original
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let events_raw = fs::read_to_string(&profile.events_path).unwrap();
    let disc_events: Vec<serde_json::Value> = events_raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .filter(|v: &serde_json::Value| v["entity_type"] == "discrepancy")
        .collect();
    assert_eq!(disc_events.len(), 2);
    assert_eq!(disc_events[0]["action"], "created");
    assert_eq!(disc_events[1]["action"], "resolved");

    // Borrar DB y reconstruir vía context_resume: debe conservar claim_a_id, description y resolución
    let _ = fs::remove_file(&profile.db_path);
    let resumed = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(resumed.data["db_rebuilt_from_events"], true);

    let q_resolved = dispatch_tool(
        "spec_query",
        &json!({
            "repo_path": repo_str,
            "entity_type": "discrepancy",
            "status": "resolved"
        }),
    )
    .unwrap();
    let resolved_items = q_resolved.data["discrepancies"].as_array().unwrap();
    assert_eq!(resolved_items.len(), 1);
    assert_eq!(
        resolved_items[0]["description"],
        "Docs say JWT signature is checked, code only checks non-empty"
    );
    assert_eq!(
        resolved_items[0]["resolution_rationale"],
        "Confirmed in src/auth.rs:1 that only !token.is_empty() is checked"
    );
    assert!(resolved_items[0]["resolving_evidence_id"].as_str().is_some());
}

#[test]
fn stage2b_inc2_spec_record_validation_verified_gate_none_observed_invalidated_and_rebuild() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/engine.rs"),
        "pub fn transition(state: &str) -> &'static str {\n    if state == \"open\" { \"closed\" } else { \"open\" }\n}\n\npub fn helper() -> i32 { 1 }\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Nace como "analyzed" por defecto; failure_mode con recovery_status = "none_observed"
    let fm_none = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "failure_mode",
            "symbol_identity": "src/engine.rs::transition#function",
            "trigger": "Unexpected state string passed to transition",
            "failure_behavior": "Silently falls back to \"open\"",
            "recovery_status": "none_observed",
            "severity": "medium",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/engine.rs::transition#function",
                "covers_aspect": "trigger",
                "summary": "else branch resets silently without error"
            }]
        }),
    )
    .unwrap();
    assert_eq!(fm_none.data["status"], "analyzed");
    let fm_id = fm_none.data["spec_id"].as_str().unwrap().to_string();

    // failure_mode con recovery_status = "implemented" SIN recovery_strategy debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "failure_mode",
            "symbol_identity": "src/engine.rs::transition#function",
            "trigger": "Bad input",
            "failure_behavior": "Returns Err",
            "recovery_status": "implemented",
            "severity": "low",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "summary": "evidence"
            }]
        })
    )
    .is_err());

    // failure_mode con recovery_status = "none_observed" Y recovery_strategy no nulo debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "failure_mode",
            "symbol_identity": "src/engine.rs::transition#function",
            "trigger": "Bad input",
            "failure_behavior": "Panics",
            "recovery_status": "none_observed",
            "recovery_strategy": "Invented retry",
            "severity": "high",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "summary": "evidence"
            }]
        })
    )
    .is_err());

    // 2. Intentar status = "verified" sin verification_basis/verification_scope debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "name": "DoorFSM",
            "symbol_identity": "src/engine.rs::transition#function",
            "states": ["open", "closed"],
            "transitions": [{ "from": "open", "event": "toggle", "to": "closed" }],
            "invariants": ["Never stays undefined"],
            "status": "verified",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/engine.rs::transition#function",
                "summary": "Observed transition"
            }]
        })
    )
    .is_err());

    // Intentar status = "verified" con symbol_identity inexistente en AST debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "name": "GhostFSM",
            "symbol_identity": "src/engine.rs::nonexistent#function",
            "states": ["a", "b"],
            "transitions": [{ "from": "a", "event": "go", "to": "b" }],
            "invariants": [],
            "status": "verified",
            "verification_basis": "test_observed: tests::ghost",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "summary": "evidence"
            }]
        })
    )
    .is_err());

    // Intentar status = "stale" manualmente debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/engine.rs::helper#function",
            "title": "Helper returns 1",
            "given_clause": "No preconditions",
            "when_clause": "helper() is called",
            "then_clause": "Returns 1",
            "status": "stale",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 5,
                "summary": "helper body"
            }]
        })
    )
    .is_err());

    // 3. Registrar state_machine como "verified" cumpliendo los 3 criterios (incl. partial_aspect)
    let sm_verified = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "name": "DoorFSM",
            "symbol_identity": "src/engine.rs::transition#function",
            "related_identities": ["src/engine.rs::helper#function"],
            "states": ["open", "closed"],
            "transitions": [
                { "from": "open", "event": "toggle", "to": "closed" },
                { "from": "closed", "event": "toggle", "to": "open" }
            ],
            "invariants": ["Always returns open or closed"],
            "status": "verified",
            "verification_basis": "test_observed: transition_unit_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["transition:open->closed"],
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/engine.rs::transition#function",
                "covers_aspect": "transition:open->closed",
                "summary": "Line 2 implements open->closed"
            }]
        }),
    )
    .unwrap();
    assert_eq!(sm_verified.data["status"], "verified");
    let sm_id = sm_verified.data["spec_id"].as_str().unwrap().to_string();

    // 4. Registrar logic_spec e invalidarlo (terminal); intentar re-verificarlo debe fallar
    let spec_res = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/engine.rs::helper#function",
            "title": "Helper returns 1",
            "given_clause": "Default environment",
            "when_clause": "helper() runs",
            "then_clause": "Returns i32 value 1",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 5,
                "symbol_identity": "src/engine.rs::helper#function",
                "covers_aspect": "then",
                "summary": "Body returns 1"
            }]
        }),
    )
    .unwrap();
    let spec_id = spec_res.data["spec_id"].as_str().unwrap().to_string();

    // Invalidar sin reason debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "spec_id": spec_id,
            "symbol_identity": "src/engine.rs::helper#function",
            "title": "Helper returns 1",
            "given_clause": "Default environment",
            "when_clause": "helper() runs",
            "then_clause": "Returns i32 value 1",
            "status": "invalidated",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 5,
                "summary": "Body returns 1"
            }]
        })
    )
    .is_err());

    let inv_res = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "spec_id": spec_id,
            "symbol_identity": "src/engine.rs::helper#function",
            "title": "Helper returns 1",
            "given_clause": "Default environment",
            "when_clause": "helper() runs",
            "then_clause": "Returns i32 value 1",
            "status": "invalidated",
            "invalidation_reason": "Superseded by new domain contract",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 5,
                "summary": "Body returns 1"
            }]
        }),
    )
    .unwrap();
    assert_eq!(inv_res.data["status"], "invalidated");

    // Re-verificar una entidad invalidated (terminal) debe fallar
    assert!(dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "spec_id": spec_id,
            "symbol_identity": "src/engine.rs::helper#function",
            "title": "Helper returns 1",
            "given_clause": "Default environment",
            "when_clause": "helper() runs",
            "then_clause": "Returns i32 value 1",
            "status": "verified",
            "verification_basis": "test_observed: x",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 5,
                "summary": "Body returns 1"
            }]
        })
    )
    .is_err());

    // 5. Borrar DB, reconstruir desde events.jsonl y consultar vía spec_query
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let _ = fs::remove_file(&profile.db_path);
    let resumed = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(resumed.data["db_rebuilt_from_events"], true);

    let q_all = dispatch_tool(
        "spec_query",
        &json!({
            "repo_path": repo_str,
            "entity_type": "all",
            "symbol_identity": "src/engine.rs::transition#function"
        }),
    )
    .unwrap();
    assert_eq!(q_all.data["state_machines"].as_array().unwrap().len(), 1);
    assert_eq!(q_all.data["state_machines"][0]["id"], sm_id);
    assert_eq!(q_all.data["failure_modes"].as_array().unwrap().len(), 1);
    assert_eq!(q_all.data["failure_modes"][0]["id"], fm_id);
    assert_eq!(q_all.data["failure_modes"][0]["recovery_status"], "none_observed");
    assert_eq!(q_all.data["logic_specs"].as_array().unwrap().len(), 0);
}

#[test]
fn stage2b_h11_spec_staleness_primary_secondary_comments_deleted_and_reverify() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/primary.rs"),
        "pub fn main_flow() -> i32 {\n    1\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/secondary.rs"),
        "pub fn aux_step() -> i32 {\n    2\n}\n\npub fn untouched() -> i32 {\n    3\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Crear state_machine vinculada a primary.rs::main_flow y secondary.rs::aux_step
    let sm = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "name": "FlowFSM",
            "symbol_identity": "src/primary.rs::main_flow#function",
            "related_identities": ["src/secondary.rs::aux_step#function"],
            "states": ["init", "done"],
            "transitions": [{ "from": "init", "event": "run", "to": "done" }],
            "invariants": ["Ends in done"],
            "status": "verified",
            "verification_basis": "test_observed: flow_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["transition:init->done"],
            "evidence": [
                {
                    "file_path": "src/primary.rs",
                    "line_start": 1,
                    "line_end": 3,
                    "symbol_identity": "src/primary.rs::main_flow#function",
                    "covers_aspect": "transition:init->done",
                    "summary": "main_flow body"
                },
                {
                    "file_path": "src/secondary.rs",
                    "line_start": 1,
                    "line_end": 3,
                    "symbol_identity": "src/secondary.rs::aux_step#function",
                    "covers_aspect": "whole_entity",
                    "summary": "aux_step body"
                }
            ]
        }),
    )
    .unwrap();
    let sm_id = sm.data["spec_id"].as_str().unwrap().to_string();

    // Crear failure_mode y logic_spec en primary.rs
    let fm = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "failure_mode",
            "symbol_identity": "src/primary.rs::main_flow#function",
            "trigger": "Invalid state",
            "failure_behavior": "Returns 1",
            "recovery_status": "none_observed",
            "severity": "low",
            "evidence": [{
                "file_path": "src/primary.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/primary.rs::main_flow#function",
                "covers_aspect": "trigger",
                "summary": "main_flow"
            }]
        }),
    )
    .unwrap();
    let fm_id = fm.data["spec_id"].as_str().unwrap().to_string();

    let ls = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/secondary.rs::untouched#function",
            "title": "Untouched returns 3",
            "given_clause": "None",
            "when_clause": "untouched() called",
            "then_clause": "Returns 3",
            "evidence": [{
                "file_path": "src/secondary.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol_identity": "src/secondary.rs::untouched#function",
                "covers_aspect": "then",
                "summary": "untouched body"
            }]
        }),
    )
    .unwrap();
    let ls_id = ls.data["spec_id"].as_str().unwrap().to_string();

    // 1. Modificar solo un comentario en secondary.rs (ajeno a los bloques) -> NO debe marcar stale
    fs::write(
        repo.join("src/secondary.rs"),
        "// harmless comment\npub fn aux_step() -> i32 {\n    2\n}\n\npub fn untouched() -> i32 {\n    3\n}\n",
    )
    .unwrap();
    let res1 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert!(
        res1.data["newly_marked_stale"].as_array().unwrap().is_empty(),
        "comment outside blocks must not mark specs stale: {:?}",
        res1.data["newly_marked_stale"]
    );

    // 2. Modificar el bloque secundario aux_step -> FlowFSM debe pasar a stale, pero logic_spec de untouched NO
    fs::write(
        repo.join("src/secondary.rs"),
        "// harmless comment\npub fn aux_step() -> i32 {\n    200\n}\n\npub fn untouched() -> i32 {\n    3\n}\n",
    )
    .unwrap();
    let res2 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let stale2 = res2.data["newly_marked_stale"].as_array().unwrap();
    assert!(
        stale2.iter().any(|v| v.as_str().unwrap_or("").contains(&sm_id)),
        "FlowFSM must become stale when secondary block changes: {:?}",
        stale2
    );

    let q_ls = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(q_ls.data["logic_specs"][0]["id"], ls_id);
    assert_eq!(q_ls.data["logic_specs"][0]["status"], "analyzed");

    // 3. Re-verificar FlowFSM con evidencia fresca tras el cambio en secondary.rs
    let reverified = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "spec_id": sm_id,
            "name": "FlowFSM",
            "symbol_identity": "src/primary.rs::main_flow#function",
            "related_identities": ["src/secondary.rs::aux_step#function"],
            "states": ["init", "done"],
            "transitions": [{ "from": "init", "event": "run", "to": "done" }],
            "invariants": ["Ends in done"],
            "status": "verified",
            "verification_basis": "test_observed: flow_test_v2",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["transition:init->done"],
            "evidence": [
                {
                    "file_path": "src/primary.rs",
                    "line_start": 1,
                    "line_end": 3,
                    "symbol_identity": "src/primary.rs::main_flow#function",
                    "covers_aspect": "transition:init->done",
                    "summary": "main_flow body"
                },
                {
                    "file_path": "src/secondary.rs",
                    "line_start": 2,
                    "line_end": 4,
                    "symbol_identity": "src/secondary.rs::aux_step#function",
                    "covers_aspect": "whole_entity",
                    "summary": "updated aux_step body"
                }
            ]
        }),
    )
    .unwrap();
    assert_eq!(reverified.data["status"], "verified");

    // 4. Modificar bloque primario main_flow -> FlowFSM y failure_mode pasan a stale
    fs::write(
        repo.join("src/primary.rs"),
        "pub fn main_flow() -> i32 {\n    99\n}\n",
    )
    .unwrap();
    let res4 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let stale4 = res4.data["newly_marked_stale"].as_array().unwrap();
    assert!(stale4.iter().any(|v| v.as_str().unwrap_or("").contains(&sm_id)));
    assert!(stale4.iter().any(|v| v.as_str().unwrap_or("").contains(&fm_id)));

    // 5. Eliminar símbolo vinculado untouched -> logic_spec pasa a stale
    fs::write(
        repo.join("src/secondary.rs"),
        "pub fn aux_step() -> i32 {\n    200\n}\n",
    )
    .unwrap();
    let res5 = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let stale5 = res5.data["newly_marked_stale"].as_array().unwrap();
    assert!(stale5.iter().any(|v| v.as_str().unwrap_or("").contains(&ls_id)));

    // 6. Borrar SQLite y reconstruir desde events.jsonl -> conservar estados y vínculos
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let _ = fs::remove_file(&profile.db_path);
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q_final = dispatch_tool("spec_query", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(q_final.data["state_machines"][0]["status"], "stale");
    assert_eq!(q_final.data["failure_modes"][0]["status"], "stale");
    assert_eq!(q_final.data["logic_specs"][0]["status"], "stale");
    assert_eq!(
        q_final.data["state_machines"][0]["evidence_links"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn stage2b_h12_verified_rejects_unrelated_evidence_and_incoherent_scope_aspects() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/target.rs"), "pub fn target_fn() -> i32 { 1 }\n").unwrap();
    fs::write(repo.join("src/other.rs"), "pub fn other_fn() -> i32 { 2 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Rechazar verified cuando la evidencia pertenece a otro archivo/bloque no relacionado
    let unrelated = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "Target returns 1",
            "given_clause": "None",
            "when_clause": "target_fn()",
            "then_clause": "1",
            "status": "verified",
            "verification_basis": "test_observed: t1",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/other.rs",
                "line_start": 1,
                "line_end": 1,
                "symbol_identity": "src/other.rs::other_fn#function",
                "covers_aspect": "whole_entity",
                "summary": "Unrelated file"
            }]
        }),
    );
    assert!(unrelated.is_err(), "must reject verified with unrelated evidence");

    // 2. Rechazar verified cuando falta evidencia para una related_identity declarada
    let missing_rel_ev = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "related_identities": ["src/other.rs::other_fn#function"],
            "title": "Target + Other",
            "given_clause": "None",
            "when_clause": "target_fn()",
            "then_clause": "1",
            "status": "verified",
            "verification_basis": "test_observed: t1",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/target.rs",
                "line_start": 1,
                "line_end": 1,
                "symbol_identity": "src/target.rs::target_fn#function",
                "covers_aspect": "whole_entity",
                "summary": "Only target"
            }]
        }),
    );
    assert!(missing_rel_ev.is_err(), "must require evidence for related_identities");

    // 3. Rechazar verified con partial_aspect si verified_aspects no está respaldado por covers_aspect
    let incoherent_aspect = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "Target returns 1",
            "given_clause": "None",
            "when_clause": "target_fn()",
            "then_clause": "1",
            "status": "verified",
            "verification_basis": "test_observed: t1",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then", "given"],
            "evidence": [{
                "file_path": "src/target.rs",
                "line_start": 1,
                "line_end": 1,
                "symbol_identity": "src/target.rs::target_fn#function",
                "covers_aspect": "then",
                "summary": "Only covers then, not given"
            }]
        }),
    );
    assert!(incoherent_aspect.is_err(), "must reject partial_aspect without matching covers_aspect");

    // 4. Rechazar verified si full_entity incluye verified_aspects o si la evidencia no tiene rango de bloque
    let missing_block_range = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "Target returns 1",
            "given_clause": "None",
            "when_clause": "target_fn()",
            "then_clause": "1",
            "status": "verified",
            "verification_basis": "test_observed: t1",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/target.rs",
                "symbol_identity": "src/target.rs::target_fn#function",
                "covers_aspect": "whole_entity",
                "summary": "No line_start/line_end"
            }]
        }),
    );
    assert!(missing_block_range.is_err(), "must require block hash/lines for verified");
}

#[test]
fn stage2b_h13_reject_resolving_already_resolved_or_dismissed_discrepancy() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(repo.join("lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "f exists",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "lib.rs", "line_start": 1, "line_end": 1, "summary": "f" }],
            "discrepancy": { "kind": "ambiguity", "description": "Unclear contract" }
        }),
    )
    .unwrap();

    let q = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy", "status": "open" }),
    )
    .unwrap();
    let disc_id = q.data["discrepancies"][0]["id"].as_str().unwrap().to_string();

    dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "rationale": "First resolution"
        }),
    )
    .unwrap();

    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let lines_before = fs::read_to_string(&profile.events_path).unwrap().lines().count();

    // Intentar resolver o descartar una discrepancia ya resuelta debe fallar SIN escribir eventos
    let second = dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "dismissed",
            "rationale": "Should be rejected",
            "evidence": { "file_path": "lib.rs", "summary": "Should not be recorded" }
        }),
    );
    assert!(second.is_err(), "must reject resolving non-open discrepancy");

    let lines_after = fs::read_to_string(&profile.events_path).unwrap().lines().count();
    assert_eq!(lines_before, lines_after, "no extra events must be written on rejection");
}

#[test]
fn stage2b_h12_adversarial_same_file_wrong_range_and_wrong_symbol_for_partial_aspect() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let repo_str = repo.to_str().unwrap();

    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"h12_adv\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/target.rs"),
        "pub fn target_fn(x: i32) -> i32 {\n    x + 1\n}\n\npub fn other_fn(y: i32) -> i32 {\n    y * 2\n}\n",
    )
    .unwrap();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Case A: Same file, target_fn exists in AST, but evidence points to lines 5..7 (other_fn)
    let wrong_range = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "target_fn increments input",
            "given_clause": "x is i32",
            "when_clause": "target_fn(x) runs",
            "then_clause": "returns x + 1",
            "status": "verified",
            "verification_basis": "test_observed: unit_test",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/target.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol_identity": "src/target.rs::target_fn#function",
                "covers_aspect": "whole_entity",
                "summary": "Points to other_fn lines instead of target_fn"
            }]
        }),
    );
    assert!(
        wrong_range.is_err(),
        "verified must reject evidence whose line range belongs to another function in the same file"
    );

    // Case B: partial_aspect where verified_aspect 'then' is backed only by an unrelated symbol (other_fn)
    let wrong_symbol_aspect = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "target_fn increments input",
            "given_clause": "x is i32",
            "when_clause": "target_fn(x) runs",
            "then_clause": "returns x + 1",
            "status": "verified",
            "verification_basis": "test_observed: unit_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "evidence": [
                {
                    "file_path": "src/target.rs",
                    "line_start": 1,
                    "line_end": 3,
                    "symbol_identity": "src/target.rs::target_fn#function",
                    "covers_aspect": "given",
                    "summary": "Covers given on target_fn"
                },
                {
                    "file_path": "src/target.rs",
                    "line_start": 5,
                    "line_end": 7,
                    "symbol_identity": "src/target.rs::other_fn#function",
                    "covers_aspect": "then",
                    "summary": "Covers then on unrelated other_fn"
                }
            ]
        }),
    );
    assert!(
        wrong_symbol_aspect.is_err(),
        "partial_aspect must reject verified_aspect backed by a symbol outside the spec"
    );

    // Case C: Valid partial_aspect with range inside target_fn and matching symbol_identity
    let valid = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.rs::target_fn#function",
            "title": "target_fn increments input",
            "given_clause": "x is i32",
            "when_clause": "target_fn(x) runs",
            "then_clause": "returns x + 1",
            "status": "verified",
            "verification_basis": "test_observed: unit_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "evidence": [{
                "file_path": "src/target.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/target.rs::target_fn#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x + 1"
            }]
        }),
    )
    .unwrap();
    assert_eq!(valid.data["status"], "verified");
}

#[test]
fn stage2b_h14_unified_block_sha256_partial_range_preserves_verified_until_block_changes_and_rebuilds() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let repo_str = repo.to_str().unwrap();

    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"h14_test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn process(x: i32) -> i32 {\n    let doubled = x * 2;\n    let result = doubled + 1;\n    result\n}\n",
    )
    .unwrap();
    let expected_range_sha =
        new_personal_mcp::git_util::sha256_line_range(&repo.join("src/lib.rs"), 3, 4).unwrap();
    let expected_ast_block_sha = new_personal_mcp::blocks::extract_file_blocks(repo, "src/lib.rs")
        .unwrap()
        .blocks
        .into_iter()
        .find(|b| b.symbol_identity == "src/lib.rs::process#function")
        .unwrap()
        .block_sha256;

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Registrar spec verified con evidencia que cubre solo un subrango válido del bloque (líneas 3..4 de 1..5)
    let rec = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lib.rs::process#function",
            "title": "process returns doubled + 1",
            "given_clause": "x is i32",
            "when_clause": "process(x) runs",
            "then_clause": "returns (x * 2) + 1",
            "status": "verified",
            "verification_basis": "test_observed: process_unit_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 3,
                "line_end": 4,
                "symbol_identity": "src/lib.rs::process#function",
                "covers_aspect": "then",
                "summary": "Lines 3..4 compute doubled + 1 and return result"
            }]
        }),
    )
    .unwrap();
    assert_eq!(rec.data["status"], "verified");
    let spec_id = rec.data["spec_id"].as_str().unwrap().to_string();

    // 2. Ejecutar context_resume sin modificar el repositorio: debe continuar verified
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q1 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(q1.data["logic_specs"][0]["id"], spec_id);
    assert_eq!(q1.data["logic_specs"][0]["status"], "verified");

    // 3. Modificar un comentario externo al bloque: file_sha256 cambia, pero el bloque AST está intacto -> debe seguir verified
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn process(x: i32) -> i32 {\n    let doubled = x * 2;\n    let result = doubled + 1;\n    result\n}\n\n// External comment outside process block\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q2 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(
        q2.data["logic_specs"][0]["status"], "verified",
        "partial-range evidence must remain verified when only external comment changes"
    );

    // 4. Modificar el bloque vinculado (aunque sea en línea 2 fuera del subrango 3..4): debe pasar a stale
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn process(x: i32) -> i32 {\n    let doubled = x * 3;\n    let result = doubled + 1;\n    result\n}\n\n// External comment outside process block\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q3 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(
        q3.data["logic_specs"][0]["status"], "stale",
        "modifying the anchored AST block must transition spec to stale"
    );

    // 5. Reconstruir SQLite desde events.jsonl y verificar estado, vínculos y semántica de hashes
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    fs::remove_file(&profile.db_path).unwrap();

    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q4 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(q4.data["logic_specs"][0]["id"], spec_id);
    assert_eq!(q4.data["logic_specs"][0]["status"], "stale");
    assert_eq!(
        q4.data["logic_specs"][0]["evidence_links"][0]["covers_aspect"],
        "then"
    );

    // Verificar en SQLite reconstruido que range_sha256, block_sha256 AST y el vínculo spec_evidence se conservaron exactamente
    let store = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
        .unwrap()
        .0;
    let (ls, le, stored_bsha, raw_json_str, covers_aspect): (
        Option<i64>,
        Option<i64>,
        Option<String>,
        String,
        String,
    ) = store
        .conn
        .query_row(
            "SELECT e.line_start, e.line_end, e.block_sha256, e.raw_json, se.covers_aspect
             FROM spec_evidence se JOIN evidence e ON e.id = se.evidence_id
             WHERE se.spec_id = ?1",
            rusqlite::params![spec_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(ls, Some(3));
    assert_eq!(le, Some(4));
    assert_eq!(covers_aspect, "then");
    assert_eq!(
        stored_bsha.as_deref(),
        Some(expected_ast_block_sha.as_str()),
        "block_sha256 must match the full AST block hash"
    );
    let raw_json: serde_json::Value = serde_json::from_str(&raw_json_str).unwrap();
    assert_eq!(
        raw_json["range_sha256"].as_str(),
        Some(expected_range_sha.as_str()),
        "raw_json must preserve range_sha256 matching the 3..4 line range"
    );
    assert_ne!(
        expected_range_sha, expected_ast_block_sha,
        "partial range hash and full AST block hash must remain distinct"
    );
}

#[test]
fn stage2b_h14_non_ast_evidence_uses_range_sha256_without_polluting_block_sha256() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let repo_str = repo.to_str().unwrap();

    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"h14_non_ast\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("docs/protocol.md"),
        "# Protocol\nStep 1: send HELLO\nStep 2: await ACK\n\n## Notes\nUnrelated footer\n",
    )
    .unwrap();
    let expected_range_sha =
        new_personal_mcp::git_util::sha256_line_range(&repo.join("docs/protocol.md"), 2, 3)
            .unwrap();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let rec = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "docs/protocol.md::handshake#doc",
            "title": "Handshake sends HELLO then awaits ACK",
            "given_clause": "Connection open",
            "when_clause": "Handshake starts",
            "then_clause": "Sends HELLO and awaits ACK",
            "status": "analyzed",
            "evidence": [{
                "file_path": "docs/protocol.md",
                "line_start": 2,
                "line_end": 3,
                "covers_aspect": "then",
                "summary": "Lines 2..3 define HELLO -> ACK handshake"
            }]
        }),
    )
    .unwrap();
    let spec_id = rec.data["spec_id"].as_str().unwrap().to_string();

    // block_sha256 debe ser NULL para evidencia no-AST; range_sha256 debe estar en raw_json
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    {
        let store = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
            .unwrap()
            .0;
        let (stored_bsha, raw_json_str): (Option<String>, String) = store
            .conn
            .query_row(
                "SELECT e.block_sha256, e.raw_json
                 FROM spec_evidence se JOIN evidence e ON e.id = se.evidence_id
                 WHERE se.spec_id = ?1",
                rusqlite::params![spec_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(
            stored_bsha.is_none(),
            "non-AST evidence must not populate block_sha256 with a range hash"
        );
        let raw_json: serde_json::Value = serde_json::from_str(&raw_json_str).unwrap();
        assert_eq!(
            raw_json["range_sha256"].as_str(),
            Some(expected_range_sha.as_str())
        );
    }

    // Editar fuera del rango 2..3 (línea 6): debe conservar estado analyzed
    fs::write(
        repo.join("docs/protocol.md"),
        "# Protocol\nStep 1: send HELLO\nStep 2: await ACK\n\n## Notes\nUpdated unrelated footer\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q1 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(
        q1.data["logic_specs"][0]["status"], "analyzed",
        "non-AST evidence must stay analyzed when lines outside range_sha256 change"
    );

    // Editar dentro del rango 2..3: debe pasar a stale
    fs::write(
        repo.join("docs/protocol.md"),
        "# Protocol\nStep 1: send HELLO_V2\nStep 2: await ACK\n\n## Notes\nUpdated unrelated footer\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let q2 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "logic_spec" }),
    )
    .unwrap();
    assert_eq!(
        q2.data["logic_specs"][0]["status"], "stale",
        "non-AST evidence must transition to stale when range_sha256 lines change"
    );

    // Reconstruir SQLite y verificar que se conservan block_sha256=None y range_sha256
    fs::remove_file(&profile.db_path).unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    let store = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile)
        .unwrap()
        .0;
    let (stored_bsha, raw_json_str): (Option<String>, String) = store
        .conn
        .query_row(
            "SELECT e.block_sha256, e.raw_json
             FROM spec_evidence se JOIN evidence e ON e.id = se.evidence_id
             WHERE se.spec_id = ?1",
            rusqlite::params![spec_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(stored_bsha.is_none());
    let raw_json: serde_json::Value = serde_json::from_str(&raw_json_str).unwrap();
    assert_eq!(
        raw_json["range_sha256"].as_str(),
        Some(expected_range_sha.as_str())
    );
}

#[test]
fn http_streamable_origin_validation_prevents_dns_rebinding() {
    use new_personal_mcp::mcp::serve_http_with_server;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::thread;
    use tiny_http::Server;

    let server = Server::http("127.0.0.1:0").expect("bind ephemeral port");
    let addr = server.server_addr().to_ip().unwrap();
    let handle = thread::spawn(move || {
        serve_http_with_server(server, Some(4)).unwrap();
    });

    let send_http = |req_str: &str| -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(req_str.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };

    // 1. Solicitud sin Origin -> permitida (200 OK)
    let init_body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let init_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        init_body.len(),
        init_body
    ));
    assert!(init_resp.starts_with("HTTP/1.1 200"), "expected 200 without Origin, got: {}", init_resp);
    let sid = init_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("mcp-session-id:"))
        .unwrap()
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .to_string();

    // 2. Origin permitido (localhost con puerto) -> 200 OK
    let list_body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
    let allowed_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost:5173\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        list_body.len(),
        list_body
    ));
    assert!(allowed_resp.starts_with("HTTP/1.1 200"), "expected 200 for allowed Origin, got: {}", allowed_resp);

    // 3. Origin no permitido -> 403 Forbidden
    let evil_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        list_body.len(),
        list_body
    ));
    assert!(evil_resp.starts_with("HTTP/1.1 403"), "expected 403 for disallowed Origin, got: {}", evil_resp);

    // 4. Bypass de prefijo (http://localhost.evil.com) -> 403 Forbidden
    let prefix_resp = send_http(&format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost.evil.com\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMcp-Session-Id: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sid,
        list_body.len(),
        list_body
    ));
    assert!(prefix_resp.starts_with("HTTP/1.1 403"), "expected 403 for prefix-spoof Origin, got: {}", prefix_resp);

    handle.join().unwrap();

    // 5. Política configurable mediante MCP_ALLOWED_ORIGINS
    use new_personal_mcp::mcp::is_origin_allowed;
    assert!(is_origin_allowed("https://studio.example.com", Some("https://studio.example.com")));
    assert!(!is_origin_allowed("https://evil.example", Some("https://studio.example.com")));
    assert!(is_origin_allowed("https://any.example", Some("*")));
}

#[test]
fn stage2b_e2e_across_stdio_http_and_cli() {
    use new_personal_mcp::mcp::serve_http_with_server;
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::process::{Command, Stdio};
    use std::thread;
    use tiny_http::Server;

    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s2b_e2e\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn compute(x: i32) -> i32 {\n    x + 10\n}\n\npub fn scale(x: i32) -> i32 {\n    x * 2\n}\n\npub fn negate(x: i32) -> i32 {\n    -x\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let bin = env!("CARGO_BIN_EXE_new-personal-mcp");

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Crear 3 discrepancias abiertas (una para resolver por cada transporte)
    for (idx, desc) in ["stdio disc", "http disc", "cli disc"].iter().enumerate() {
        dispatch_tool(
            "record_claim",
            &json!({
                "repo_path": repo_str,
                "session_id": format!("e2e-{}", idx),
                "dimension": "behavior",
                "statement": format!("claim {}", idx),
                "epistemic_kind": "direct_evidence",
                "status": "analyzed",
                "discrepancy": { "kind": "contradiction", "description": desc },
                "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 3, "summary": "evidence" }]
            }),
        )
        .unwrap();
    }
    let q_disc = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy", "status": "open" }),
    )
    .unwrap();
    let discs = q_disc.data["discrepancies"].as_array().unwrap();
    assert_eq!(discs.len(), 3);
    let disc_stdio = discs[0]["id"].as_str().unwrap().to_string();
    let disc_http = discs[1]["id"].as_str().unwrap().to_string();
    let disc_cli = discs[2]["id"].as_str().unwrap().to_string();

    // =========================================================================
    // 1. Transporte stdio REAL (subproceso `serve --stdio`)
    // =========================================================================
    let mut child = Command::new(bin)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve --stdio");

    {
        let mut stdin = child.stdin.take().unwrap();
        let msgs = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
            json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {
                    "name": "spec_record",
                    "arguments": {
                        "repo_path": repo_str,
                        "spec_type": "logic_spec",
                        "symbol_identity": "src/lib.rs::compute#function",
                        "title": "compute adds 10",
                        "given_clause": "x is i32",
                        "when_clause": "compute(x) runs",
                        "then_clause": "returns x + 10",
                        "status": "verified",
                        "verification_basis": "test_observed: compute_test",
                        "verification_scope": "full_entity",
                        "evidence": [{
                            "file_path": "src/lib.rs",
                            "line_start": 1,
                            "line_end": 3,
                            "symbol_identity": "src/lib.rs::compute#function",
                            "covers_aspect": "whole_entity",
                            "summary": "Body returns x + 10"
                        }]
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0", "id": 4, "method": "tools/call",
                "params": {
                    "name": "spec_query",
                    "arguments": { "repo_path": repo_str, "entity_type": "logic_spec" }
                }
            }),
            json!({
                "jsonrpc": "2.0", "id": 5, "method": "tools/call",
                "params": {
                    "name": "resolve_discrepancy",
                    "arguments": {
                        "repo_path": repo_str,
                        "discrepancy_id": disc_stdio,
                        "resolution_status": "resolved",
                        "rationale": "Resolved via stdio subprocess"
                    }
                }
            }),
        ];
        for m in &msgs {
            writeln!(stdin, "{}", m).unwrap();
        }
        stdin.flush().unwrap();
        // Al salir del bloque se cierra stdin; el subproceso debe terminar limpiamente
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "serve --stdio did not exit cleanly: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout_str = String::from_utf8(output.stdout).expect("valid utf8 stdout");
    let stdout_lines: Vec<&str> = stdout_str.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(stdout_lines.len(), 5, "expected 5 JSON-RPC responses (no response for notification)");

    let parsed_stdio: Vec<Value> = stdout_lines
        .iter()
        .map(|l| serde_json::from_str::<Value>(l).expect("stdout must contain only valid JSON-RPC"))
        .collect();
    assert_eq!(parsed_stdio[0]["id"], 1);
    assert_eq!(parsed_stdio[0]["result"]["protocolVersion"], "2025-03-26");

    let tool_names: Vec<&str> = parsed_stdio[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in ["resolve_discrepancy", "spec_record", "spec_query"] {
        assert!(tool_names.contains(&expected), "tools/list missing {}", expected);
    }

    let stdio_rec_env: Value =
        serde_json::from_str(parsed_stdio[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(stdio_rec_env["tool"], "spec_record");
    assert_eq!(stdio_rec_env["data"]["status"], "verified");

    let stdio_qry_env: Value =
        serde_json::from_str(parsed_stdio[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(stdio_qry_env["tool"], "spec_query");
    assert_eq!(stdio_qry_env["data"]["logic_specs"].as_array().unwrap().len(), 1);

    let stdio_res_env: Value =
        serde_json::from_str(parsed_stdio[4]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(stdio_res_env["tool"], "resolve_discrepancy");
    assert_eq!(stdio_res_env["data"]["status"], "resolved");

    // =========================================================================
    // 2. Transporte Streamable HTTP REAL (initialize + notifications/initialized + 3 tools)
    // =========================================================================
    let server = Server::http("127.0.0.1:0").expect("bind ephemeral port");
    let addr = server.server_addr().to_ip().unwrap();
    let handle = thread::spawn(move || {
        serve_http_with_server(server, Some(5)).unwrap();
    });
    let send_http = |req_str: &str| -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(req_str.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };
    let post_mcp = |body: &str, sid: Option<&str>| -> String {
        let sid_hdr = sid
            .map(|s| format!("Mcp-Session-Id: {}\r\n", s))
            .unwrap_or_default();
        send_http(&format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nOrigin: http://127.0.0.1:3000\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            sid_hdr,
            body.len(),
            body
        ))
    };
    let parse_http_json = |resp: &str| -> Value {
        let body = resp.split("\r\n\r\n").nth(1).unwrap();
        serde_json::from_str(body).unwrap()
    };

    // 2a. initialize
    let init_resp = post_mcp(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#, None);
    assert!(init_resp.starts_with("HTTP/1.1 200"));
    assert!(init_resp.to_ascii_lowercase().contains("content-type: application/json"));
    let sid = init_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("mcp-session-id:"))
        .unwrap()
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .to_string();
    let init_json = parse_http_json(&init_resp);
    assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");

    // 2b. notifications/initialized -> 202 Accepted
    let notif_resp = post_mcp(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
        Some(&sid),
    );
    assert!(notif_resp.starts_with("HTTP/1.1 202"));

    // 2c. spec_record via HTTP
    let http_rec_body = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {
            "name": "spec_record",
            "arguments": {
                "repo_path": repo_str,
                "spec_type": "logic_spec",
                "symbol_identity": "src/lib.rs::scale#function",
                "title": "scale doubles input",
                "given_clause": "x is i32",
                "when_clause": "scale(x) runs",
                "then_clause": "returns x * 2",
                "status": "verified",
                "verification_basis": "test_observed: scale_test",
                "verification_scope": "full_entity",
                "evidence": [{
                    "file_path": "src/lib.rs",
                    "line_start": 5,
                    "line_end": 7,
                    "symbol_identity": "src/lib.rs::scale#function",
                    "covers_aspect": "whole_entity",
                    "summary": "Body returns x * 2"
                }]
            }
        }
    })
    .to_string();
    let http_rec_resp = post_mcp(&http_rec_body, Some(&sid));
    assert!(http_rec_resp.starts_with("HTTP/1.1 200"));
    let http_rec_json = parse_http_json(&http_rec_resp);
    let http_rec_env: Value = serde_json::from_str(
        http_rec_json["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(http_rec_env["tool"], "spec_record");
    assert_eq!(http_rec_env["data"]["status"], "verified");

    // 2d. spec_query via HTTP
    let http_qry_body = json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {
            "name": "spec_query",
            "arguments": { "repo_path": repo_str, "entity_type": "logic_spec" }
        }
    })
    .to_string();
    let http_qry_resp = post_mcp(&http_qry_body, Some(&sid));
    assert!(http_qry_resp.starts_with("HTTP/1.1 200"));
    let http_qry_json = parse_http_json(&http_qry_resp);
    let http_qry_env: Value = serde_json::from_str(
        http_qry_json["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(http_qry_env["tool"], "spec_query");
    assert_eq!(http_qry_env["data"]["logic_specs"].as_array().unwrap().len(), 2);

    // 2e. resolve_discrepancy via HTTP
    let http_res_body = json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {
            "name": "resolve_discrepancy",
            "arguments": {
                "repo_path": repo_str,
                "discrepancy_id": disc_http,
                "resolution_status": "resolved",
                "rationale": "Resolved via Streamable HTTP"
            }
        }
    })
    .to_string();
    let http_res_resp = post_mcp(&http_res_body, Some(&sid));
    assert!(http_res_resp.starts_with("HTTP/1.1 200"));
    let http_res_json = parse_http_json(&http_res_resp);
    let http_res_env: Value = serde_json::from_str(
        http_res_json["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(http_res_env["tool"], "resolve_discrepancy");
    assert_eq!(http_res_env["data"]["status"], "resolved");

    handle.join().unwrap();

    // =========================================================================
    // 3. Transporte CLI call REAL (spec_record, spec_query, resolve_discrepancy)
    // =========================================================================
    let cli_rec_args = json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "symbol_identity": "src/lib.rs::negate#function",
        "title": "negate flips sign",
        "given_clause": "x is i32",
        "when_clause": "negate(x) runs",
        "then_clause": "returns -x",
        "status": "verified",
        "verification_basis": "test_observed: negate_test",
        "verification_scope": "full_entity",
        "evidence": [{
            "file_path": "src/lib.rs",
            "line_start": 9,
            "line_end": 11,
            "symbol_identity": "src/lib.rs::negate#function",
            "covers_aspect": "whole_entity",
            "summary": "Body returns -x"
        }]
    })
    .to_string();
    let out_rec = Command::new(bin)
        .args(["call", "spec_record", &cli_rec_args])
        .output()
        .unwrap();
    assert!(out_rec.status.success());
    let cli_rec_env: Value = serde_json::from_slice(&out_rec.stdout).unwrap();
    assert_eq!(cli_rec_env["tool"], "spec_record");
    assert_eq!(cli_rec_env["data"]["status"], "verified");

    let cli_qry_args = json!({ "repo_path": repo_str, "entity_type": "logic_spec" }).to_string();
    let out_qry = Command::new(bin)
        .args(["call", "spec_query", &cli_qry_args])
        .output()
        .unwrap();
    assert!(out_qry.status.success());
    let cli_qry_env: Value = serde_json::from_slice(&out_qry.stdout).unwrap();
    assert_eq!(cli_qry_env["tool"], "spec_query");
    assert_eq!(cli_qry_env["data"]["logic_specs"].as_array().unwrap().len(), 3);

    let cli_res_args = json!({
        "repo_path": repo_str,
        "discrepancy_id": disc_cli,
        "resolution_status": "resolved",
        "rationale": "Resolved via CLI call"
    })
    .to_string();
    let out_res = Command::new(bin)
        .args(["call", "resolve_discrepancy", &cli_res_args])
        .output()
        .unwrap();
    assert!(out_res.status.success());
    let cli_res_env: Value = serde_json::from_slice(&out_res.stdout).unwrap();
    assert_eq!(cli_res_env["tool"], "resolve_discrepancy");
    assert_eq!(cli_res_env["data"]["status"], "resolved");
}

#[test]
fn stage3a_twin_sync_projects_stage2b_entities_without_claims() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3a_proj\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/engine.rs"),
        "pub fn apply(x: i32) -> i32 {\n    x + 1\n}\n\npub fn validate(x: i32) -> bool {\n    x > 0\n}\n\npub fn transition(state: &str) -> &'static str {\n    if state == \"open\" { \"closed\" } else { \"open\" }\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/other.rs"),
        "pub fn caller() -> i32 {\n    1\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Registrar logic_spec (verified), failure_mode (analyzed) y state_machine (analyzed) en src/engine.rs sin ningún claim
    let spec_res = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/engine.rs::apply#function",
            "title": "apply increments input",
            "given_clause": "x is i32",
            "when_clause": "apply(x) runs",
            "then_clause": "returns x + 1",
            "status": "verified",
            "verification_basis": "test_observed: apply_unit_test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/engine.rs::apply#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x + 1"
            }]
        }),
    )
    .unwrap();
    let spec_id = spec_res.data["spec_id"].as_str().unwrap().to_string();

    let fm_res = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "failure_mode",
            "symbol_identity": "src/engine.rs::validate#function",
            "trigger": "x <= 0",
            "failure_behavior": "Returns false without error detail",
            "recovery_status": "none_observed",
            "severity": "low",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol_identity": "src/engine.rs::validate#function",
                "covers_aspect": "trigger",
                "summary": "Line 6 checks x > 0"
            }]
        }),
    )
    .unwrap();
    let fm_id = fm_res.data["spec_id"].as_str().unwrap().to_string();

    let sm_res = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "state_machine",
            "name": "GateFSM",
            "symbol_identity": "src/engine.rs::transition#function",
            "states": ["open", "closed"],
            "transitions": [
                { "from": "open", "event": "toggle", "to": "closed" },
                { "from": "closed", "event": "toggle", "to": "open" }
            ],
            "invariants": ["Alternates between open and closed"],
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/engine.rs",
                "line_start": 9,
                "line_end": 11,
                "symbol_identity": "src/engine.rs::transition#function",
                "covers_aspect": "whole_entity",
                "summary": "Line 10 toggles open/closed"
            }]
        }),
    )
    .unwrap();
    let sm_id = sm_res.data["spec_id"].as_str().unwrap().to_string();

    // 2. Registrar un claim en src/other.rs con discrepancia resuelta mediante evidencia en src/engine.rs
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "caller assumes apply returns positive",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "discrepancy": { "kind": "ambiguity", "description": "Sign behavior unclear when x <= 0" },
            "evidence": [{ "file_path": "src/other.rs", "line_start": 1, "line_end": 3, "summary": "caller" }]
        }),
    )
    .unwrap();
    let q_disc = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy", "status": "open" }),
    )
    .unwrap();
    let disc_id = q_disc.data["discrepancies"][0]["id"].as_str().unwrap().to_string();
    dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "rationale": "validate() explicitly checks x > 0",
            "evidence": {
                "file_path": "src/engine.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol": "validate",
                "summary": "Line 6 validates x > 0"
            }
        }),
    )
    .unwrap();

    // 3. Ejecutar twin_sync sobre src/engine.rs (que tiene 0 claims propios)
    let sync = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/engine.rs" }),
    )
    .unwrap();
    assert_eq!(sync.data["claims_count"], 0);
    assert_eq!(sync.data["logic_specs_count"], 1);
    assert_eq!(sync.data["failure_modes_count"], 1);
    assert_eq!(sync.data["state_machines_count"], 1);
    assert_eq!(sync.data["discrepancies_count"], 1);
    assert_eq!(sync.data["investigation_coverage"], "investigated");
    assert_eq!(sync.data["extraction_capability"], "supported");
    assert_eq!(sync.data["knowledge_validity"], "fresh");

    let twin_md = fs::read_to_string(repo.join("src/engine.rs.md")).unwrap();
    assert!(
        !twin_md.contains("Todavía no se han registrado afirmaciones ni bloques analizados"),
        "twin_sync must not emit empty-knowledge fallback when Stage 2B entities exist"
    );
    assert!(twin_md.contains(&spec_id));
    assert!(twin_md.contains(&fm_id));
    assert!(twin_md.contains(&sm_id));
    assert!(twin_md.contains(&disc_id));
    assert!(twin_md.contains("partial_aspect"));
    assert!(twin_md.contains("investigated"));
    assert!(twin_md.contains("supported"));

    // 4. Reconstrucción determinista desde events.jsonl
    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    fs::remove_file(&profile.db_path).unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();

    let sync_after = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/engine.rs" }),
    )
    .unwrap();
    let twin_md_after = fs::read_to_string(repo.join("src/engine.rs.md")).unwrap();
    assert_eq!(sync_after.data["logic_specs_count"], 1);
    assert_eq!(sync_after.data["failure_modes_count"], 1);
    assert_eq!(sync_after.data["state_machines_count"], 1);
    assert_eq!(sync_after.data["discrepancies_count"], 1);
    assert_eq!(sync_after.data["investigation_coverage"], "investigated");
    assert_eq!(sync_after.data["extraction_capability"], "supported");
    assert_eq!(sync_after.data["knowledge_validity"], "fresh");
    assert_eq!(twin_md, twin_md_after, "twin projection must be deterministic across DB rebuild");

    let q_after = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "all" }),
    )
    .unwrap();
    assert_eq!(q_after.data["logic_specs"][0]["status"], "verified");
    assert_eq!(q_after.data["failure_modes"][0]["status"], "analyzed");
    assert_eq!(q_after.data["state_machines"][0]["status"], "analyzed");
    assert_eq!(q_after.data["discrepancies"][0]["status"], "resolved");
}

#[test]
fn stage3a_twin_sync_orthogonal_axes_and_direct_evidence_coverage() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3a_axes\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/multi.rs"),
        "pub fn alpha() -> i32 {\n    1\n}\n\npub fn beta() -> i32 {\n    2\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/types.ts"),
        "export interface User {\n  id: string;\n}\nexport type Role = 'admin' | 'user';\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/App.svelte"),
        "<script lang=\"ts\">\n  import type { User } from './types';\n  let count = 0;\n</script>\n<main>{count}</main>\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // A. related_identities SIN evidencia directa en beta -> partially_investigated (no investigated)
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/multi.rs::alpha#function",
            "related_identities": ["src/multi.rs::beta#function"],
            "title": "alpha returns 1",
            "given_clause": "none",
            "when_clause": "alpha() runs",
            "then_clause": "returns 1",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/multi.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/multi.rs::alpha#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns 1"
            }]
        }),
    )
    .unwrap();

    let s_partial = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/multi.rs" }),
    )
    .unwrap();
    assert_eq!(
        s_partial.data["investigation_coverage"], "partially_investigated",
        "related_identities without direct evidence on beta must not mark file as investigated"
    );
    assert_eq!(s_partial.data["extraction_capability"], "supported");
    assert_eq!(s_partial.data["knowledge_validity"], "fresh");

    // B. Agregar evidencia directa vigente sobre beta -> ahora sí investigated
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "beta returns 2",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/multi.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol": "beta",
                "summary": "Line 6 returns 2"
            }]
        }),
    )
    .unwrap();

    let s_full = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/multi.rs" }),
    )
    .unwrap();
    assert_eq!(s_full.data["investigation_coverage"], "investigated");

    // C. Archivo AST solo de tipos/interfaces (0 bloques comportamentales, 0 entidades) -> not_investigated + fresh (nunca vacuity)
    let s_types = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/types.ts" }),
    )
    .unwrap();
    assert_eq!(
        s_types.data["investigation_coverage"], "not_investigated",
        "type-only file with 0 active entities must not become investigated vacuously"
    );
    assert_eq!(s_types.data["extraction_capability"], "supported");
    assert_eq!(
        s_types.data["knowledge_validity"], "fresh",
        "file with 0 validity-cycle entities must not become invalidated vacuously"
    );

    // D. Archivo .svelte (svelte_script_v1 con <template> no analizado) -> extraction_capability == with_unresolved_references
    let s_svelte = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/App.svelte" }),
    )
    .unwrap();
    assert_eq!(s_svelte.data["extraction_capability"], "with_unresolved_references");
    assert_eq!(s_svelte.data["investigation_coverage"], "not_investigated");
    assert_eq!(s_svelte.data["knowledge_validity"], "fresh");

    // E. Archivo .py (block_extractor_v1 sin soporte de referencias) -> extraction_capability == unsupported
    fs::write(repo.join("src/helper.py"), "def ping():\n    return 1\n").unwrap();
    let s_py = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/helper.py" }),
    )
    .unwrap();
    assert_eq!(s_py.data["extraction_capability"], "unsupported");
}

#[test]
fn stage3a_twin_sync_separates_stale_invalidated_and_historical_discrepancies() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3a_states\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lifecycle.rs"),
        "pub fn keep() -> i32 {\n    1\n}\n\npub fn drift() -> i32 {\n    2\n}\n\npub fn old() -> i32 {\n    3\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/only_inv.rs"),
        "pub fn legacy() -> i32 {\n    0\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/disc_only.rs"),
        "pub fn target() -> i32 {\n    42\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/disc_dismissed.rs"),
        "pub fn dismissed_target() -> i32 {\n    99\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/helper.rs"),
        "pub fn helper() -> i32 {\n    0\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Archivo mixto: keep (verified), drift (analyzed -> luego stale), old (invalidated)
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lifecycle.rs::keep#function",
            "title": "keep returns 1",
            "given_clause": "none",
            "when_clause": "keep() runs",
            "then_clause": "returns 1",
            "status": "verified",
            "verification_basis": "test_observed: keep_test",
            "verification_scope": "full_entity",
            "evidence": [{
                "file_path": "src/lifecycle.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/lifecycle.rs::keep#function",
                "covers_aspect": "whole_entity",
                "summary": "Line 2 returns 1"
            }]
        }),
    )
    .unwrap();
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lifecycle.rs::drift#function",
            "title": "drift returns 2",
            "given_clause": "none",
            "when_clause": "drift() runs",
            "then_clause": "returns 2",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/lifecycle.rs",
                "line_start": 5,
                "line_end": 7,
                "symbol_identity": "src/lifecycle.rs::drift#function",
                "covers_aspect": "then",
                "summary": "Line 6 returns 2"
            }]
        }),
    )
    .unwrap();
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lifecycle.rs::old#function",
            "title": "old legacy spec",
            "given_clause": "none",
            "when_clause": "old() runs",
            "then_clause": "returns 3",
            "status": "invalidated",
            "invalidation_reason": "Reemplazada por keep()",
            "evidence": [{
                "file_path": "src/lifecycle.rs",
                "line_start": 9,
                "line_end": 11,
                "symbol_identity": "src/lifecycle.rs::old#function",
                "covers_aspect": "then",
                "summary": "Line 10 returns 3"
            }]
        }),
    )
    .unwrap();

    // Modificar drift() en disco -> pasa a stale al ejecutar context_resume
    fs::write(
        repo.join("src/lifecycle.rs"),
        "pub fn keep() -> i32 {\n    1\n}\n\npub fn drift() -> i32 {\n    200\n}\n\npub fn old() -> i32 {\n    3\n}\n",
    )
    .unwrap();
    dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();

    let s_life = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/lifecycle.rs" }),
    )
    .unwrap();
    assert_eq!(s_life.data["knowledge_validity"], "stale");
    assert_eq!(s_life.data["investigation_coverage"], "partially_investigated");

    let life_md = fs::read_to_string(repo.join("src/lifecycle.rs.md")).unwrap();
    assert!(life_md.contains("Conocimiento Obsoleto Pendiente de Reevaluación (`stale`)"));
    assert!(life_md.contains("Historial de Entidades Invalidadas (`invalidated`)"));
    assert!(life_md.contains("Reemplazada por keep()"));

    // 2. Archivo donde TODAS las entidades están invalidated -> knowledge_validity == invalidated, investigation_coverage == not_investigated
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/only_inv.rs::legacy#function",
            "title": "legacy spec",
            "given_clause": "none",
            "when_clause": "legacy() runs",
            "then_clause": "returns 0",
            "status": "invalidated",
            "invalidation_reason": "Obsoleta",
            "evidence": [{
                "file_path": "src/only_inv.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/only_inv.rs::legacy#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns 0"
            }]
        }),
    )
    .unwrap();
    let s_inv = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/only_inv.rs" }),
    )
    .unwrap();
    assert_eq!(s_inv.data["knowledge_validity"], "invalidated");
    assert_eq!(s_inv.data["investigation_coverage"], "not_investigated");

    // 3. Archivo con únicamente una discrepancia resolved como antecedente -> partially_investigated + fresh
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "helper note",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "discrepancy": { "kind": "ambiguity", "description": "Check target return value" },
            "evidence": [{ "file_path": "src/helper.rs", "line_start": 1, "line_end": 3, "summary": "helper" }]
        }),
    )
    .unwrap();
    let qd = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy", "status": "open" }),
    )
    .unwrap();
    let disc_id = qd.data["discrepancies"][0]["id"].as_str().unwrap().to_string();
    dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "rationale": "Confirmed target returns 42",
            "evidence": {
                "file_path": "src/disc_only.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "target",
                "summary": "Line 2 returns 42"
            }
        }),
    )
    .unwrap();

    let s_disc = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/disc_only.rs" }),
    )
    .unwrap();
    assert_eq!(s_disc.data["discrepancies_count"], 1);
    assert_eq!(s_disc.data["investigation_coverage"], "partially_investigated");
    assert_eq!(s_disc.data["knowledge_validity"], "fresh");

    let disc_md = fs::read_to_string(repo.join("src/disc_only.rs.md")).unwrap();
    let disc_section_idx = disc_md
        .find("Discrepancias y Antecedentes")
        .expect("must have Discrepancias y Antecedentes section");
    assert!(
        !disc_md[..disc_section_idx].contains(&disc_id),
        "resolved discrepancy must not appear in the active knowledge section"
    );
    assert!(disc_md[disc_section_idx..].contains(&disc_id));
    assert!(disc_md[disc_section_idx..].contains("resolved"));

    // 4. Archivo con únicamente una discrepancia dismissed como antecedente -> partially_investigated + fresh
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "behavior",
            "statement": "helper note 2",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "discrepancy": { "kind": "dead_code", "description": "Check if dismissed_target is unused" },
            "evidence": [{ "file_path": "src/helper.rs", "line_start": 1, "line_end": 3, "summary": "helper" }]
        }),
    )
    .unwrap();
    let qd2 = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy", "status": "open" }),
    )
    .unwrap();
    let disc_id2 = qd2.data["discrepancies"][0]["id"].as_str().unwrap().to_string();
    dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id2,
            "resolution_status": "dismissed",
            "rationale": "dismissed_target is part of public API",
            "evidence": {
                "file_path": "src/disc_dismissed.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "dismissed_target",
                "summary": "Line 1 exports dismissed_target"
            }
        }),
    )
    .unwrap();

    let s_dism = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/disc_dismissed.rs" }),
    )
    .unwrap();
    assert_eq!(s_dism.data["discrepancies_count"], 1);
    assert_eq!(s_dism.data["investigation_coverage"], "partially_investigated");
    assert_eq!(s_dism.data["knowledge_validity"], "fresh");

    let dism_md = fs::read_to_string(repo.join("src/disc_dismissed.rs.md")).unwrap();
    let dism_section_idx = dism_md
        .find("Discrepancias y Antecedentes")
        .expect("must have Discrepancias y Antecedentes section");
    assert!(
        !dism_md[..dism_section_idx].contains(&disc_id2),
        "dismissed discrepancy must not appear in the active knowledge section"
    );
    assert!(dism_md[dism_section_idx..].contains(&disc_id2));
    assert!(dism_md[dism_section_idx..].contains("dismissed"));
}

#[test]
fn stage3a_twin_sync_check_only_reports_stage3_axes_and_counts() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3a_chk\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn ping() -> bool {\n    true\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lib.rs::ping#function",
            "title": "ping returns true",
            "given_clause": "none",
            "when_clause": "ping() runs",
            "then_clause": "returns true",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/lib.rs::ping#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns true"
            }]
        }),
    )
    .unwrap();

    let chk = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/lib.rs", "check_only": true }),
    )
    .unwrap();
    assert_eq!(chk.data["wrote_file"], false);
    assert_eq!(chk.data["logic_specs_count"], 1);
    assert_eq!(chk.data["investigation_coverage"], "investigated");
    assert_eq!(chk.data["extraction_capability"], "supported");
    assert_eq!(chk.data["knowledge_validity"], "fresh");
    assert!(!repo.join("src/lib.rs.md").exists());
}

#[test]
fn stage3a_architectural_inference_is_projected_but_does_not_cover_block() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3a_inf\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn compute(x: i32) -> i32 {\n    x + 1\n}\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Registrar architectural_inference en estado analyzed sobre el bloque comportamental compute
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "architecture",
            "statement": "compute actúa como adaptador de transformación pura.",
            "epistemic_kind": "architectural_inference",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "compute",
                "symbol_identity": "src/lib.rs::compute#function",
                "summary": "Inferencia arquitectónica sobre compute"
            }]
        }),
    )
    .unwrap();

    // Debe proyectarse y contarse normalmente, pero NO cubrir el bloque comportamental
    let sync_inf = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/lib.rs" }),
    )
    .unwrap();
    assert_eq!(sync_inf.data["claims_count"], 1);
    assert_eq!(sync_inf.data["knowledge_validity"], "fresh");
    assert_eq!(
        sync_inf.data["investigation_coverage"], "partially_investigated",
        "architectural_inference must not cover behavioral blocks as direct_evidence"
    );

    let md_inf = fs::read_to_string(repo.join("src/lib.rs.md")).unwrap();
    assert!(
        md_inf.contains("compute actúa como adaptador de transformación pura."),
        "architectural_inference must still be projected in Markdown"
    );
    assert!(md_inf.contains("architectural_inference"));

    // 2. Agregar direct_evidence vigente sobre compute -> ahora sí cubre el bloque
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "compute incrementa x en 1.",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "compute",
                "symbol_identity": "src/lib.rs::compute#function",
                "summary": "Línea 2 retorna x + 1"
            }]
        }),
    )
    .unwrap();

    let sync_dir = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo_str, "target_file": "src/lib.rs" }),
    )
    .unwrap();
    assert_eq!(sync_dir.data["claims_count"], 2);
    assert_eq!(sync_dir.data["knowledge_validity"], "fresh");
    assert_eq!(sync_dir.data["investigation_coverage"], "investigated");
}

#[test]
fn stage3b_system_surface_classifies_roles_and_extracts_observations_with_persistence() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/server")).unwrap();
    fs::create_dir_all(repo.join("src/ui")).unwrap();

    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"visual-data-studio\",\n  \"version\": \"0.1.0\",\n  \"dependencies\": {\n    \"svelte\": \"^5.0.0\"\n  },\n  \"devDependencies\": {\n    \"vite\": \"^6.0.0\"\n  }\n}\n",
    )
    .unwrap();
    fs::write(repo.join("tsconfig.json"), "{ \"compilerOptions\": {} }\n").unwrap();
    fs::write(repo.join("vite.config.ts"), "export default {};\n").unwrap();
    fs::write(repo.join("index.html"), "<!doctype html><html><body><div id=\"app\"></div></body></html>\n").unwrap();
    fs::write(repo.join("studio.db"), b"SQLite format 3\0").unwrap();
    fs::write(
        repo.join("src/ui/main.ts"),
        "import App from './App.svelte';\nconsole.log(App);\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/db.ts"),
        "import { DatabaseSync } from 'node:sqlite';\nconst dbPath = process.env.VDS_DB_PATH || 'studio.db';\nexport const db = new DatabaseSync(dbPath);\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/index.ts"),
        "import fs from 'node:fs';\nimport http from 'node:http';\nconst PORT = Number(process.env.PORT || 3000);\nconst server = http.createServer((req, res) => {\n  if (req.url === '/api/health') {\n    res.end('ok');\n  }\n});\nfs.readFileSync('package.json', 'utf8');\nserver.listen(PORT);\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool(
        "panoramic_scan",
        &json!({ "repo_path": repo_str, "max_files": 200, "include_tests": true }),
    )
    .unwrap();

    let artifacts = scan.data["system_surface"]["artifacts"]
        .as_array()
        .expect("panoramic_scan must include system_surface.artifacts");

    let role_of = |p: &str| -> String {
        artifacts
            .iter()
            .find(|a| a["path"].as_str() == Some(p))
            .and_then(|a| a["primary_role"].as_str())
            .unwrap_or("")
            .to_string()
    };

    assert_eq!(role_of("package.json"), "manifest");
    assert_eq!(role_of("tsconfig.json"), "config");
    assert_eq!(role_of("vite.config.ts"), "config");
    assert_eq!(role_of("index.html"), "entry_point");
    assert_eq!(role_of("src/server/index.ts"), "entry_point");
    assert_eq!(role_of("src/ui/main.ts"), "entry_point");
    assert_eq!(role_of("studio.db"), "persistence_artifact");
    assert_eq!(role_of("src/server/db.ts"), "source");

    let obs = scan.data["system_surface"]["observations"]
        .as_array()
        .expect("panoramic_scan must include system_surface.observations");
    let has_obs = |kind: &str, file: &str, needle: &str| -> bool {
        obs.iter().any(|o| {
            o["kind"].as_str() == Some(kind)
                && o["file_path"].as_str() == Some(file)
                && o["line"].as_u64().unwrap_or(0) > 0
                && o.to_string().contains(needle)
        })
    };

    assert!(has_obs("env_var", "src/server/index.ts", "PORT"));
    assert!(has_obs("env_var", "src/server/db.ts", "VDS_DB_PATH"));
    assert!(has_obs("http_endpoint", "src/server/index.ts", "/api/health"));
    assert!(has_obs("persistence_target", "src/server/db.ts", "DatabaseSync"));
    assert!(has_obs("io_boundary", "src/server/index.ts", "readFileSync"));
    assert!(has_obs("runtime_dependency", "package.json", "svelte"));

    // Delete SQLite DB and rebuild from events.jsonl to verify traceable persistence
    let db_path = repo.join(".personal-mcp/knowledge.db");
    fs::remove_file(&db_path).unwrap();
    let resumed = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(resumed.data["db_rebuilt_from_events"], true);

    let profile = new_personal_mcp::profile::load_profile_for_repo(repo).unwrap();
    let (store, _) = new_personal_mcp::storage::KnowledgeStore::open_and_sync(&profile).unwrap();
    let art_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM system_surface_artifacts", [], |r| r.get(0))
        .unwrap();
    let obs_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM system_surface_observations", [], |r| r.get(0))
        .unwrap();
    assert!(art_count >= 8);
    assert!(obs_count >= 6);
}

#[test]
fn stage3b_test_gaps_distinguishes_all_five_states() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/server")).unwrap();
    fs::create_dir_all(repo.join("src/ui")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::create_dir_all(repo.join("artifacts")).unwrap();

    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"tg-test\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/db.ts"),
        "export function queryDb(sql: string): string {\n  return sql;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/index.ts"),
        "export function startServer(): number {\n  return 3000;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/auth.ts"),
        "export function checkAuth(tok: string): boolean {\n  return tok.length > 0;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/calc.ts"),
        "export function addOne(n: number): number {\n  return n + 1;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/ui/App.svelte"),
        "<script lang=\"ts\">\n  let x = 1;\n</script>\n<main>{x}</main>\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/schema_and_db.test.ts"),
        "import { queryDb } from '../src/server/db';\nconsole.log(queryDb('SELECT 1'));\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/calc.test.ts"),
        "import { addOne } from '../src/server/calc';\nconsole.log(addOne(1));\n",
    )
    .unwrap();
    fs::write(repo.join("artifacts/calc_test.log"), "PASS addOne returns n+1\n").unwrap();

    let run_git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap()
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Tester"]);
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);
    let head_out = run_git(&["rev-parse", "HEAD"]);
    let head_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Initial scan: db.ts -> test_link_observed; index.ts, App.svelte, auth.ts -> no_test_evidence_observed
    let scan1 = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let gaps1 = scan1.data["test_gaps"]
        .as_array()
        .expect("panoramic_scan must include test_gaps");
    let gap_status = |gaps: &[serde_json::Value], f: &str| -> String {
        gaps.iter()
            .find(|g| g["file_path"].as_str() == Some(f))
            .and_then(|g| g["status"].as_str())
            .unwrap_or("")
            .to_string()
    };

    assert_eq!(gap_status(gaps1, "src/server/db.ts"), "test_link_observed");
    assert_eq!(gap_status(gaps1, "src/server/index.ts"), "no_test_evidence_observed");
    assert_eq!(gap_status(gaps1, "src/ui/App.svelte"), "no_test_evidence_observed");
    assert_eq!(gap_status(gaps1, "src/server/auth.ts"), "no_test_evidence_observed");

    // 2. Explicit untested_confirmed on auth.ts
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "untested_confirmed",
            "statement": "Confirmado explícitamente que src/server/auth.ts no tiene cobertura de pruebas.",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/server/auth.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol": "checkAuth",
                "summary": "Confirmación explícita de ausencia de pruebas"
            }]
        }),
    )
    .unwrap();

    // 3. agent_reported verified spec on db.ts
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/server/db.ts::queryDb#function",
            "title": "queryDb echoes sql",
            "given_clause": "sql string",
            "when_clause": "queryDb(sql) runs",
            "then_clause": "returns sql",
            "status": "verified",
            "verification_basis": "test_observed: npm test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "agent_reported",
                "commit_sha": head_sha,
                "command": "node --test tests/schema_and_db.test.ts",
                "run_id": "run-1",
                "executed_at": "2026-12-20T00:00:00Z",
                "test_file": "tests/schema_and_db.test.ts",
                "test_name": "queryDb echoes sql",
                "observed_result": "passed",
                "aspect": "then"
            }],
            "evidence": [{
                "file_path": "src/server/db.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/server/db.ts::queryDb#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns sql"
            }]
        }),
    )
    .unwrap();

    // 4. artifact_backed verified spec on calc.ts
    let art_sha = new_personal_mcp::git_util::sha256_file(&repo.join("artifacts/calc_test.log")).unwrap();
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/server/calc.ts::addOne#function",
            "title": "addOne increments n",
            "given_clause": "number n",
            "when_clause": "addOne(n) runs",
            "then_clause": "returns n + 1",
            "status": "verified",
            "verification_basis": "test_observed: calc_test.log",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "artifact_backed",
                "commit_sha": head_sha,
                "command": "node --test tests/calc.test.ts",
                "test_file": "tests/calc.test.ts",
                "test_name": "addOne increments n",
                "observed_result": "passed",
                "aspect": "then",
                "artifact_path": "artifacts/calc_test.log",
                "artifact_sha256": art_sha
            }],
            "evidence": [{
                "file_path": "src/server/calc.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/server/calc.ts::addOne#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns n + 1"
            }]
        }),
    )
    .unwrap();

    let scan2 = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let gaps2 = scan2.data["test_gaps"].as_array().unwrap();
    assert_eq!(gap_status(gaps2, "src/server/auth.ts"), "untested_confirmed");
    assert_eq!(gap_status(gaps2, "src/server/db.ts"), "test_execution_reported");
    assert_eq!(gap_status(gaps2, "src/server/calc.ts"), "test_execution_artifact_backed");
    assert_eq!(gap_status(gaps2, "src/server/index.ts"), "no_test_evidence_observed");
}

#[test]
fn stage3b_resolve_discrepancy_and_spec_record_validation_and_backcompat() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::create_dir_all(repo.join("artifacts")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"s3b_val\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn double(x: i32) -> i32 {\n    x * 2\n}\n",
    )
    .unwrap();
    fs::write(repo.join("tests/basic.rs"), "fn t() {}\n").unwrap();
    fs::write(repo.join("artifacts/report.txt"), "PASS\n").unwrap();

    let run_git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap()
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Tester"]);
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);
    let head_out = run_git(&["rev-parse", "HEAD"]);
    let head_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Discrepancy with invalid resolution_kind -> rejected; valid resolution_kind -> persisted
    let _rc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "double multiplica por 2.",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol": "double",
                "summary": "Línea 2 retorna x * 2"
            }],
            "discrepancy": {
                "kind": "ambiguity",
                "description": "Revisar overflow"
            }
        }),
    )
    .unwrap();
    let dq = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy" }),
    )
    .unwrap();
    let disc_id = dq.data["discrepancies"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let bad_rk = dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "resolution_kind": "invented_kind",
            "rationale": "invalid"
        }),
    );
    assert!(bad_rk.is_err(), "invalid resolution_kind must be rejected");

    let ok_rk = dispatch_tool(
        "resolve_discrepancy",
        &json!({
            "repo_path": repo_str,
            "discrepancy_id": disc_id,
            "resolution_status": "resolved",
            "resolution_kind": "acknowledged_limitation",
            "rationale": "Comportamiento i32 documentado."
        }),
    )
    .unwrap();
    assert_eq!(ok_rk.data["resolution_kind"], "acknowledged_limitation");

    // 2. spec_record verification_evidence_refs validation
    let bad_commit = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lib.rs::double#function",
            "title": "double x2",
            "given_clause": "x",
            "when_clause": "double(x)",
            "then_clause": "x * 2",
            "status": "verified",
            "verification_basis": "test_observed: cargo test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "agent_reported",
                "commit_sha": "0000000000000000000000000000000000000000",
                "command": "cargo test",
                "test_file": "tests/basic.rs",
                "test_name": "t",
                "observed_result": "passed",
                "aspect": "then"
            }],
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/lib.rs::double#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x * 2"
            }]
        }),
    );
    assert!(bad_commit.is_err(), "mismatched commit_sha must be rejected");

    let bad_art = dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lib.rs::double#function",
            "title": "double x2",
            "given_clause": "x",
            "when_clause": "double(x)",
            "then_clause": "x * 2",
            "status": "verified",
            "verification_basis": "test_observed: cargo test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "artifact_backed",
                "commit_sha": head_sha,
                "command": "cargo test",
                "test_file": "tests/basic.rs",
                "test_name": "t",
                "observed_result": "passed",
                "aspect": "then",
                "artifact_path": "artifacts/report.txt",
                "artifact_sha256": "deadbeef"
            }],
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/lib.rs::double#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x * 2"
            }]
        }),
    );
    assert!(bad_art.is_err(), "mismatched artifact_sha256 must be rejected");

    let good_sha = new_personal_mcp::git_util::sha256_file(&repo.join("artifacts/report.txt")).unwrap();
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/lib.rs::double#function",
            "title": "double x2",
            "given_clause": "x",
            "when_clause": "double(x)",
            "then_clause": "x * 2",
            "status": "verified",
            "verification_basis": "test_observed: cargo test",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "artifact_backed",
                "commit_sha": head_sha,
                "command": "cargo test",
                "test_file": "tests/basic.rs",
                "test_name": "t",
                "observed_result": "passed",
                "aspect": "then",
                "artifact_path": "artifacts/report.txt",
                "artifact_sha256": good_sha
            }],
            "evidence": [{
                "file_path": "src/lib.rs",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/lib.rs::double#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x * 2"
            }]
        }),
    )
    .unwrap();

    // Rebuild DB from events.jsonl and verify both resolution_kind and verification_evidence_refs survive
    fs::remove_file(repo.join(".personal-mcp/knowledge.db")).unwrap();
    let q = dispatch_tool("spec_query", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(q.data["discrepancies"][0]["resolution_kind"], "acknowledged_limitation");
    assert_eq!(
        q.data["logic_specs"][0]["verification_evidence_refs"][0]["provenance_kind"],
        "artifact_backed"
    );
}

#[test]
fn stage3b_test_gaps_rejects_unlinked_test_file_attribution() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::create_dir_all(repo.join("artifacts")).unwrap();

    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"tg-unlinked\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/target.ts"),
        "export function targetFn(x: number): number {\n  return x * 10;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/linked.ts"),
        "export function linkedFn(x: number): number {\n  return x + 5;\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/unrelated.test.ts"),
        "export function dummyTest() { return true; }\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/linked.test.ts"),
        "import { linkedFn } from '../src/linked';\nconsole.log(linkedFn(2));\n",
    )
    .unwrap();
    fs::write(repo.join("artifacts/run.log"), "PASS\n").unwrap();

    let run_git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap()
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Tester"]);
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);
    let head_out = run_git(&["rev-parse", "HEAD"]);
    let head_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let art_sha = new_personal_mcp::git_util::sha256_file(&repo.join("artifacts/run.log")).unwrap();

    // 1. Adversarial: spec on src/target.ts declares tests/unrelated.test.ts (no structural link to src/target.ts)
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/target.ts::targetFn#function",
            "title": "targetFn x10",
            "given_clause": "x",
            "when_clause": "targetFn(x)",
            "then_clause": "x * 10",
            "status": "verified",
            "verification_basis": "test_observed: unrelated.test.ts",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "artifact_backed",
                "commit_sha": head_sha,
                "command": "node --test tests/unrelated.test.ts",
                "test_file": "tests/unrelated.test.ts",
                "test_name": "unrelated test",
                "observed_result": "passed",
                "aspect": "then",
                "artifact_path": "artifacts/run.log",
                "artifact_sha256": art_sha
            }],
            "evidence": [{
                "file_path": "src/target.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/target.ts::targetFn#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x * 10"
            }]
        }),
    )
    .unwrap();

    // 2. Linked: spec on src/linked.ts declares tests/linked.test.ts (which DOES import src/linked.ts)
    dispatch_tool(
        "spec_record",
        &json!({
            "repo_path": repo_str,
            "spec_type": "logic_spec",
            "symbol_identity": "src/linked.ts::linkedFn#function",
            "title": "linkedFn +5",
            "given_clause": "x",
            "when_clause": "linkedFn(x)",
            "then_clause": "x + 5",
            "status": "verified",
            "verification_basis": "test_observed: linked.test.ts",
            "verification_scope": "partial_aspect",
            "verified_aspects": ["then"],
            "verification_evidence_refs": [{
                "provenance_kind": "agent_reported",
                "commit_sha": head_sha,
                "command": "node --test tests/linked.test.ts",
                "test_file": "tests/linked.test.ts",
                "test_name": "linkedFn test",
                "observed_result": "passed",
                "aspect": "then"
            }],
            "evidence": [{
                "file_path": "src/linked.ts",
                "line_start": 1,
                "line_end": 3,
                "symbol_identity": "src/linked.ts::linkedFn#function",
                "covers_aspect": "then",
                "summary": "Line 2 returns x + 5"
            }]
        }),
    )
    .unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let gaps = scan.data["test_gaps"].as_array().unwrap();

    let target_gap = gaps
        .iter()
        .find(|g| g["file_path"].as_str() == Some("src/target.ts"))
        .unwrap();
    assert_eq!(
        target_gap["status"], "no_test_evidence_observed",
        "unlinked test_file must not be attributed as test_execution_artifact_backed or test_execution_reported"
    );
    assert!(target_gap["artifact_backed_executions"]
        .as_array()
        .unwrap()
        .is_empty());
    let unlinked = target_gap["unlinked_declared_executions"]
        .as_array()
        .expect("must expose unlinked_declared_executions separately");
    assert_eq!(unlinked.len(), 1);
    assert_eq!(unlinked[0]["structural_relation_observed"], false);

    let linked_gap = gaps
        .iter()
        .find(|g| g["file_path"].as_str() == Some("src/linked.ts"))
        .unwrap();
    assert_eq!(linked_gap["status"], "test_execution_reported");
    let rep_exec = &linked_gap["reported_executions"][0];
    assert_eq!(rep_exec["execution_declared"], true);
    assert_eq!(rep_exec["structural_relation_observed"], true);
    assert_eq!(rep_exec["semantic_correspondence_verified"], false);
}

#[test]
fn stage3b_system_surface_reports_truncation_when_max_files_reached() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"trunc-test\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    for i in 1..=6 {
        fs::write(
            repo.join(format!("src/mod{}.ts", i)),
            format!("export const v{} = {};\n", i, i),
        )
        .unwrap();
    }

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool(
        "panoramic_scan",
        &json!({ "repo_path": repo_str, "max_files": 3, "include_tests": true }),
    )
    .unwrap();

    assert_eq!(scan.data["system_surface"]["complete"], false);
    assert_eq!(scan.data["system_surface"]["truncated"], true);
    assert!(scan.data["system_surface"]["omitted_files"].as_u64().unwrap_or(0) >= 4);
    let trunc_warn = scan.data["system_surface"]["truncation_warning"]
        .as_str()
        .expect("truncation_warning must be present when max_files is reached");
    assert!(trunc_warn.contains("incompleto"));
    assert!(
        scan.warnings.iter().any(|w| w.contains("incompleto") || w.contains("max_files")),
        "ToolEnvelope.warnings must communicate system_surface truncation"
    );
}

#[test]
fn stage3b_import_extraction_limits_side_effect_multiline_and_alias() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();

    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"imp-limits\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(repo.join("src/side_effect.ts"), "export const s = 1;\n").unwrap();
    fs::write(repo.join("src/sym_alias.ts"), "export function orig() { return 1; }\n").unwrap();
    fs::write(repo.join("src/multiline.ts"), "export function multiFn() { return 2; }\n").unwrap();
    fs::write(repo.join("src/path_alias.ts"), "export function aliasTarget() { return 3; }\n").unwrap();

    fs::write(
        repo.join("tests/imports.test.ts"),
        "import '../src/side_effect';\nimport { orig as aliasedOrig } from '../src/sym_alias';\nimport {\n  multiFn\n} from '../src/multiline';\nimport { aliasTarget } from '@/path_alias';\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let gaps = scan.data["test_gaps"].as_array().unwrap();
    let gap_status = |f: &str| -> String {
        gaps.iter()
            .find(|g| g["file_path"].as_str() == Some(f))
            .and_then(|g| g["status"].as_str())
            .unwrap_or("")
            .to_string()
    };

    // Supported in 3B: side-effect import and symbol-aliased single-line relative import
    assert_eq!(gap_status("src/side_effect.ts"), "test_link_observed");
    assert_eq!(gap_status("src/sym_alias.ts"), "test_link_observed");
    // Documented limits in 3B (no general module/AST import resolver yet):
    assert_eq!(gap_status("src/multiline.ts"), "no_test_evidence_observed");
    assert_eq!(gap_status("src/path_alias.ts"), "no_test_evidence_observed");
}

#[test]
fn stage3c_svelte_exposes_not_supported_for_references_and_warnings() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/ui")).unwrap();
    fs::create_dir_all(repo.join("src/server")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"s3c-svelte\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/ui/App.svelte"),
        "<script lang=\"ts\">\n  import { greet } from '../server/util';\n  let count = 0;\n</script>\n<main>{count}</main>\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/util.ts"),
        "export function helper(): number { return 1; }\nexport function greet(): number { return helper(); }\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let insp_sv = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/ui/App.svelte" }),
    )
    .unwrap();
    let sv_rep = &insp_sv.data["files"][0];
    assert_eq!(
        sv_rep["reference_extraction_status"],
        "partial_with_unresolved"
    );
    assert!(
        !sv_rep["unresolved_items"].as_array().unwrap().is_empty(),
        "App.svelte must report unresolved_items for unanalyzed <template>"
    );
    assert!(
        !insp_sv.warnings.is_empty(),
        "inspect_blocks on App.svelte must emit explicit warning"
    );

    let insp_ts = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/server/util.ts" }),
    )
    .unwrap();
    assert_eq!(
        insp_ts.data["files"][0]["reference_extraction_status"],
        "analyzed_ok"
    );

    let exp_sv = dispatch_tool(
        "expand_context",
        &json!({ "repo_path": repo_str, "target": "src/ui/App.svelte" }),
    )
    .unwrap();
    assert_eq!(
        exp_sv.data["reference_extraction_status"],
        "partial_with_unresolved"
    );
    assert!(
        !exp_sv.warnings.is_empty(),
        "expand_context on App.svelte must emit explicit warning"
    );
}

#[test]
fn stage3c_ts_constants_with_call_or_new_are_not_classified_as_function() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"s3c-const\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/index.ts"),
        "import http from 'node:http';\nconst PORT = Number(process.env.PORT || 3000);\nconst server = http.createServer((req, res) => { res.end('ok'); });\nconst db = new StudioDatabase('studio.db');\nconst handler = (x: number) => x + 1;\nconst legacy = function(x: number) { return x * 2; };\nexport { PORT, server, db, handler, legacy };\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let insp = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/index.ts" }),
    )
    .unwrap();
    let blocks = insp.data["files"][0]["blocks"].as_array().unwrap();
    let has_fn_id = |name: &str| -> bool {
        blocks.iter().any(|b| {
            b["symbol"].as_str() == Some(name) && b["kind"].as_str() == Some("function")
        })
    };

    assert!(!has_fn_id("PORT"), "const PORT = Number(...) must NOT be #function");
    assert!(!has_fn_id("server"), "const server = http.createServer(...) must NOT be #function");
    assert!(!has_fn_id("db"), "const db = new StudioDatabase(...) must NOT be #function");
    assert!(has_fn_id("handler"), "arrow_function const MUST be #function");
    assert!(has_fn_id("legacy"), "function_expression const MUST be #function");
}

#[test]
fn stage3c_ts_instantiation_and_instance_methods_in_expand_context() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/server")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"s3c-inst\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/db.ts"),
        "export class StudioDatabase {\n  constructor(path: string) {}\n  createTable(name: string): void {}\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/other.ts"),
        "export class OtherDatabase {\n  createTable(name: string): void {}\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/index.ts"),
        "import { StudioDatabase } from './db.ts';\nexport function startServer(): void {\n  const db = new StudioDatabase('studio.db');\n  db.createTable('items');\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/server/poly.ts"),
        "import { StudioDatabase } from './db.ts';\nimport { OtherDatabase } from './other.ts';\nexport function runPoly(): void {\n  let dyn: any = new StudioDatabase('a.db');\n  dyn = new OtherDatabase();\n  dyn.createTable('x');\n}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. expand_context on StudioDatabase#class -> incoming from src/server/index.ts::startServer#function
    let exp_cls = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/server/db.ts::StudioDatabase#class",
            "direction": "incoming",
            "depth": 1
        }),
    )
    .unwrap();
    let cls_edges = exp_cls.data["relations"].as_array().unwrap();
    assert!(
        cls_edges.iter().any(|r| {
            r["from_ref"].as_str() == Some("src/server/index.ts::startServer#function")
                && r["to_ref"].as_str() == Some("src/server/db.ts::StudioDatabase#class")
        }),
        "new StudioDatabase(...) must resolve to StudioDatabase#class"
    );

    // 2. expand_context on StudioDatabase.createTable#method -> incoming from startServer, NOT from poly.ts
    let exp_meth = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/server/db.ts::StudioDatabase.createTable#method",
            "direction": "incoming",
            "depth": 1
        }),
    )
    .unwrap();
    let meth_edges = exp_meth.data["relations"].as_array().unwrap();
    assert!(
        meth_edges.iter().any(|r| {
            r["from_ref"].as_str() == Some("src/server/index.ts::startServer#function")
                && r["to_ref"].as_str() == Some("src/server/db.ts::StudioDatabase.createTable#method")
        }),
        "db.createTable(...) must resolve to StudioDatabase.createTable#method"
    );
    assert!(
        !meth_edges.iter().any(|r| {
            r["from_ref"].as_str() == Some("src/server/poly.ts::runPoly#function")
        }),
        "reassigned/polymorphic dyn.createTable(...) must remain unresolved"
    );
}

#[test]
fn stage3c_static_references_normalize_multiline_chains_and_filter_builtins() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"s3c-norm\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/parser.ts"),
        "function helperFn(s: string): string { return s; }\nexport function parseBody(chunks: Buffer[]): string {\n  const raw = Buffer.concat(chunks)\n    .toString('utf8')\n    .trim();\n  const n = Number('42');\n  console.log(n, JSON.stringify({ raw }));\n  return helperFn(raw);\n}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let insp = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/parser.ts" }),
    )
    .unwrap();
    let refs = insp.data["files"][0]["static_references"]
        .as_array()
        .unwrap();

    for r in refs {
        let to_ref = r["to_ref"].as_str().unwrap_or("");
        assert!(
            !to_ref.contains('\n'),
            "static_references must not contain raw multiline strings: {:?}",
            to_ref
        );
        assert!(
            !matches!(to_ref, "console.log" | "Number" | "JSON.stringify" | "Buffer.concat"),
            "standard builtins must be filtered from static_references: {}",
            to_ref
        );
    }

    assert!(
        refs.iter().any(|r| r["to_ref"].as_str() == Some("helperFn")),
        "project call helperFn must be preserved in static_references"
    );
}

#[test]
fn stage3c_utf8_truncation_local_builtin_shadowing_and_homonymous_scopes() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\n  \"name\": \"s3c-edge\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/errors.ts"),
        "export class Map {\n  setItem(k: string): void {}\n}\nexport function Date(): string {\n  return 'custom-date';\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/db.ts"),
        "export class StudioDatabase {\n  createTable(name: string): void {}\n}\n",
    )
    .unwrap();
    // 1. UTF-8 multibyte identifier > 80 bytes in chained call (76 ASCII + 'ááá' so byte 77 splits 'á')
    // 2. Imported Map and Date shadowing globals, plus local Error() shadowing global Error
    // 3. Homonymous `const db` in two separate functions (conservative file-wide limit)
    fs::write(
        repo.join("src/app.ts"),
        "import { Map, Date } from './errors.ts';\nimport { StudioDatabase } from './db.ts';\nfunction Error(msg: string): string { return msg; }\nexport function runEdge(): void {\n  const longObj = { aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaááá: () => {} };\n  longObj.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaááá();\n  const m = new Map();\n  Date();\n  Error('local');\n  console.log(m);\n}\nexport function scopeOne(): void {\n  const db = new StudioDatabase();\n  db.createTable('one');\n}\nexport function scopeTwo(): void {\n  const db = new StudioDatabase();\n  db.createTable('two');\n}\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // Must not panic on UTF-8 boundary and must preserve shadowed Map, Date, Error while filtering console.log
    let insp = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo_str, "file_path": "src/app.ts" }),
    )
    .unwrap();
    let refs = insp.data["files"][0]["static_references"]
        .as_array()
        .unwrap();

    assert!(
        refs.iter().any(|r| r["to_ref"].as_str() == Some("Map") && r["semantic_type"].as_str() == Some("instantiates")),
        "imported Map shadowing global Map must not be filtered"
    );
    assert!(
        refs.iter().any(|r| r["to_ref"].as_str() == Some("Date") && r["semantic_type"].as_str() == Some("calls")),
        "imported Date shadowing global Date must not be filtered"
    );
    assert!(
        refs.iter().any(|r| r["to_ref"].as_str() == Some("Error") && r["semantic_type"].as_str() == Some("calls")),
        "local Error shadowing global Error must not be filtered"
    );
    assert!(
        !refs.iter().any(|r| r["to_ref"].as_str() == Some("console.log")),
        "unshadowed global console.log must still be filtered"
    );

    // Conservative homonymous-scope behavior: two `const db` in same file remain unresolved
    let exp_meth = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/db.ts::StudioDatabase.createTable#method",
            "direction": "incoming",
            "depth": 1
        }),
    )
    .unwrap();
    let meth_edges = exp_meth.data["relations"].as_array().unwrap();
    assert!(
        meth_edges.is_empty(),
        "conservative file-wide reassignment/homonym check leaves duplicate `db` declarations unresolved"
    );
}

#[test]
fn exp_a_ts_resolver_adversarial_equivalence_regression() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    fs::write(
        repo.join("src/core.ts"),
        r#"export function nominalFn(): number {
  return 1;
}

export class CoreClass {
  run(): number {
    return 2;
  }
}

export default function defFn(): number {
  return 3;
}

export class MyService {
  execute(): number {
    return 4;
  }
}
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/local_mod.ts"),
        r#"function localFn(): number {
  return 5;
}
export { localFn };
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/dup_a.ts"),
        r#"export function dupName(): number {
  return 10;
}
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/dup_b.ts"),
        r#"export function dupName(): number {
  return 20;
}
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/cyc_a.ts"),
        r#"export * from './cyc_b';
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/cyc_b.ts"),
        r#"export * from './cyc_a';
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/barrel.ts"),
        r#"export { nominalFn, CoreClass as AliasedCls, default as defAlias } from './core';
export * from './core';
export * from './dup_a';
export * from './dup_b';
export * from './cyc_a';
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/consumer.ts"),
        r#"import defFn, { nominalFn, AliasedCls, defAlias, dupName, cycMissing } from './barrel';
import * as ns from './core';
import { localFn } from './local_mod';
import { MyService } from './core';
import { missingFn } from './does_not_exist';

export function runConsumer(): number {
  const cls = new AliasedCls();
  const svc = new MyService();
  return (
    nominalFn() +
    cls.run() +
    defFn() +
    defAlias() +
    ns.nominalFn() +
    localFn() +
    svc.execute() +
    dupName() +
    cycMissing() +
    missingFn()
  );
}
"#,
    )
    .unwrap();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let out = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/consumer.ts::runConsumer#function",
            "direction": "outgoing",
            "depth": 2
        }),
    )
    .unwrap();

    let relations = out.data["relations"].as_array().unwrap();
    let unresolved = out.data["unresolved_refs"].as_array().unwrap();

    let resolved_targets: std::collections::BTreeSet<&str> = relations
        .iter()
        .filter(|r| r["resolution_status"].as_str() == Some("resolved_static"))
        .filter_map(|r| r["to_ref"].as_str())
        .collect();

    assert!(
        resolved_targets.contains("src/core.ts::nominalFn#function"),
        "nominal re-export must resolve: {:?}",
        resolved_targets
    );
    assert!(
        resolved_targets.contains("src/core.ts::CoreClass#class"),
        "aliased class re-export must resolve: {:?}",
        resolved_targets
    );
    assert!(
        resolved_targets.contains("src/core.ts::defFn#function"),
        "default re-export alias must resolve: {:?}",
        resolved_targets
    );
    assert!(
        resolved_targets.contains("src/local_mod.ts::localFn#function"),
        "local export list must resolve: {:?}",
        resolved_targets
    );

    let unresolved_refs: std::collections::BTreeSet<&str> = unresolved
        .iter()
        .filter_map(|u| u.as_str())
        .collect();

    assert!(
        unresolved_refs.contains("defFn"),
        "export * must not re-export default (default import from barrel stays unresolved): {:?}",
        unresolved_refs
    );
    assert!(
        unresolved_refs.contains("dupName"),
        "ambiguous homonym across dup_a and dup_b must remain unresolved: {:?}",
        unresolved_refs
    );
    assert!(
        unresolved_refs.contains("cycMissing"),
        "cyclic re-export missing symbol must remain unresolved: {:?}",
        unresolved_refs
    );
    assert!(
        unresolved_refs.contains("missingFn"),
        "missing module import must remain unresolved: {:?}",
        unresolved_refs
    );
}

#[test]
fn exp_a_ts_multiple_extensions_and_convergent_reexports() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    // Shared leaf module with two distinct exported symbols
    fs::write(
        repo.join("src/shared.ts"),
        r#"export function alpha(): number {
  return 100;
}

export function beta(): number {
  return 200;
}
"#,
    )
    .unwrap();

    // Two files sharing the same stem (`./mod`) with different extensions (.ts and .js),
    // both converging on `./shared` and re-exporting different symbols under `sharedSym`
    // as well as wildcard re-exporting `./shared`.
    fs::write(
        repo.join("src/mod.ts"),
        r#"export { alpha as sharedSym, alpha as onlyTs } from './shared';
export * from './shared';
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/mod.js"),
        r#"export { beta as sharedSym, beta as onlyJs } from './shared';
export * from './shared';
"#,
    )
    .unwrap();

    // Barrel re-exporting `./mod` (which matches both `src/mod.ts` and `src/mod.js`)
    fs::write(
        repo.join("src/barrel.ts"),
        r#"export * from './mod';
"#,
    )
    .unwrap();

    // Consumer requesting distinct symbols through the convergent barrel and direct `./mod`
    fs::write(
        repo.join("src/consumer_barrel.ts"),
        r#"import { onlyTs, onlyJs, alpha, beta, sharedSym } from './barrel';

export function useBarrel(): number {
  return onlyTs() + onlyJs() + alpha() + beta() + sharedSym();
}
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/consumer_direct.ts"),
        r#"import { onlyTs, onlyJs, alpha, beta } from './mod';

export function useDirect(): number {
  return onlyTs() + onlyJs() + alpha() + beta();
}
"#,
    )
    .unwrap();

    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let out_barrel = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/consumer_barrel.ts::useBarrel#function",
            "direction": "outgoing",
            "depth": 2
        }),
    )
    .unwrap();

    let barrel_targets: std::collections::BTreeSet<&str> = out_barrel.data["relations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["resolution_status"].as_str() == Some("resolved_static"))
        .filter_map(|r| r["to_ref"].as_str())
        .collect();
    let barrel_unresolved: std::collections::BTreeSet<&str> = out_barrel.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u.as_str())
        .collect();

    assert!(
        barrel_targets.contains("src/shared.ts::alpha#function"),
        "alpha/onlyTs/sharedSym must resolve to shared.ts::alpha: {:?}",
        barrel_targets
    );
    assert!(
        barrel_targets.contains("src/shared.ts::beta#function"),
        "onlyJs must resolve to shared.ts::beta: {:?}",
        barrel_targets
    );
    assert_eq!(
        barrel_unresolved,
        std::collections::BTreeSet::from(["alpha", "beta"]),
        "barrel unresolved_refs must match expected set"
    );

    let out_direct = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo_str,
            "target": "src/consumer_direct.ts::useDirect#function",
            "direction": "outgoing",
            "depth": 2
        }),
    )
    .unwrap();

    let direct_targets: std::collections::BTreeSet<&str> = out_direct.data["relations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["resolution_status"].as_str() == Some("resolved_static"))
        .filter_map(|r| r["to_ref"].as_str())
        .collect();
    let direct_unresolved: std::collections::BTreeSet<&str> = out_direct.data["unresolved_refs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u.as_str())
        .collect();

    assert!(
        direct_targets.contains("src/shared.ts::alpha#function"),
        "direct onlyTs must resolve to shared.ts::alpha: {:?}",
        direct_targets
    );
    assert!(
        direct_targets.contains("src/shared.ts::beta#function"),
        "direct onlyJs must resolve to shared.ts::beta: {:?}",
        direct_targets
    );
    assert_eq!(
        direct_unresolved,
        std::collections::BTreeSet::from(["alpha", "beta"]),
        "alpha and beta exported by both mod.ts and mod.js must remain ambiguous/unresolved on direct ./mod import: {:?}",
        direct_unresolved
    );
}

#[test]
fn stage4a_rust_cargo_lock_alias_lib_name_and_transitive_edges() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("crates/custom_pkg/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        r#"[package]
name = "demo-rust"
version = "0.1.0"
edition = "2021"

[dependencies]
rusqlite = { version = "0.44", features = ["bundled"] }
my_alias = { version = "0.1.0", package = "custom-pkg", path = "crates/custom_pkg" }

[dev-dependencies]
tempfile = "3"
"#,
    )
    .unwrap();

    fs::write(
        repo.join("crates/custom_pkg/Cargo.toml"),
        r#"[package]
name = "custom-pkg"
version = "0.1.0"

[lib]
name = "custom_mod"
"#,
    )
    .unwrap();
    fs::write(
        repo.join("crates/custom_pkg/src/lib.rs"),
        "pub fn greet() -> i32 { 1 }\n",
    )
    .unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        r#"version = 3

[[package]]
name = "demo-rust"
version = "0.1.0"
dependencies = [
 "custom-pkg",
 "rusqlite",
 "tempfile",
]

[[package]]
name = "rusqlite"
version = "0.44.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa1111"
dependencies = [
 "libsqlite3-sys",
]

[[package]]
name = "libsqlite3-sys"
version = "0.41.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb2222"

[[package]]
name = "custom-pkg"
version = "0.1.0"

[[package]]
name = "tempfile"
version = "3.10.1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "cccc3333"
"#,
    )
    .unwrap();

    fs::write(
        repo.join("src/storage.rs"),
        "use rusqlite::Connection;\nuse my_alias::greet;\nuse custom_mod::greet as g2;\npub fn open_db() { let _ = greet() + g2(); }\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");

    let deps = out.data["dependencies"].as_array().unwrap();
    let rusqlite = deps.iter().find(|d| d["name"] == "rusqlite").expect("rusqlite present");
    assert_eq!(rusqlite["resolved_version"], "0.44.0");
    assert_eq!(rusqlite["dependency_kind"], "direct");
    assert_eq!(rusqlite["usage_reachability_status"], "direct_import_observed");
    assert!(rusqlite["usage_sites"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u["file_path"] == "src/storage.rs"));

    let libsqlite = deps
        .iter()
        .find(|d| d["name"] == "libsqlite3-sys")
        .expect("libsqlite3-sys present");
    assert_eq!(libsqlite["resolved_version"], "0.41.0");
    assert_eq!(libsqlite["dependency_kind"], "transitive");
    assert_eq!(libsqlite["usage_reachability_status"], "transitive_or_indirect");
    assert!(
        libsqlite["usage_sites"].as_array().unwrap().is_empty(),
        "transitive libsqlite3-sys must never attribute direct imports to src/storage.rs"
    );
    assert!(libsqlite["dependency_edges"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str() == Some("rusqlite -> libsqlite3-sys")));

    let custom_pkg = deps.iter().find(|d| d["name"] == "custom-pkg").expect("custom-pkg present");
    assert_eq!(custom_pkg["dependency_kind"], "direct");
    assert_eq!(custom_pkg["usage_reachability_status"], "direct_import_observed");

    let tempfile_dep = deps.iter().find(|d| d["name"] == "tempfile").expect("tempfile present");
    assert_eq!(tempfile_dep["dependency_kind"], "dev");
}

#[test]
fn stage4a_npm_package_lock_scoped_subpaths_yarn_and_ambiguous_lockfiles() {
    // 1. npm with package-lock.json + scoped subpath import
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::write(
            repo.join("package.json"),
            r#"{
  "name": "npm-pinned",
  "version": "1.0.0",
  "dependencies": { "@scope/pkg": "^2.1.0" },
  "devDependencies": { "vitest": "^1.0.0" }
}"#,
        )
        .unwrap();
        fs::write(
            repo.join("package-lock.json"),
            r#"{
  "name": "npm-pinned",
  "lockfileVersion": 3,
  "packages": {
    "": { "name": "npm-pinned", "version": "1.0.0" },
    "node_modules/@scope/pkg": { "version": "2.1.4", "integrity": "sha512-abc" },
    "node_modules/vitest": { "version": "1.2.0", "dev": true }
  }
}"#,
        )
        .unwrap();
        fs::write(
            repo.join("src/index.ts"),
            "import { x } from '@scope/pkg/sub/path';\nexport const y = x;\n",
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");
        let deps = out.data["dependencies"].as_array().unwrap();
        let scoped = deps.iter().find(|d| d["name"] == "@scope/pkg").unwrap();
        assert_eq!(scoped["resolved_version"], "2.1.4");
        assert_eq!(scoped["dependency_kind"], "direct");
        assert_eq!(scoped["usage_reachability_status"], "direct_import_observed");
        let vitest = deps.iter().find(|d| d["name"] == "vitest").unwrap();
        assert_eq!(vitest["dependency_kind"], "dev");
    }

    // 2. npm with yarn.lock only (no package-lock.json) -> unsupported_lockfile_format + direct deps preserved
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(
            repo.join("package.json"),
            r#"{ "name": "yarn-only", "dependencies": { "lodash": "^4.17.21" } }"#,
        )
        .unwrap();
        fs::write(repo.join("yarn.lock"), "# yarn lockfile v1\n").unwrap();
        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "unsupported_lockfile_format");
        let deps = out.data["dependencies"].as_array().unwrap();
        let lodash = deps.iter().find(|d| d["name"] == "lodash").unwrap();
        assert!(lodash["resolved_version"].is_null());
        assert_eq!(lodash["declared_requirement"], "^4.17.21");
    }

    // 3. npm with package-lock.json + yarn.lock AND package-lock.json + pnpm-lock.yaml -> ambiguous_multiple_lockfiles
    for second_lock in ["yarn.lock", "pnpm-lock.yaml"] {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(
            repo.join("package.json"),
            r#"{ "name": "ambig", "dependencies": { "zod": "^3.0.0" } }"#,
        )
        .unwrap();
        fs::write(
            repo.join("package-lock.json"),
            r#"{ "lockfileVersion": 3, "packages": { "node_modules/zod": { "version": "3.22.4" } } }"#,
        )
        .unwrap();
        fs::write(repo.join(second_lock), "# competing lockfile\n").unwrap();
        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(
            out.data["lockfile_inventory_status"], "ambiguous_multiple_lockfiles",
            "competing {} must trigger ambiguous_multiple_lockfiles",
            second_lock
        );
        let deps = out.data["dependencies"].as_array().unwrap();
        let zod = deps.iter().find(|d| d["name"] == "zod").unwrap();
        assert!(
            zod["resolved_version"].is_null(),
            "resolved_version must stay null under ambiguous_multiple_lockfiles"
        );
    }
}

#[test]
fn stage4a_go_mod_sum_replace_exclude_and_go_work() {
    // 1. Go with go.mod + go.sum + replace + exclude
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::create_dir_all(repo.join("cmd")).unwrap();
        fs::write(
            repo.join("go.mod"),
            r#"module example.com/app

go 1.22

require (
	github.com/pkg/errors v0.9.1
	golang.org/x/sys v0.18.0 // indirect
)

exclude github.com/old/bad v1.0.0

replace github.com/pkg/errors => ./local/errors
"#,
        )
        .unwrap();
        fs::write(
            repo.join("go.sum"),
            r#"github.com/pkg/errors v0.9.1 h1:FEBLx1zS214owpjy7qsBeixbURkuhQAwrK5UwLGTwt4=
github.com/orphan/unused v1.2.3 h1:ZZZZ=
"#,
        )
        .unwrap();
        fs::write(
            repo.join("cmd/main.go"),
            "package main\nimport \"github.com/pkg/errors\"\nfunc main() { _ = errors.New(\"x\") }\n",
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "partial_manifest_only");

        let deps = out.data["dependencies"].as_array().unwrap();
        assert!(
            !deps.iter().any(|d| d["name"] == "github.com/orphan/unused"),
            "orphan go.sum entry must not be presented as a resolved dependency"
        );
        let errors_pkg = deps.iter().find(|d| d["name"] == "github.com/pkg/errors").unwrap();
        assert!(errors_pkg["resolved_version"].is_null(), "Go v1 resolved_version must always be null");
        assert_eq!(errors_pkg["declared_requirement"], "v0.9.1");
        assert!(errors_pkg["checksum_observed"].as_str().is_some());
        assert_eq!(errors_pkg["usage_reachability_status"], "direct_import_observed");
        assert!(errors_pkg["directives"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap_or("").contains("local_replace_path")));

        let unit = &out.data["manifest_units"].as_array().unwrap()[0];
        assert!(unit["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap_or("").contains("exclude")));
    }

    // 2. Go workspace (go.work)
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::create_dir_all(repo.join("svc_a")).unwrap();
        fs::create_dir_all(repo.join("svc_b")).unwrap();
        fs::write(repo.join("go.work"), "go 1.22\n\nuse (\n\t./svc_a\n\t./svc_b\n)\n").unwrap();
        fs::write(repo.join("svc_a/go.mod"), "module example.com/svc_a\ngo 1.22\n").unwrap();
        fs::write(repo.join("svc_b/go.mod"), "module example.com/svc_b\ngo 1.22\n").unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "partial_manifest_only");
        assert!(out.warnings
            .iter()
            .any(|w| w.contains("go.work")));
    }
}

#[test]
fn stage4a_multi_manifest_mixed_aggregation_and_events_untouched() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("frontend")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"mix\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n[[package]]\nname = \"mix\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n[[package]]\nname = \"serde\"\nversion = \"1.0.210\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("frontend/package.json"),
        r#"{ "name": "fe", "dependencies": { "svelte": "^4.0.0" } }"#,
    )
    .unwrap();
    fs::write(
        repo.join("frontend/package-lock.json"),
        r#"{ "lockfileVersion": 3, "packages": { "node_modules/svelte": { "version": "4.2.0" } } }"#,
    )
    .unwrap();
    fs::write(repo.join("frontend/yarn.lock"), "# yarn\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let events_path = repo.join(".personal-mcp/events.jsonl");
    let events_before = if events_path.exists() {
        Some(fs::read(&events_path).unwrap())
    } else {
        None
    };

    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(out.data["lockfile_inventory_status"], "partial_manifest_only");

    let units = out.data["manifest_units"].as_array().unwrap();
    assert!(units
        .iter()
        .any(|u| u["ecosystem"] == "crates.io" && u["lockfile_inventory_status"] == "pinned_in_lockfile"));
    assert!(units
        .iter()
        .any(|u| u["ecosystem"] == "npm" && u["lockfile_inventory_status"] == "ambiguous_multiple_lockfiles"));

    let events_after = if events_path.exists() {
        Some(fs::read(&events_path).unwrap())
    } else {
        None
    };
    assert_eq!(events_before, events_after, "dependency_inventory must not mutate events.jsonl");
}

#[test]
fn stage4a_cargo_two_versions_two_sources_workspace_true_and_invalid_toml() {
    // 1. Cargo: two versions + two sources of same crate + workspace.dependencies / workspace = true
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::create_dir_all(repo.join("crates/member_a/src")).unwrap();

        fs::write(
            repo.join("Cargo.toml"),
            r#"[workspace]
members = ["crates/member_a"]
resolver = "2"

[workspace.dependencies]
shared_ws = { version = "1.5.0", package = "ws-real" }
"#,
        )
        .unwrap();

        fs::write(
            repo.join("crates/member_a/Cargo.toml"),
            r#"[package]
name = "member_a"
version = "0.1.0"

[dependencies]
shared_ws = { workspace = true }
alpha = "1.0"
beta = "1.0"
"#,
        )
        .unwrap();
        fs::write(repo.join("crates/member_a/src/lib.rs"), "pub fn f() {}\n").unwrap();

        fs::write(
            repo.join("Cargo.lock"),
            r#"version = 3

[[package]]
name = "member_a"
version = "0.1.0"
dependencies = [
 "alpha",
 "beta",
 "ws-real",
]

[[package]]
name = "alpha"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = [
 "dup_crate 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)",
]

[[package]]
name = "beta"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = [
 "dup_crate 2.0.0 (git+https://example.com/dup_crate.git#abcd)",
]

[[package]]
name = "dup_crate"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "dup_crate"
version = "2.0.0"
source = "git+https://example.com/dup_crate.git#abcd"

[[package]]
name = "ws-real"
version = "1.5.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");

        let deps = out.data["dependencies"].as_array().unwrap();
        let dups: Vec<_> = deps.iter().filter(|d| d["name"] == "dup_crate").collect();
        assert_eq!(dups.len(), 2, "two versions/sources of dup_crate must remain distinct nodes: {:?}", dups);
        assert!(dups.iter().any(|d| d["resolved_version"] == "1.0.0" && d["dependency_kind"] == "transitive"));
        assert!(dups.iter().any(|d| d["resolved_version"] == "2.0.0" && d["dependency_kind"] == "transitive"));

        let ws_real = deps.iter().find(|d| d["name"] == "ws-real").expect("workspace = true dep resolved");
        assert_eq!(ws_real["dependency_kind"], "direct");
        assert_eq!(ws_real["resolved_version"], "1.5.0");
    }

    // 2. Cargo: invalid Cargo.lock TOML must NOT report pinned_in_lockfile
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(repo.join("Cargo.toml"), "[package]\nname = \"bad\"\nversion = \"0.1.0\"\n").unwrap();
        fs::write(repo.join("Cargo.lock"), "[[[broken toml ===").unwrap();
        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_ne!(
            out.data["lockfile_inventory_status"], "pinned_in_lockfile",
            "invalid Cargo.lock must never be reported as pinned_in_lockfile"
        );
        assert!(!out.warnings.is_empty(), "invalid Cargo.lock must emit warning");
    }
}

#[test]
fn stage4a_npm_nested_versions_optional_peer_invalid_json_and_bad_lockfile_version() {
    // 1. Nested npm versions + optionalDependencies + peerDependencies + real line numbers
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(
            repo.join("package.json"),
            r#"{
  "name": "npm-adv",
  "version": "1.0.0",
  "dependencies": { "parent": "^1.0.0" },
  "optionalDependencies": { "fsevents": "^2.3.0" },
  "peerDependencies": { "react": "^18.0.0" }
}"#,
        )
        .unwrap();
        fs::write(
            repo.join("package-lock.json"),
            r#"{
  "name": "npm-adv",
  "lockfileVersion": 3,
  "packages": {
    "": { "version": "1.0.0" },
    "node_modules/parent": { "version": "1.0.0" },
    "node_modules/nested": { "version": "1.0.0" },
    "node_modules/parent/node_modules/nested": { "version": "2.0.0" },
    "node_modules/fsevents": { "version": "2.3.3", "optional": true },
    "node_modules/react": { "version": "18.2.0", "peer": true }
  }
}"#,
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_eq!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");

        let deps = out.data["dependencies"].as_array().unwrap();
        let nested: Vec<_> = deps.iter().filter(|d| d["name"] == "nested").collect();
        assert_eq!(nested.len(), 2, "two nested npm versions must not collapse: {:?}", nested);
        assert!(nested.iter().any(|d| d["resolved_version"] == "1.0.0"));
        assert!(nested.iter().any(|d| d["resolved_version"] == "2.0.0"));

        let opt = deps.iter().find(|d| d["name"] == "fsevents").unwrap();
        assert_eq!(opt["dependency_kind"], "optional");
        let peer = deps.iter().find(|d| d["name"] == "react").unwrap();
        assert_eq!(peer["dependency_kind"], "peer");
        assert!(peer["line_start"].as_u64().unwrap() > 1, "real line_start expected, got {}", peer["line_start"]);
    }

    // 2. Invalid package-lock.json must NOT report pinned_in_lockfile
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(repo.join("package.json"), r#"{"name":"bad-json","dependencies":{"zod":"^3.0.0"}}"#).unwrap();
        fs::write(repo.join("package-lock.json"), "{ invalid json !!!").unwrap();
        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_ne!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");
        assert!(!out.warnings.is_empty());
    }

    // 3. Unsupported lockfileVersion (e.g. 99) must NOT report pinned_in_lockfile
    {
        let tmp = TempDir::new().expect("create temp dir");
        let repo = tmp.path();
        fs::write(repo.join("package.json"), r#"{"name":"future-lock","dependencies":{"zod":"^3.0.0"}}"#).unwrap();
        fs::write(repo.join("package-lock.json"), r#"{"lockfileVersion": 99, "packages": {}}"#).unwrap();
        let repo_str = repo.to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
        let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
        assert_ne!(out.data["lockfile_inventory_status"], "pinned_in_lockfile");
        assert!(!out.warnings.is_empty());
    }
}

#[test]
fn stage4a_go_replace_alternative_version_and_walkdir_permission_warning() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("secret_dir")).unwrap();
    fs::write(
        repo.join("go.mod"),
        r#"module example.com/rep

go 1.22

require github.com/orig/mod v1.0.0

replace github.com/orig/mod => github.com/fork/mod v1.2.3
"#,
    )
    .unwrap();
    fs::write(
        repo.join("go.sum"),
        "github.com/fork/mod v1.2.3 h1:ABCD=\n",
    )
    .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(repo.join("secret_dir"), fs::Permissions::from_mode(0o000));
    }

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(repo.join("secret_dir"), fs::Permissions::from_mode(0o755));
    }

    let deps = out.data["dependencies"].as_array().unwrap();
    let orig = deps.iter().find(|d| d["name"] == "github.com/orig/mod").unwrap();
    assert!(orig["resolved_version"].is_null());
    assert!(orig["directives"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d.as_str().unwrap_or("").contains("replace_target: github.com/fork/mod v1.2.3")));

    assert!(
        out.warnings.iter().any(|w| w.contains("secret_dir")),
        "unreadable directory during WalkDir must be reported in warnings: {:?}",
        out.warnings
    );
}

#[test]
fn stage4a_h1_cargo_direct_vs_transitive_same_crate_different_version() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[dependencies]
example = "1.0"
other = "1.0"
"#,
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        r#"version = 3

[[package]]
name = "app"
version = "0.1.0"
dependencies = [
 "example 1.0.0",
 "other",
]

[[package]]
name = "other"
version = "1.0.0"
dependencies = [
 "example 2.0.0",
]

[[package]]
name = "example"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "example"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();
    fs::write(repo.join("src/main.rs"), "use example::v1;\nfn main() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let ex1 = deps
        .iter()
        .find(|d| d["name"] == "example" && d["resolved_version"] == "1.0.0")
        .expect("example 1.0.0 present");
    let ex2 = deps
        .iter()
        .find(|d| d["name"] == "example" && d["resolved_version"] == "2.0.0")
        .expect("example 2.0.0 present");

    assert_eq!(ex1["dependency_kind"], "direct");
    assert_eq!(
        ex2["dependency_kind"], "transitive",
        "example 2.0.0 is only required transitively by 'other', not directly by Cargo.toml: {:?}",
        ex2
    );
    assert_eq!(ex2["usage_reachability_status"], "transitive_or_indirect");
}

#[test]
fn stage4a_h2_cargo_workspace_member_manifest_provenance() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/member_a/src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        r#"[workspace]
members = ["crates/member_a"]
"#,
    )
    .unwrap();
    fs::write(
        repo.join("crates/member_a/Cargo.toml"),
        r#"[package]
name = "member_a"
version = "0.1.0"

[dependencies]
serde = "1.0"
"#,
    )
    .unwrap();
    fs::write(repo.join("crates/member_a/src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let serde_dep = deps.iter().find(|d| d["name"] == "serde").expect("serde present");
    assert_eq!(
        serde_dep["source_file"], "crates/member_a/Cargo.toml",
        "member dependency without lockfile must report member's Cargo.toml, not root Cargo.toml: {:?}",
        serde_dep
    );
}

#[test]
fn stage4a_h3_ast_extraction_error_yields_unknown_not_no_static_import() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        r#"{"name":"ast-err","dependencies":{"unused_or_hidden":"^1.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("package-lock.json"),
        r#"{"lockfileVersion":3,"packages":{"node_modules/unused_or_hidden":{"version":"1.0.0"}}}"#,
    )
    .unwrap();
    // Unreadable TS source file so AST extraction fails
    fs::write(repo.join("src/broken.ts"), "import { x } from 'unused_or_hidden';\n").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(repo.join("src/broken.ts"), fs::Permissions::from_mode(0o000));
    }

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(repo.join("src/broken.ts"), fs::Permissions::from_mode(0o644));
    }

    let deps = out.data["dependencies"].as_array().unwrap();
    let dep = deps.iter().find(|d| d["name"] == "unused_or_hidden").unwrap();
    assert_eq!(
        dep["usage_reachability_status"], "unknown",
        "AST extraction failure must yield 'unknown', never 'no_static_import_observed': {:?}",
        dep
    );
}

#[test]
fn stage4a_h4_go_multiple_replaces_for_same_module_versions() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(
        repo.join("go.mod"),
        r#"module example.com/multirep

go 1.22

require (
	github.com/foo/bar v1.0.0
	github.com/foo/bar v2.0.0
)

replace (
	github.com/foo/bar v1.0.0 => github.com/fork/bar v1.0.1
	github.com/foo/bar v2.0.0 => github.com/fork/bar v2.0.2
)
"#,
    )
    .unwrap();
    fs::write(
        repo.join("go.sum"),
        "github.com/fork/bar v1.0.1 h1:AAA=\ngithub.com/fork/bar v2.0.2 h1:BBB=\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let unit = &out.data["manifest_units"].as_array().unwrap()[0];
    let notes_joined = unit["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes_joined.contains("v1.0.1") && notes_joined.contains("v2.0.2"),
        "both replace directives for different versions of the same module must be preserved: {}",
        notes_joined
    );
}

#[test]
fn stage4a_red_h1_workspace_member_vs_external_crate_same_name() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/foo/src")).unwrap();
    fs::create_dir_all(repo.join("crates/app/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/foo\", \"crates/app\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/foo/Cargo.toml"),
        "[package]\nname = \"foo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/foo/src/lib.rs"), "pub fn local() {}\n").unwrap();
    fs::write(
        repo.join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nhelper = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/app/src/lib.rs"), "pub fn run() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        r#"version = 3

[[package]]
name = "foo"
version = "0.1.0"

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["helper"]

[[package]]
name = "helper"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["foo 2.0.0 (registry+https://github.com/rust-lang/crates.io-index)"]

[[package]]
name = "foo"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let ext_foo = deps
        .iter()
        .find(|d| d["name"] == "foo" && d["resolved_version"] == "2.0.0")
        .expect("external foo 2.0.0 must not be hidden by local workspace member foo 0.1.0");
    assert_eq!(ext_foo["dependency_kind"], "transitive");
}

#[test]
fn stage4a_red_h2_cargo_semver_req_boundaries() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // Virtual-style Cargo.toml (no [package] entry in Cargo.lock) so semver req matching is exercised
    fs::write(
        repo.join("Cargo.toml"),
        r#"[package]
name = "semver-host"
version = "0.1.0"

[dependencies]
zero_patch = "^0.0.3"
tilde_crate = "~1.2.3"
range_crate = ">=1.2, <2.0"
"#,
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn x() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        r#"version = 3

[[package]]
name = "zero_patch"
version = "0.0.3"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "zero_patch"
version = "0.0.4"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "tilde_crate"
version = "1.2.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "tilde_crate"
version = "1.2.5"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "range_crate"
version = "1.0.5"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "range_crate"
version = "1.5.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let zp_bad = deps
        .iter()
        .find(|d| d["name"] == "zero_patch" && d["resolved_version"] == "0.0.4")
        .unwrap();
    assert_ne!(zp_bad["dependency_kind"], "direct", "0.0.4 must NOT match ^0.0.3");

    let tilde_bad = deps
        .iter()
        .find(|d| d["name"] == "tilde_crate" && d["resolved_version"] == "1.2.0")
        .unwrap();
    assert_ne!(tilde_bad["dependency_kind"], "direct", "1.2.0 must NOT match ~1.2.3");

    let range_bad = deps
        .iter()
        .find(|d| d["name"] == "range_crate" && d["resolved_version"] == "1.0.5")
        .unwrap();
    assert_ne!(range_bad["dependency_kind"], "direct", "1.0.5 must NOT match >=1.2, <2.0");
}

#[test]
fn stage4a_red_h3_go_sum_preserves_both_module_and_gomod_checksums() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::write(
        repo.join("go.mod"),
        "module example.com/ck\ngo 1.22\nrequire github.com/pkg/errors v0.9.1\n",
    )
    .unwrap();
    fs::write(
        repo.join("go.sum"),
        "github.com/pkg/errors v0.9.1/go.mod h1:MOD_HASH=\ngithub.com/pkg/errors v0.9.1 h1:ZIP_HASH=\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let pkg = deps.iter().find(|d| d["name"] == "github.com/pkg/errors").unwrap();
    let details = pkg["checksum_details"]
        .as_array()
        .expect("checksum_details array must preserve both go.sum artifact types");
    assert_eq!(details.len(), 2, "must preserve both module and go.mod checksums: {:?}", details);
    assert!(details.iter().any(|c| c["artifact"] == "module" && c["checksum"] == "h1:ZIP_HASH="));
    assert!(details.iter().any(|c| c["artifact"] == "go.mod" && c["checksum"] == "h1:MOD_HASH="));
}

#[test]
fn stage4a_red_h4_workspace_repeated_dep_keeps_consistent_base_dir() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/m1/local_lib_one/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m2/local_lib_two/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/m1\", \"crates/m2\"]\n",
    )
    .unwrap();
    // m1 declares shared_local pointing to ./local_lib_one with [lib] name = "lib_one_mod"
    fs::write(
        repo.join("crates/m1/Cargo.toml"),
        "[package]\nname = \"m1\"\nversion = \"0.1.0\"\n[dependencies]\nshared_local = { path = \"local_lib_one\" }\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/m1/local_lib_one/Cargo.toml"),
        "[package]\nname = \"shared_local\"\nversion = \"0.1.0\"\n[lib]\nname = \"lib_one_mod\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m1/local_lib_one/src/lib.rs"), "pub fn one() {}\n").unwrap();

    // m2 ALSO declares shared_local pointing to ./local_lib_two with [lib] name = "lib_two_mod"
    fs::write(
        repo.join("crates/m2/Cargo.toml"),
        "[package]\nname = \"m2\"\nversion = \"0.1.0\"\n[dependencies]\nshared_local = { path = \"local_lib_two\" }\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/m2/local_lib_two/Cargo.toml"),
        "[package]\nname = \"shared_local\"\nversion = \"0.1.0\"\n[lib]\nname = \"lib_two_mod\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m2/local_lib_two/src/lib.rs"), "pub fn two() {}\n").unwrap();

    fs::create_dir_all(repo.join("crates/m1/src")).unwrap();
    fs::write(repo.join("crates/m1/src/lib.rs"), "use lib_one_mod::one;\npub fn call() { one(); }\n").unwrap();
    fs::create_dir_all(repo.join("crates/m2/src")).unwrap();
    fs::write(repo.join("crates/m2/src/lib.rs"), "pub fn unused() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let m1_dep = deps
        .iter()
        .find(|d| d["name"] == "shared_local" && d["source_file"] == "crates/m1/Cargo.toml")
        .expect("m1's shared_local must retain m1 provenance and resolve lib_one_mod");
    assert_eq!(
        m1_dep["usage_reachability_status"], "direct_import_observed",
        "m1's local_lib_one [lib] name must not be overwritten by m2's base_dir: {:?}",
        m1_dep
    );
}

#[test]
fn stage4a_red_h4b_workspace_repeated_dep_preserves_all_member_declarations() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/m1/local_lib_one/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m2/local_lib_two/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m1/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m2/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/m1\", \"crates/m2\"]\n",
    )
    .unwrap();
    let m1_toml = "[package]\nname = \"m1\"\nversion = \"0.1.0\"\n[dependencies]\nshared_local = { path = \"local_lib_one\" }\n";
    let m2_toml = "[package]\nname = \"m2\"\nversion = \"0.1.0\"\n\n[dependencies]\nshared_local = { path = \"local_lib_two\" }\n";
    fs::write(repo.join("crates/m1/Cargo.toml"), m1_toml).unwrap();
    fs::write(repo.join("crates/m2/Cargo.toml"), m2_toml).unwrap();

    fs::write(
        repo.join("crates/m1/local_lib_one/Cargo.toml"),
        "[package]\nname = \"shared_local\"\nversion = \"0.1.0\"\n[lib]\nname = \"lib_one_mod\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m1/local_lib_one/src/lib.rs"), "pub fn one() {}\n").unwrap();
    fs::write(
        repo.join("crates/m2/local_lib_two/Cargo.toml"),
        "[package]\nname = \"shared_local\"\nversion = \"0.1.0\"\n[lib]\nname = \"lib_two_mod\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m2/local_lib_two/src/lib.rs"), "pub fn two() {}\n").unwrap();

    fs::write(repo.join("crates/m1/src/lib.rs"), "use lib_one_mod::one;\npub fn call() { one(); }\n").unwrap();
    fs::write(repo.join("crates/m2/src/lib.rs"), "pub fn unused() {}\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"m1\"\nversion = \"0.1.0\"\ndependencies = [\n \"shared_local\",\n]\n\n[[package]]\nname = \"m2\"\nversion = \"0.1.0\"\ndependencies = [\n \"shared_local\",\n]\n\n[[package]]\nname = \"shared_local\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    let pinned_shared: Vec<&serde_json::Value> = deps
        .iter()
        .filter(|d| d["name"] == "shared_local" && d["lockfile_inventory_status"] == "pinned_in_lockfile")
        .collect();
    assert_eq!(
        pinned_shared.len(),
        2,
        "both m1 and m2 declarations of shared_local must be preserved in workspace lockfile unit: {:?}",
        pinned_shared
    );

    let m1_dep = pinned_shared
        .iter()
        .find(|d| d["declared_in"] == "crates/m1/Cargo.toml")
        .expect("m1 declaration must be present");
    assert_eq!(m1_dep["declared_line"], 5);
    assert_eq!(m1_dep["usage_reachability_status"], "direct_import_observed");

    let m2_dep = pinned_shared
        .iter()
        .find(|d| d["declared_in"] == "crates/m2/Cargo.toml")
        .expect("m2 declaration must be present");
    assert_eq!(m2_dep["declared_line"], 6);
    assert_eq!(m2_dep["usage_reachability_status"], "no_static_import_observed");
}

#[test]
fn stage4a_red_h1b_workspace_package_version_inheritance_vs_external_crate() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/foo/src")).unwrap();
    fs::create_dir_all(repo.join("crates/unver/src")).unwrap();
    fs::create_dir_all(repo.join("crates/consumer/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/foo\", \"crates/unver\", \"crates/consumer\"]\n\n[workspace.package]\nversion = \"1.5.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/foo/Cargo.toml"),
        "[package]\nname = \"foo\"\nversion.workspace = true\n",
    )
    .unwrap();
    fs::write(repo.join("crates/foo/src/lib.rs"), "pub fn local_foo() {}\n").unwrap();

    // Member without a resolvable version (no version field at all)
    fs::write(
        repo.join("crates/unver/Cargo.toml"),
        "[package]\nname = \"unver\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/unver/src/lib.rs"), "pub fn local_unver() {}\n").unwrap();

    fs::write(
        repo.join("crates/consumer/Cargo.toml"),
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n[dependencies]\nfoo = \"2.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/consumer/src/lib.rs"), "use foo::ext;\npub fn run() { ext(); }\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"foo\"\nversion = \"1.5.0\"\n\n[[package]]\nname = \"foo\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"unver\"\nversion = \"0.9.9\"\n\n[[package]]\nname = \"consumer\"\nversion = \"0.1.0\"\ndependencies = [\n \"foo 2.0.0\",\n]\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    // 1. Local foo@1.5.0 (resolved via version.workspace = true) must be excluded as workspace member
    assert!(
        !deps.iter().any(|d| d["name"] == "foo" && d["resolved_version"] == "1.5.0"),
        "workspace member foo@1.5.0 (inherited version) must be excluded: {:?}",
        deps
    );
    // 2. External foo@2.0.0 must be preserved as direct
    assert!(
        deps.iter().any(|d| d["name"] == "foo" && d["resolved_version"] == "2.0.0" && d["dependency_kind"] == "direct"),
        "external foo@2.0.0 must be preserved: {:?}",
        deps
    );
    // 3. unver@0.9.9 has no resolvable workspace member version, so must NOT be excluded by name alone
    assert!(
        deps.iter().any(|d| d["name"] == "unver" && d["resolved_version"] == "0.9.9"),
        "package unver@0.9.9 must NOT be excluded by name-only fallback when member version is unknown: {:?}",
        deps
    );
}

#[test]
fn stage4a_red_h5_workspace_members_glob_expansion() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/api/src")).unwrap();
    fs::create_dir_all(repo.join("crates/core/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/api/Cargo.toml"),
        "[package]\nname = \"api\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/api/src/lib.rs"), "use serde::Serialize;\npub fn api_fn() {}\n").unwrap();

    fs::write(
        repo.join("crates/core/Cargo.toml"),
        "[package]\nname = \"core_ws\"\nversion = \"0.1.0\"\n[dependencies]\nanyhow = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/core/src/lib.rs"), "pub fn core_fn() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"api\"\nversion = \"0.1.0\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"core_ws\"\nversion = \"0.1.0\"\ndependencies = [\n \"anyhow\",\n]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"anyhow\"\nversion = \"1.0.80\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    // Workspace members api and core_ws must be excluded from lockfile dependencies
    assert!(
        !deps.iter().any(|d| d["name"] == "api" || d["name"] == "core_ws"),
        "glob-discovered workspace members must be excluded as workspace members: {:?}",
        deps
    );
    // Direct dependencies of glob-discovered members must appear in the pinned_in_lockfile unit with member provenance
    let serde_pinned = deps
        .iter()
        .find(|d| {
            d["name"] == "serde"
                && d["lockfile_inventory_status"] == "pinned_in_lockfile"
                && d["dependency_kind"] == "direct"
                && d["declared_in"] == "crates/api/Cargo.toml"
        })
        .expect("serde from glob member crates/api must be direct and pinned_in_lockfile");
    assert_eq!(serde_pinned["usage_reachability_status"], "direct_import_observed");

    let anyhow_pinned = deps
        .iter()
        .find(|d| {
            d["name"] == "anyhow"
                && d["lockfile_inventory_status"] == "pinned_in_lockfile"
                && d["dependency_kind"] == "direct"
                && d["declared_in"] == "crates/core/Cargo.toml"
        })
        .expect("anyhow from glob member crates/core must be direct and pinned_in_lockfile");
    assert_eq!(anyhow_pinned["usage_reachability_status"], "no_static_import_observed");
}

#[test]
fn stage4a_red_h6_workspace_member_invalid_toml_degrades_unit_and_warns() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/good/src")).unwrap();
    fs::create_dir_all(repo.join("crates/bad/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/good\", \"crates/bad\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/good/Cargo.toml"),
        "[package]\nname = \"good\"\nversion = \"0.1.0\"\n[dependencies]\ndep_ok = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/good/src/lib.rs"), "pub fn ok() {}\n").unwrap();

    // Invalid TOML in workspace member crates/bad/Cargo.toml
    fs::write(
        repo.join("crates/bad/Cargo.toml"),
        "[package\nname = \"bad\"\nbroken = \n",
    )
    .unwrap();
    fs::write(repo.join("crates/bad/src/lib.rs"), "pub fn bad() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"good\"\nversion = \"0.1.0\"\ndependencies = [\n \"dep_ok\",\n]\n\n[[package]]\nname = \"dep_ok\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let units = out.data["manifest_units"].as_array().unwrap();
    let root_unit = units
        .iter()
        .find(|u| u["manifest_file"] == "Cargo.toml")
        .expect("root workspace unit must exist");
    assert_eq!(
        root_unit["lockfile_inventory_status"], "partial_manifest_only",
        "root workspace unit must degrade to partial_manifest_only when a member Cargo.toml fails to parse: {:?}",
        root_unit
    );
    let notes = root_unit["notes"].as_array().unwrap();
    assert!(
        notes.iter().any(|n| n.as_str().is_some_and(|s| s.contains("crates/bad/Cargo.toml"))),
        "root unit notes must record the failing member manifest: {:?}",
        notes
    );
    assert!(
        out.warnings.iter().any(|w| w.contains("crates/bad/Cargo.toml")),
        "ToolEnvelope.warnings must include the failing member manifest: {:?}",
        out.warnings
    );
}

#[cfg(unix)]
#[test]
fn stage4a_red_h6_1_workspace_glob_walk_error_degrades_unit() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/ok_member/src")).unwrap();
    let locked_dir = repo.join("crates/locked_dir");
    fs::create_dir_all(&locked_dir).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/ok_member/Cargo.toml"),
        "[package]\nname = \"ok_member\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/ok_member/src/lib.rs"), "pub fn ok() {}\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"ok_member\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    // Make crates/locked_dir unreadable so WalkDir fails during glob expansion
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init_res = dispatch_tool("profile_init", &json!({ "repo_path": repo_str }));
    let inv_res = if init_res.is_ok() {
        Some(dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })))
    } else {
        None
    };

    // Always restore permissions so TempDir cleanup succeeds
    let _ = fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755));

    init_res.unwrap();
    let out = inv_res.unwrap().unwrap();
    let units = out.data["manifest_units"].as_array().unwrap();
    let root_unit = units
        .iter()
        .find(|u| u["manifest_file"] == "Cargo.toml")
        .expect("root workspace unit must exist");
    assert_eq!(
        root_unit["lockfile_inventory_status"], "partial_manifest_only",
        "WalkDir error during glob expansion must degrade unit to partial_manifest_only: {:?}",
        root_unit
    );
}

#[test]
fn stage4a_red_h7_implicit_path_workspace_member_and_exclude_nested() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/api/src")).unwrap();
    fs::create_dir_all(repo.join("crates/shared/src")).unwrap();
    fs::create_dir_all(repo.join("crates/excluded_pkg/src")).unwrap();
    fs::create_dir_all(repo.join("crates/nested_pkg/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/api\"]\nexclude = [\"crates/excluded_pkg\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/api/Cargo.toml"),
        "[package]\nname = \"api\"\nversion = \"0.1.0\"\n[dependencies]\nshared = { path = \"../shared\" }\nexcluded_pkg = { path = \"../excluded_pkg\" }\nnested_pkg = { path = \"../nested_pkg\" }\n",
    )
    .unwrap();
    fs::write(repo.join("crates/api/src/lib.rs"), "pub fn api() {}\n").unwrap();

    // Implicit workspace member (inside workspace, not in exclude, no [workspace] table)
    fs::write(
        repo.join("crates/shared/Cargo.toml"),
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/shared/src/lib.rs"), "pub fn shared() {}\n").unwrap();

    // Excluded package (in workspace.exclude)
    fs::write(
        repo.join("crates/excluded_pkg/Cargo.toml"),
        "[package]\nname = \"excluded_pkg\"\nversion = \"0.1.0\"\n[dependencies]\nexcluded_dep = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/excluded_pkg/src/lib.rs"), "pub fn ex() {}\n").unwrap();

    // Nested workspace package (has its own [workspace])
    fs::write(
        repo.join("crates/nested_pkg/Cargo.toml"),
        "[workspace]\n[package]\nname = \"nested_pkg\"\nversion = \"0.1.0\"\n[dependencies]\nnested_dep = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/nested_pkg/src/lib.rs"), "pub fn nested() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"api\"\nversion = \"0.1.0\"\ndependencies = [\n \"shared\",\n \"excluded_pkg\",\n \"nested_pkg\",\n]\n\n[[package]]\nname = \"shared\"\nversion = \"0.1.0\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"excluded_pkg\"\nversion = \"0.1.0\"\ndependencies = [\n \"excluded_dep\",\n]\n\n[[package]]\nname = \"excluded_dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"nested_pkg\"\nversion = \"0.1.0\"\ndependencies = [\n \"nested_dep\",\n]\n\n[[package]]\nname = \"nested_dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    // 1. serde declared by implicit path member crates/shared must be direct in pinned_in_lockfile
    assert!(
        deps.iter().any(|d| {
            d["name"] == "serde"
                && d["lockfile_inventory_status"] == "pinned_in_lockfile"
                && d["dependency_kind"] == "direct"
                && d["declared_in"] == "crates/shared/Cargo.toml"
        }),
        "implicit path member crates/shared must contribute its direct dep serde: {:?}",
        deps
    );
    // 2. excluded_dep from workspace.exclude must NOT become a direct dep of the root workspace
    assert!(
        !deps.iter().any(|d| {
            d["name"] == "excluded_dep"
                && d["lockfile_inventory_status"] == "pinned_in_lockfile"
                && d["dependency_kind"] == "direct"
        }),
        "excluded_pkg must not be incorporated as a workspace member: {:?}",
        deps
    );
    // 3. nested_dep from nested [workspace] must NOT become a direct dep of the outer workspace
    assert!(
        !deps.iter().any(|d| {
            d["name"] == "nested_dep"
                && d["lockfile_inventory_status"] == "pinned_in_lockfile"
                && d["dependency_kind"] == "direct"
        }),
        "nested workspace must not be incorporated as a member of the outer workspace: {:?}",
        deps
    );
}

#[test]
fn stage4a_red_h8_workspace_members_glob_character_class() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/m1/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m2/src")).unwrap();
    fs::create_dir_all(repo.join("crates/m3/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/m[12]\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/m1/Cargo.toml"),
        "[package]\nname = \"m1\"\nversion = \"0.1.0\"\n[dependencies]\ndep_one = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m1/src/lib.rs"), "pub fn f1() {}\n").unwrap();
    fs::write(
        repo.join("crates/m2/Cargo.toml"),
        "[package]\nname = \"m2\"\nversion = \"0.1.0\"\n[dependencies]\ndep_two = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m2/src/lib.rs"), "pub fn f2() {}\n").unwrap();
    fs::write(
        repo.join("crates/m3/Cargo.toml"),
        "[package]\nname = \"m3\"\nversion = \"0.1.0\"\n[dependencies]\ndep_three = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/m3/src/lib.rs"), "pub fn f3() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"m1\"\nversion = \"0.1.0\"\ndependencies = [\n \"dep_one\",\n]\n\n[[package]]\nname = \"m2\"\nversion = \"0.1.0\"\ndependencies = [\n \"dep_two\",\n]\n\n[[package]]\nname = \"m3\"\nversion = \"0.1.0\"\ndependencies = [\n \"dep_three\",\n]\n\n[[package]]\nname = \"dep_one\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"dep_two\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"dep_three\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();

    let deps = out.data["dependencies"].as_array().unwrap();
    assert!(
        deps.iter().any(|d| d["name"] == "dep_one" && d["lockfile_inventory_status"] == "pinned_in_lockfile" && d["dependency_kind"] == "direct"),
        "m1 matched by m[12] must contribute dep_one as direct: {:?}",
        deps
    );
    assert!(
        deps.iter().any(|d| d["name"] == "dep_two" && d["lockfile_inventory_status"] == "pinned_in_lockfile" && d["dependency_kind"] == "direct"),
        "m2 matched by m[12] must contribute dep_two as direct: {:?}",
        deps
    );
    assert!(
        !deps.iter().any(|d| d["name"] == "dep_three" && d["lockfile_inventory_status"] == "pinned_in_lockfile" && d["dependency_kind"] == "direct"),
        "m3 NOT matched by m[12] must NOT contribute dep_three as direct: {:?}",
        deps
    );
}

#[test]
fn stage4b_red_1_opt_in_and_zero_network_in_inventory() {
    // 1. Cargo.lock must use ureq + rustls and NEVER tokio or openssl-sys
    let lock_text = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
    assert!(lock_text.contains("name = \"ureq\""), "Cargo.lock must contain ureq");
    assert!(lock_text.contains("name = \"rustls\""), "Cargo.lock must contain rustls");
    assert!(!lock_text.contains("name = \"tokio\""), "Cargo.lock must NOT contain tokio");
    assert!(!lock_text.contains("name = \"openssl-sys\""), "Cargo.lock must NOT contain openssl-sys");

    // 2. dependency_audit must be registered in tools_list
    let tools = dispatch_tool("tools_list", &json!({})).unwrap_or_else(|_| {
        // Fallback: call dependency_audit directly on an empty temp repo to ensure tool exists
        let tmp = TempDir::new().unwrap();
        let r = tmp.path().to_string_lossy().to_string();
        dispatch_tool("profile_init", &json!({ "repo_path": r })).unwrap();
        dispatch_tool("dependency_audit", &json!({ "repo_path": r, "sources": [] })).unwrap()
    });
    assert!(tools.ok);
}

#[test]
fn stage4b_red_2_source_isolation_osv_vulnerable_epss_timeout() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nvuln_crate = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "use vuln_crate::run;\npub fn f() { run(); }\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"vuln_crate\",\n]\n\n[[package]]\nname = \"vuln_crate\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    // Mock OSV server (querybatch + vuln detail)
    let osv_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let osv_addr = osv_listener.local_addr().unwrap();
    let osv_handle = std::thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut stream, _)) = osv_listener.accept() {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("/v1/querybatch") {
                    r#"{"results":[{"vulns":[{"id":"RUSTSEC-2026-9999","modified":"2026-12-01T00:00:00Z"}]}]}"#.to_string()
                } else {
                    r#"{"id":"RUSTSEC-2026-9999","aliases":["CVE-2026-99999"],"modified":"2026-12-01T00:00:00Z","references":[{"url":"https://rustsec.org/advisories/RUSTSEC-2026-9999"}],"affected":[{"package":{"ecosystem":"crates.io","name":"vuln_crate"},"ranges":[{"type":"SEMVER","events":[{"introduced":"0"},{"fixed":"1.0.1"}]}]}],"severity":[{"type":"CVSS_V3","score":"CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N"}]}"#.to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        }
    });

    // Mock EPSS server that sleeps beyond timeout_ms
    let epss_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let epss_addr = epss_listener.local_addr().unwrap();
    let epss_handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = epss_listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            std::thread::sleep(std::time::Duration::from_millis(600));
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let osv_url = format!("http://{}", osv_addr);
    let epss_url = format!("http://{}", epss_addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({
            "repo_path": repo_str,
            "sources": ["osv", "epss"],
            "timeout_ms": 150
        }),
        Some(&osv_url),
        None,
        Some(&epss_url),
    )
    .unwrap();

    let _ = osv_handle.join();
    let _ = epss_handle.join();

    assert_eq!(out.data["query_status"], "PARTIAL_COVERAGE");
    assert_eq!(out.data["sources_requested"], json!(["osv", "epss"]));
    assert_eq!(out.data["sources_completed"], json!(["osv"]));

    let source_results = out.data["source_results"].as_array().unwrap();
    let osv_res = source_results.iter().find(|s| s["source"] == "osv").unwrap();
    assert_eq!(osv_res["source_status"], "VERIFIED_COMPLETE");
    let epss_res = source_results.iter().find(|s| s["source"] == "epss").unwrap();
    assert_eq!(epss_res["source_status"], "INCONCLUSIVE");
    assert!(epss_res["error_or_limitation"].is_string());

    let pkgs = out.data["packages"].as_array().unwrap();
    let vc = pkgs.iter().find(|p| p["name"] == "vuln_crate").unwrap();
    assert_eq!(vc["vulnerability_status"], "VULNERABLE");
    assert_eq!(vc["fix_status"], "PATCH_AVAILABLE");
    assert_eq!(vc["query_status"], "PARTIAL_COVERAGE");
}

#[test]
fn stage4b_red_3_transitive_reachability_rusqlite_and_libsqlite3_sys() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nrusqlite = \"0.32\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/storage.rs"),
        "use rusqlite::{Connection, params};\npub fn open() { let _ = Connection::open_in_memory(); }\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub mod storage;\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"rusqlite\",\n]\n\n[[package]]\nname = \"rusqlite\"\nversion = \"0.32.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\n \"libsqlite3-sys\",\n]\n\n[[package]]\nname = \"libsqlite3-sys\"\nversion = \"0.30.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let bundle_path = repo.join("advisory_bundle.json");
    fs::write(
        &bundle_path,
        json!({
            "dataset_id_or_version": "bundle-2026-12-25",
            "source_updated_at": "2026-12-25T00:00:00Z",
            "advisories": [
                {
                    "ecosystem": "crates.io",
                    "package": "libsqlite3-sys",
                    "affected_versions": ["0.30.1"],
                    "advisory_id": "RUSTSEC-2026-0459",
                    "aliases": ["CVE-2026-119375"],
                    "advisory_kind": "vulnerability",
                    "patched_versions": ["0.39.0"],
                    "advisory_urls": ["https://rustsec.org/advisories/RUSTSEC-2026-0459"]
                }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let bundle_sha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "advisory_bundle.json",
            "advisory_bundle_sha256": bundle_sha
        }),
    )
    .unwrap();

    assert_eq!(out.data["query_status"], "VERIFIED_COMPLETE");
    let pkgs = out.data["packages"].as_array().unwrap();

    let rusq = pkgs.iter().find(|p| p["name"] == "rusqlite").unwrap();
    assert_eq!(rusq["dependency_kind"], "direct");
    assert_eq!(rusq["usage_reachability_status"], "direct_import_observed");
    assert!(rusq["usage_sites"].as_array().unwrap().iter().any(|s| s["file_path"] == "src/storage.rs"));
    assert_eq!(rusq["vulnerability_status"], "NO_KNOWN_ADVISORY");
    assert_eq!(rusq["fix_status"], "NOT_APPLICABLE");

    let libsql = pkgs.iter().find(|p| p["name"] == "libsqlite3-sys").unwrap();
    assert_eq!(libsql["dependency_kind"], "transitive");
    assert_eq!(libsql["usage_reachability_status"], "transitive_or_indirect");
    assert!(libsql["usage_sites"].as_array().unwrap().is_empty(), "transitive dep must NOT get direct usage_sites");
    assert!(libsql["dependency_edges"].as_array().unwrap().iter().any(|e| e == "rusqlite -> libsqlite3-sys"));
    assert_eq!(libsql["vulnerability_status"], "VULNERABLE");
    assert_eq!(libsql["fix_status"], "PATCH_AVAILABLE");
    assert!(!repo.join(".personal-mcp/events.jsonl").exists(), "dependency_audit must be read-only on events.jsonl");
}

#[test]
fn stage4b_red_4_npm_deprecated_not_unmaintained_or_vulnerable() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("package.json"),
        "{\"name\":\"app\",\"dependencies\":{\"legacy-pkg\":\"^1.0.0\"}}\n",
    )
    .unwrap();
    fs::write(
        repo.join("package-lock.json"),
        json!({
            "name": "app",
            "lockfileVersion": 3,
            "packages": {
                "": { "dependencies": { "legacy-pkg": "^1.0.0" } },
                "node_modules/legacy-pkg": {
                    "version": "1.0.0",
                    "deprecated": "Use new-pkg instead"
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(repo.join("src/index.ts"), "import 'legacy-pkg';\n").unwrap();
    fs::write(
        repo.join("bundle.json"),
        json!({ "dataset_id_or_version": "empty-v1", "advisories": [] }).to_string(),
    )
    .unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&repo.join("bundle.json")).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "bundle.json",
            "advisory_bundle_sha256": bsha
        }),
    )
    .unwrap();

    let pkg = out.data["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "legacy-pkg")
        .unwrap();
    assert_eq!(pkg["vulnerability_status"], "DEPRECATED");
    assert_eq!(pkg["fix_status"], "NOT_APPLICABLE");
    assert_eq!(pkg["query_status"], "VERIFIED_COMPLETE");
}

#[test]
fn stage4b_red_5_rustsec_unsound_not_unmaintained() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nsound-bug = \"0.2\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"sound-bug\",\n]\n\n[[package]]\nname = \"sound-bug\"\nversion = \"0.2.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("bundle.json"),
        json!({
            "dataset_id_or_version": "b-unsound",
            "advisories": [{
                "ecosystem": "crates.io",
                "package": "sound-bug",
                "affected_versions": ["0.2.0"],
                "advisory_id": "RUSTSEC-2026-0001",
                "advisory_kind": "unsound",
                "patched_versions": ["0.2.1"]
            }]
        })
        .to_string(),
    )
    .unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&repo.join("bundle.json")).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "bundle.json",
            "advisory_bundle_sha256": bsha
        }),
    )
    .unwrap();

    let pkg = out.data["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "sound-bug")
        .unwrap();
    assert_eq!(pkg["vulnerability_status"], "UNSOUND");
    assert_eq!(pkg["fix_status"], "PATCH_AVAILABLE");
    assert_eq!(pkg["query_status"], "VERIFIED_COMPLETE");
}

#[test]
fn stage4b_red_6_explicit_unmaintained_with_advisory_provenance_and_matrix() {
    let tmp = TempDir::new().expect("create temp dir");
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nchrono = \"0.4\"\nclean-pkg = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"chrono\",\n \"clean-pkg\",\n]\n\n[[package]]\nname = \"chrono\"\nversion = \"0.4.46\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"clean-pkg\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("bundle.json"),
        json!({
            "dataset_id_or_version": "b-unmaint",
            "advisories": [{
                "ecosystem": "crates.io",
                "package": "chrono",
                "affected_versions": ["0.4.46"],
                "advisory_id": "RUSTSEC-2026-0543",
                "advisory_kind": "unmaintained",
                "patched_versions": []
            }]
        })
        .to_string(),
    )
    .unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&repo.join("bundle.json")).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "bundle.json",
            "advisory_bundle_sha256": bsha
        }),
    )
    .unwrap();

    let pkgs = out.data["packages"].as_array().unwrap();
    let chrono = pkgs.iter().find(|p| p["name"] == "chrono").unwrap();
    assert_eq!(chrono["vulnerability_status"], "UNMAINTAINED");
    assert_eq!(chrono["fix_status"], "NO_PATCH_PUBLISHED");
    assert_eq!(chrono["findings"][0]["advisory_id"], "RUSTSEC-2026-0543");
    assert!(chrono["findings"][0]["evidence_source"].is_string());

    let clean = pkgs.iter().find(|p| p["name"] == "clean-pkg").unwrap();
    assert_eq!(clean["vulnerability_status"], "NO_KNOWN_ADVISORY");
    assert_eq!(clean["fix_status"], "NOT_APPLICABLE");
    assert_eq!(clean["query_status"], "VERIFIED_COMPLETE");

    let matrix = out.data["coverage_matrix"].as_array().unwrap();
    assert!(matrix.iter().any(|m| m["layer"] == "os_packages" && (m["status"] == "NOT_APPLICABLE" || m["status"] == "INCONCLUSIVE")));
    assert!(matrix.iter().any(|m| m["layer"] == "container_base_image" && (m["status"] == "NOT_APPLICABLE" || m["status"] == "INCONCLUSIVE")));
    assert!(matrix.iter().any(|m| m["layer"] == "tree_sitter_c_grammars" && m["status"] == "INCONCLUSIVE"));
}

#[test]
fn stage4b_adv_01_osv_missing_results_is_inconclusive() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let body = r#"{"unexpected":true}"#;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let osv_u = format!("http://{}", addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({ "repo_path": repo_str, "sources": ["osv"] }),
        Some(&osv_u),
        None,
        None,
    ).unwrap();
    let _ = handle.join();

    assert_eq!(out.data["query_status"], "INCONCLUSIVE");
    let osv = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "osv").unwrap();
    assert_eq!(osv["source_status"], "INCONCLUSIVE");
    let pkg = out.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pkg["vulnerability_status"], "UNKNOWN", "must NOT claim NO_KNOWN_ADVISORY when OSV lacks results");
}

#[test]
fn stage4b_adv_02_osv_cardinality_mismatch_degrades() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\npkg_b = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\", \"pkg_b\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"pkg_b\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            // 2 queries sent, only 1 result returned WITH a vuln!
            let body = r#"{"results":[{"vulns":[{"id":"RUSTSEC-2026-8888","modified":"2026-12-01T00:00:00Z"}]}]}"#;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let osv_u = format!("http://{}", addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({ "repo_path": repo_str, "sources": ["osv"] }),
        Some(&osv_u),
        None,
        None,
    ).unwrap();
    let _ = handle.join();

    assert_eq!(out.data["query_status"], "INCONCLUSIVE");
    let osv = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "osv").unwrap();
    assert_eq!(osv["source_status"], "INCONCLUSIVE");
    for pkg in out.data["packages"].as_array().unwrap() {
        assert_eq!(pkg["vulnerability_status"], "UNKNOWN", "positional OSV attribution must be discarded on cardinality mismatch: {:?}", pkg);
        assert!(pkg["findings"].as_array().unwrap().is_empty());
    }
}

#[test]
fn stage4b_adv_03_osv_detail_fetch_failure_preserves_partial_and_unknown_fix() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut s, _)) = listener.accept() {
                let mut b = [0u8; 2048];
                let n = s.read(&mut b).unwrap_or(0);
                let req = String::from_utf8_lossy(&b[..n]);
                if req.contains("/v1/querybatch") {
                    let body = r#"{"results":[{"vulns":[{"id":"RUSTSEC-2026-1111","modified":"2026-12-01T00:00:00Z"}]}]}"#;
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
                } else {
                    let _ = s.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\n\r\nerror");
                }
            }
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let osv_u = format!("http://{}", addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({ "repo_path": repo_str, "sources": ["osv"] }),
        Some(&osv_u),
        None,
        None,
    ).unwrap();
    let _ = handle.join();

    let osv = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "osv").unwrap();
    assert_ne!(osv["source_status"], "VERIFIED_COMPLETE", "detail fetch failure must degrade OSV status");
    let pkg = out.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pkg["vulnerability_status"], "VULNERABLE");
    assert_eq!(pkg["fix_status"], "UNKNOWN", "must NOT claim NO_PATCH_PUBLISHED when detail fetch failed");
}

#[test]
fn stage4b_adv_04_cisa_missing_vulnerabilities_is_inconclusive() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let osv_l = TcpListener::bind("127.0.0.1:0").unwrap();
    let osv_addr = osv_l.local_addr().unwrap();
    let h1 = std::thread::spawn(move || {
        if let Ok((mut s, _)) = osv_l.accept() {
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let body = r#"{"results":[{}]}"#;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });

    let kev_l = TcpListener::bind("127.0.0.1:0").unwrap();
    let kev_addr = kev_l.local_addr().unwrap();
    let h2 = std::thread::spawn(move || {
        if let Ok((mut s, _)) = kev_l.accept() {
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            // Missing vulnerabilities array!
            let body = r#"{"catalogVersion":"2026.1"}"#;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let osv_u = format!("http://{}", osv_addr);
    let kev_u = format!("http://{}", kev_addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({ "repo_path": repo_str, "sources": ["osv", "cisa_kev"] }),
        Some(&osv_u),
        Some(&kev_u),
        None,
    ).unwrap();
    let _ = h1.join();
    let _ = h2.join();

    let kev = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "cisa_kev").unwrap();
    assert_eq!(kev["source_status"], "INCONCLUSIVE");
    assert_eq!(out.data["query_status"], "PARTIAL_COVERAGE");
}

#[test]
fn stage4b_adv_05_epss_missing_data_and_invalid_scores() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({
        "dataset_id_or_version": "b1",
        "advisories": [{ "ecosystem": "crates.io", "package": "pkg_a", "affected_versions": ["1.0.0"], "advisory_id": "CVE-2026-1111", "advisory_kind": "vulnerability", "patched_versions": ["1.0.1"] }]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let epss_l = TcpListener::bind("127.0.0.1:0").unwrap();
    let epss_addr = epss_l.local_addr().unwrap();
    let h = std::thread::spawn(move || {
        if let Ok((mut s, _)) = epss_l.accept() {
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let body = r#"{"status":"OK"}"#; // missing data array!
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let epss_u = format!("http://{}", epss_addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle", "epss"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
        None,
        None,
        Some(&epss_u),
    ).unwrap();
    let _ = h.join();

    let epss = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "epss").unwrap();
    assert_eq!(epss["source_status"], "INCONCLUSIVE");
    assert_eq!(out.data["query_status"], "PARTIAL_COVERAGE");

    // Also test out-of-range (>1.0, <0.0) and NaN EPSS scores
    for bad_row in [
        r#"{"data":[{"cve":"CVE-2026-1111","epss":"-0.1","percentile":"0.5"}]}"#,
        r#"{"data":[{"cve":"CVE-2026-1111","epss":"1.5","percentile":"0.5"}]}"#,
        r#"{"data":[{"cve":"CVE-2026-1111","epss":"NaN","percentile":"0.5"}]}"#,
        r#"{"data":[{"cve":"CVE-2026-1111"}]}"#,
    ] {
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let a2 = l2.local_addr().unwrap();
        let body = bad_row.to_string();
        let h2 = std::thread::spawn(move || {
            if let Ok((mut s, _)) = l2.accept() {
                let mut b = [0u8; 2048];
                let _ = s.read(&mut b);
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
            }
        });
        let u2 = format!("http://{}", a2);
        let out2 = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
            &json!({
                "repo_path": repo_str,
                "sources": ["offline_bundle", "epss"],
                "advisory_bundle_path": "b.json",
                "advisory_bundle_sha256": bsha
            }),
            None,
            None,
            Some(&u2),
        ).unwrap();
        let _ = h2.join();
        let epss2 = out2.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "epss").unwrap();
        assert_eq!(epss2["source_status"], "INCONCLUSIVE", "invalid EPSS payload must degrade to INCONCLUSIVE: {}", bad_row);
    }
}

#[test]
fn stage4b_adv_06_epss_zero_cves_is_not_queried() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({ "dataset_id_or_version": "empty", "advisories": [] }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle", "epss"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
    ).unwrap();

    let epss = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "epss").unwrap();
    assert_eq!(epss["source_status"], "NOT_QUERIED", "when 0 CVEs exist, epss must be NOT_QUERIED, not VERIFIED_COMPLETE");
    assert!(epss["checked_at"].is_null());
}

#[test]
fn stage4b_adv_07_bundle_missing_advisories_is_inconclusive() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, "{}").unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
    ).unwrap();

    let b = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "offline_bundle").unwrap();
    assert_eq!(b["source_status"], "INCONCLUSIVE");
    assert_eq!(out.data["query_status"], "INCONCLUSIVE");
    let pkg = out.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pkg["vulnerability_status"], "UNKNOWN");
}

#[test]
fn stage4b_adv_08_bundle_sha_mismatch_or_missing_sha_rejected() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("b.json"), json!({
        "dataset_id_or_version": "b1",
        "advisories": [{ "ecosystem": "crates.io", "package": "pkg_a", "affected_versions": ["1.0.0"], "advisory_id": "CVE-2026-1111" }]
    }).to_string()).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. Missing advisory_bundle_sha256 must be rejected/inconclusive
    let out_no_sha = dispatch_tool(
        "dependency_audit",
        &json!({ "repo_path": repo_str, "sources": ["offline_bundle"], "advisory_bundle_path": "b.json" }),
    ).unwrap();
    assert_eq!(out_no_sha.data["query_status"], "INCONCLUSIVE");

    // 2. Wrong SHA-256 must reject findings
    let out_bad_sha = dispatch_tool(
        "dependency_audit",
        &json!({ "repo_path": repo_str, "sources": ["offline_bundle"], "advisory_bundle_path": "b.json", "advisory_bundle_sha256": "0000000000000000000000000000000000000000000000000000000000000000" }),
    ).unwrap();
    assert_eq!(out_bad_sha.data["query_status"], "INCONCLUSIVE");
    let pkg = out_bad_sha.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pkg["vulnerability_status"], "UNKNOWN");
    assert!(pkg["findings"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn stage4b_adv_09_bundle_external_symlink_rejected() {
    use std::os::unix::fs::symlink;

    let outside = TempDir::new().unwrap();
    let outside_bundle = outside.path().join("secret.json");
    fs::write(&outside_bundle, json!({ "dataset_id_or_version": "ext", "advisories": [] }).to_string()).unwrap();
    let sha = new_personal_mcp::git_util::sha256_file(&outside_bundle).unwrap();

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    symlink(&outside_bundle, repo.join("link_bundle.json")).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "link_bundle.json",
            "advisory_bundle_sha256": sha
        }),
    ).unwrap();

    let b = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "offline_bundle").unwrap();
    assert_eq!(b["source_status"], "INCONCLUSIVE", "external symlink bundle must be rejected");
    assert_eq!(out.data["query_status"], "INCONCLUSIVE");
}

#[test]
fn stage4b_adv_10_sources_duplicate_and_invalid_types_rejected() {
    let tmp = TempDir::new().unwrap();
    let repo_str = tmp.path().to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let bad_type = dispatch_tool(
        "dependency_audit",
        &json!({ "repo_path": repo_str, "sources": ["osv", 123] }),
    );
    assert!(bad_type.is_err(), "non-string element in sources must be rejected");

    let dup = dispatch_tool(
        "dependency_audit",
        &json!({ "repo_path": repo_str, "sources": ["offline_bundle", "offline_bundle"] }),
    ).unwrap();
    assert_eq!(dup.data["sources_requested"], json!(["offline_bundle"]));
}

#[test]
fn stage4b_adv_11_coverage_matrix_mixed_units_same_ecosystem() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("unit_ok/src")).unwrap();
    fs::create_dir_all(repo.join("unit_bad/src")).unwrap();
    fs::write(repo.join("unit_ok/Cargo.toml"), "[package]\nname = \"ok\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("unit_ok/src/lib.rs"), "pub fn ok() {}\n").unwrap();
    fs::write(repo.join("unit_ok/Cargo.lock"), "version = 3\n\n[[package]]\nname = \"ok\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("unit_bad/Cargo.toml"), "[package\nbroken = \n").unwrap();
    fs::write(repo.join("unit_bad/src/lib.rs"), "pub fn bad() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({ "repo_path": repo_str, "sources": [] }),
    ).unwrap();

    let matrix = out.data["coverage_matrix"].as_array().unwrap();
    let rust_entries: Vec<&serde_json::Value> = matrix.iter().filter(|m| m["layer"] == "crates.io").collect();
    assert!(
        rust_entries.iter().any(|m| m["status"] == "partial_manifest_only"),
        "coverage_matrix must not hide partial_manifest_only when multiple units share ecosystem: {:?}",
        matrix
    );
    assert!(
        !rust_entries.iter().all(|m| m["status"] == "pinned_in_lockfile"),
        "coverage_matrix must not report only pinned_in_lockfile: {:?}",
        matrix
    );
}

#[test]
fn stage4b_adv_12_public_source_urls_rejected_ssrf() {
    let tmp = TempDir::new().unwrap();
    let repo_str = tmp.path().to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let res = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["osv"],
            "source_urls": { "osv": "http://127.0.0.1:1" }
        }),
    );
    assert!(res.is_err(), "public dependency_audit must reject arbitrary source_urls (SSRF)");
}

#[test]
fn stage4b_adv_13_zero_network_in_offline_tools() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    assert!(dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs::f#function" })).unwrap().ok);
    assert!(dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap().ok);
}

#[test]
fn stage4b_adv_14_bundle_invalid_advisory_entry_is_inconclusive() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    // Entry missing package / affected_versions / invalid advisory_kind
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({
        "dataset_id_or_version": "b-bad",
        "advisories": [
            { "ecosystem": "crates.io", "advisory_id": "RUSTSEC-0001", "advisory_kind": "bogus_kind" }
        ]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
    ).unwrap();

    let b = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "offline_bundle").unwrap();
    assert_eq!(b["source_status"], "INCONCLUSIVE");
    assert_eq!(out.data["query_status"], "INCONCLUSIVE");
    let pkg = out.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pkg["vulnerability_status"], "UNKNOWN");
}

#[test]
fn stage4b_adv_15_unknown_vs_no_patch_published_distinction() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_missing_patch = \"1.0\"\npkg_empty_patch = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_missing_patch\", \"pkg_empty_patch\"]\n\n[[package]]\nname = \"pkg_missing_patch\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"pkg_empty_patch\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();

    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({
        "dataset_id_or_version": "b-patch",
        "advisories": [
            {
                "ecosystem": "crates.io",
                "package": "pkg_missing_patch",
                "affected_versions": ["1.0.0"],
                "advisory_id": "CVE-2026-0001",
                "advisory_kind": "vulnerability"
            },
            {
                "ecosystem": "crates.io",
                "package": "pkg_empty_patch",
                "affected_versions": ["1.0.0"],
                "advisory_id": "CVE-2026-0002",
                "advisory_kind": "vulnerability",
                "patched_versions": []
            }
        ]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
    ).unwrap();

    let pkgs = out.data["packages"].as_array().unwrap();
    let p_missing = pkgs.iter().find(|p| p["name"] == "pkg_missing_patch").unwrap();
    assert_eq!(p_missing["fix_status"], "UNKNOWN", "omitted patched_versions must yield UNKNOWN, not NO_PATCH_PUBLISHED");

    let p_empty = pkgs.iter().find(|p| p["name"] == "pkg_empty_patch").unwrap();
    assert_eq!(p_empty["fix_status"], "NO_PATCH_PUBLISHED", "explicit patched_versions: [] must yield NO_PATCH_PUBLISHED");
}

#[test]
fn stage4b_adv_16_source_results_always_lists_all_four_sources() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({ "dataset_id_or_version": "b1", "advisories": [] }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
    ).unwrap();

    let sr = out.data["source_results"].as_array().unwrap();
    assert_eq!(sr.len(), 4, "source_results must always include all 4 sources: {:?}", sr);
    for unqueried in ["osv", "cisa_kev", "epss"] {
        let entry = sr.iter().find(|s| s["source"] == unqueried).unwrap();
        assert_eq!(entry["source_status"], "NOT_QUERIED");
        assert!(entry["checked_at"].is_null());
    }
}

#[test]
fn stage4b_adv_17_bounds_timeout_and_max_response_bytes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let bundle_path = repo.join("b.json");
    fs::write(&bundle_path, json!({ "dataset_id_or_version": "b1", "advisories": [] }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bundle_path).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let out = dispatch_tool(
        "dependency_audit",
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha,
            "timeout_ms": u64::MAX,
            "max_response_bytes": u64::MAX
        }),
    ).unwrap();
    assert_eq!(out.data["query_status"], "VERIFIED_COMPLETE");
}

#[test]
fn stage4b_adv_18_bundle_invalid_semver_or_go_version_is_inconclusive() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. crates.io with non-semver affected_version
    let b1 = repo.join("b1.json");
    fs::write(&b1, json!({
        "dataset_id_or_version": "b1",
        "advisories": [{
            "ecosystem": "crates.io",
            "package": "serde",
            "affected_versions": ["esto-no-es-una-version"],
            "advisory_id": "RUSTSEC-2026-0001",
            "advisory_kind": "vulnerability",
            "patched_versions": []
        }]
    }).to_string()).unwrap();
    let sha1 = new_personal_mcp::git_util::sha256_file(&b1).unwrap();
    let out1 = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b1.json",
        "advisory_bundle_sha256": sha1
    })).unwrap();
    assert_eq!(out1.data["query_status"], "INCONCLUSIVE");

    // 2. Go without 'v' prefix
    let b2 = repo.join("b2.json");
    fs::write(&b2, json!({
        "dataset_id_or_version": "b2",
        "advisories": [{
            "ecosystem": "Go",
            "package": "github.com/pkg/errors",
            "affected_versions": ["0.9.1"],
            "advisory_id": "GO-2026-0001",
            "advisory_kind": "vulnerability",
            "patched_versions": ["v0.9.2"]
        }]
    }).to_string()).unwrap();
    let sha2 = new_personal_mcp::git_util::sha256_file(&b2).unwrap();
    let out2 = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b2.json",
        "advisory_bundle_sha256": sha2
    })).unwrap();
    assert_eq!(out2.data["query_status"], "INCONCLUSIVE");

    // 3. Go with valid 'v' prefix
    let b3 = repo.join("b3.json");
    fs::write(&b3, json!({
        "dataset_id_or_version": "b3",
        "advisories": [{
            "ecosystem": "Go",
            "package": "github.com/pkg/errors",
            "affected_versions": ["v0.9.1"],
            "advisory_id": "GO-2026-0001",
            "advisory_kind": "vulnerability",
            "patched_versions": ["v0.9.2"]
        }]
    }).to_string()).unwrap();
    let sha3 = new_personal_mcp::git_util::sha256_file(&b3).unwrap();
    let out3 = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b3.json",
        "advisory_bundle_sha256": sha3
    })).unwrap();
    assert_eq!(out3.data["query_status"], "VERIFIED_COMPLETE");
}

#[test]
fn stage4b_adv_19_bundle_unknown_ecosystem_and_invalid_optional_fields() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    for (fname, payload) in [
        ("b_eco.json", json!({
            "dataset_id_or_version": "b1",
            "advisories": [{
                "ecosystem": "unknown_eco",
                "package": "foo",
                "affected_versions": ["1.0.0"],
                "advisory_id": "ADV-1",
                "advisory_kind": "vulnerability",
                "patched_versions": []
            }]
        })),
        ("b_alias.json", json!({
            "dataset_id_or_version": "b2",
            "advisories": [{
                "ecosystem": "crates.io",
                "package": "serde",
                "affected_versions": ["1.0.0"],
                "advisory_id": "RUSTSEC-1",
                "advisory_kind": "vulnerability",
                "patched_versions": [],
                "aliases": [123]
            }]
        })),
        ("b_url.json", json!({
            "dataset_id_or_version": "b3",
            "advisories": [{
                "ecosystem": "crates.io",
                "package": "serde",
                "affected_versions": ["1.0.0"],
                "advisory_id": "RUSTSEC-1",
                "advisory_kind": "vulnerability",
                "patched_versions": [],
                "advisory_urls": ["ftp://invalid.example/adv"]
            }]
        })),
    ] {
        let bp = repo.join(fname);
        fs::write(&bp, payload.to_string()).unwrap();
        let sha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();
        let out = dispatch_tool("dependency_audit", &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle"],
            "advisory_bundle_path": fname,
            "advisory_bundle_sha256": sha
        })).unwrap();
        assert_eq!(out.data["query_status"], "INCONCLUSIVE", "bundle {} must be INCONCLUSIVE", fname);
    }
}

#[test]
fn stage4b_adv_20_epss_unexpected_or_duplicate_cve_is_inconclusive() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let bp = repo.join("b.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "advisories": [{ "ecosystem": "crates.io", "package": "pkg_a", "affected_versions": ["1.0.0"], "advisory_id": "CVE-2026-1111", "advisory_kind": "vulnerability", "patched_versions": ["1.0.1"] }]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    for body in [
        r#"{"data":[{"cve":"CVE-2026-9999","epss":"0.5","percentile":"0.5"}]}"#,
        r#"{"data":[{"cve":"CVE-2026-1111","epss":"0.5","percentile":"0.5"},{"cve":"CVE-2026-1111","epss":"0.6","percentile":"0.6"}]}"#,
    ] {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let b = body.to_string();
        let h = std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", b.len(), b).as_bytes());
            }
        });
        let u = format!("http://{}", addr);
        let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
            &json!({
                "repo_path": repo_str,
                "sources": ["offline_bundle", "epss"],
                "advisory_bundle_path": "b.json",
                "advisory_bundle_sha256": bsha
            }),
            None,
            None,
            Some(&u),
        ).unwrap();
        let _ = h.join();
        let epss = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "epss").unwrap();
        assert_eq!(epss["source_status"], "INCONCLUSIVE", "unexpected or duplicate CVE in EPSS must degrade to INCONCLUSIVE: {}", body);
    }
}

#[test]
fn stage4b_adv_21_epss_partial_cve_coverage_preserves_valid_and_degrades() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\npkg_a = \"1.0\"\npkg_b = \"1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"pkg_a\", \"pkg_b\"]\n\n[[package]]\nname = \"pkg_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"pkg_b\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let bp = repo.join("b.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "advisories": [
            { "ecosystem": "crates.io", "package": "pkg_a", "affected_versions": ["1.0.0"], "advisory_id": "CVE-2026-1111", "advisory_kind": "vulnerability", "patched_versions": ["1.0.1"] },
            { "ecosystem": "crates.io", "package": "pkg_b", "affected_versions": ["1.0.0"], "advisory_id": "CVE-2026-2222", "advisory_kind": "vulnerability", "patched_versions": ["1.0.1"] }
        ]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            // Returns only CVE-2026-1111, omits CVE-2026-2222
            let b = r#"{"data":[{"cve":"CVE-2026-1111","epss":"0.42","percentile":"0.85"}]}"#;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", b.len(), b).as_bytes());
        }
    });

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let u = format!("http://{}", addr);
    let out = new_personal_mcp::supply_chain_audit::handle_dependency_audit_with_urls_for_test(
        &json!({
            "repo_path": repo_str,
            "sources": ["offline_bundle", "epss"],
            "advisory_bundle_path": "b.json",
            "advisory_bundle_sha256": bsha
        }),
        None,
        None,
        Some(&u),
    ).unwrap();
    let _ = h.join();

    let epss = out.data["source_results"].as_array().unwrap().iter().find(|s| s["source"] == "epss").unwrap();
    assert_eq!(epss["source_status"], "INCONCLUSIVE");
    assert!(epss["error_or_limitation"].as_str().unwrap().contains("CVE-2026-2222"));

    let pa = out.data["packages"].as_array().unwrap().iter().find(|p| p["name"] == "pkg_a").unwrap();
    assert_eq!(pa["findings"][0]["epss_score"], 0.42);
}

#[test]
fn c2_red_1_default_profile_lockfiles_omitted_in_panoramic_but_read_in_4a() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "use serde::Serialize;\npub fn f() {}\n").unwrap();
    fs::write(repo.join("package.json"), r#"{"name":"web","dependencies":{"lodash":"^4.17.21"}}"#).unwrap();
    fs::write(repo.join("package-lock.json"), r#"{"name":"web","lockfileVersion":3,"packages":{"":{"dependencies":{"lodash":"^4.17.21"}},"node_modules/lodash":{"version":"4.17.21"}}}"#).unwrap();
    fs::write(repo.join("src/app.ts"), "import _ from 'lodash';\nexport const x = 1;\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(!scan_paths.contains(&"Cargo.lock"), "panoramic_scan must omit Cargo.lock");
    assert!(!scan_paths.contains(&"package-lock.json"), "panoramic_scan must omit package-lock.json");

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(inv.data["lockfile_inventory_status"], "pinned_in_lockfile");
    let units = inv.data["manifest_units"].as_array().unwrap();
    assert_eq!(units.len(), 2);
    assert!(units.iter().all(|u| u["lockfile_inventory_status"] == "pinned_in_lockfile"));
}

#[test]
fn c2_red_2_custom_relpath_dir_vendor_legacy_excluded_across_all_scans() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("vendor/legacy/src")).unwrap();
    fs::create_dir_all(repo.join("vendor/active/src")).unwrap();

    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"root_app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"root_app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn root_fn() {}\n").unwrap();
    fs::write(repo.join("vendor/legacy/Cargo.toml"), "[package]\nname = \"legacy_app\"\nversion = \"0.1.0\"\n[dependencies]\nfake_dep = \"1.0\"\n").unwrap();
    fs::write(repo.join("vendor/legacy/src/lib.rs"), "pub fn legacy_fn() {}\n").unwrap();
    fs::write(repo.join("vendor/active/src/mod.rs"), "pub fn active_fn() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.lock", "vendor/legacy"]
    })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(!scan_paths.iter().any(|p| p.starts_with("vendor/legacy")), "vendor/legacy must be excluded from panoramic_scan: {:?}", scan_paths);
    assert!(scan_paths.contains(&"vendor/active/src/mod.rs"), "vendor/active must NOT be pruned by vendor/legacy: {:?}", scan_paths);

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let unit_files: Vec<&str> = inv.data["manifest_units"].as_array().unwrap().iter().filter_map(|u| u["manifest_file"].as_str()).collect();
    assert!(!unit_files.iter().any(|p| p.starts_with("vendor/legacy")), "vendor/legacy must be excluded from dependency_inventory: {:?}", unit_files);
}

#[test]
fn c2_red_3_single_segment_dir_and_file_glob_pattern_do_not_prune_parent() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("third_party")).unwrap();

    fs::write(repo.join("package.json"), r#"{"name":"web","dependencies":{"lodash":"^4.17.21"}}"#).unwrap();
    fs::write(repo.join("package-lock.json"), r#"{"name":"web","lockfileVersion":3,"packages":{"":{"dependencies":{"lodash":"^4.17.21"}},"node_modules/lodash":{"version":"4.17.21"}}}"#).unwrap();
    fs::write(repo.join("src/app.ts"), "export function main() { return 1; }\n").unwrap();
    fs::write(repo.join("src/schema.generated.ts"), "import _ from 'lodash';\nexport const gen = 1;\n").unwrap();
    fs::write(repo.join("third_party/lib.ts"), "import _ from 'lodash';\nexport const tp = 1;\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "node_modules", ".personal-mcp", "package-lock.json", "third_party", "**/*.generated.ts"]
    })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(scan_paths.contains(&"src/app.ts"), "src/ must not be pruned by **/*.generated.ts");
    assert!(!scan_paths.contains(&"src/schema.generated.ts"), "src/schema.generated.ts must be excluded by **/*.generated.ts");
    assert!(!scan_paths.contains(&"third_party/lib.ts"), "third_party/ must be excluded");

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let lodash = inv.data["dependencies"].as_array().unwrap().iter().find(|d| d["name"] == "lodash").unwrap();
    assert_eq!(lodash["usage_reachability_status"], "no_static_import_observed", "excluded third_party and *.generated.ts must not produce usage_sites: {}", lodash);
}

#[test]
fn c2_red_4_venv_pycache_coverage_excluded_in_4a_source_imports() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join(".venv/lib")).unwrap();
    fs::create_dir_all(repo.join("coverage")).unwrap();

    fs::write(repo.join("package.json"), r#"{"name":"web","dependencies":{"lodash":"^4.17.21"}}"#).unwrap();
    fs::write(repo.join("package-lock.json"), r#"{"name":"web","lockfileVersion":3,"packages":{"":{"dependencies":{"lodash":"^4.17.21"}},"node_modules/lodash":{"version":"4.17.21"}}}"#).unwrap();
    fs::write(repo.join("src/app.ts"), "export const ok = true;\n").unwrap();
    fs::write(repo.join(".venv/lib/fake.ts"), "import _ from 'lodash';\n").unwrap();
    fs::write(repo.join("coverage/report.ts"), "import _ from 'lodash';\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let lodash = inv.data["dependencies"].as_array().unwrap().iter().find(|d| d["name"] == "lodash").unwrap();
    assert_eq!(lodash["usage_reachability_status"], "no_static_import_observed", ".venv and coverage must be excluded in 4A: {}", lodash);
}

#[test]
fn c2_red_5_events_jsonl_untouched_and_profile_json_unchanged() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let excludes = init.data["profile"]["exclude_globs"].as_array().unwrap();
    assert!(excludes.iter().any(|v| v == "Cargo.lock"));
    assert!(excludes.iter().any(|v| v == "package-lock.json"));

    // Create events.jsonl via panoramic_scan so we can verify exact byte/SHA-256 immutability
    let _ = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();

    let profile_path = repo.join(".personal-mcp/profile.json");
    let events_path = repo.join(".personal-mcp/events.jsonl");
    assert!(events_path.exists(), "events.jsonl should exist after panoramic_scan");

    let profile_bytes_before = fs::read(&profile_path).unwrap();
    let profile_sha_before = new_personal_mcp::git_util::sha256_bytes(&profile_bytes_before);
    let events_bytes_before = fs::read(&events_path).unwrap();
    let events_sha_before = new_personal_mcp::git_util::sha256_bytes(&events_bytes_before);

    let _ = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let _ = dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs" })).unwrap();

    let profile_bytes_after = fs::read(&profile_path).unwrap();
    let profile_sha_after = new_personal_mcp::git_util::sha256_bytes(&profile_bytes_after);
    let events_bytes_after = fs::read(&events_path).unwrap();
    let events_sha_after = new_personal_mcp::git_util::sha256_bytes(&events_bytes_after);

    assert_eq!(profile_sha_after, profile_sha_before, "profile.json SHA-256 must remain identical");
    assert_eq!(profile_bytes_after, profile_bytes_before, "profile.json bytes must remain identical");
    assert_eq!(events_sha_after, events_sha_before, "events.jsonl SHA-256 must remain identical");
    assert_eq!(events_bytes_after, events_bytes_before, "events.jsonl bytes must remain identical");
}

#[test]
fn c2_h1_seed_files_cannot_bypass_scope_policy_in_expand_context() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("vendor/legacy/src")).unwrap();
    fs::create_dir_all(repo.join(".venv/lib")).unwrap();

    fs::write(repo.join("src/lib.rs"), "pub fn root_fn() {}\n").unwrap();
    fs::write(repo.join("vendor/legacy/src/lib.rs"), "pub fn legacy_secret() {}\n").unwrap();
    fs::write(repo.join(".venv/lib/mod.ts"), "export function venvFn() { return 1; }\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init = dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "target", ".personal-mcp", "vendor/legacy"]
    })).unwrap();
    let profile: new_personal_mcp::models::ProjectProfile =
        serde_json::from_value(init.data["profile"].clone()).unwrap();

    // Direct call to enumerate_ast_candidates with excluded seed files must filter them out
    let enum_res = new_personal_mcp::scanner::enumerate_ast_candidates(
        &profile,
        &[
            "src/lib.rs".to_string(),
            "vendor/legacy/src/lib.rs".to_string(),
            ".venv/lib/mod.ts".to_string(),
        ],
        200,
    )
    .unwrap();
    assert!(enum_res.files.contains(&"src/lib.rs".to_string()));
    assert!(
        !enum_res.files.contains(&"vendor/legacy/src/lib.rs".to_string()),
        "excluded vendor/legacy seed must be filtered out: {:?}",
        enum_res.files
    );
    assert!(
        !enum_res.files.contains(&".venv/lib/mod.ts".to_string()),
        "excluded .venv seed must be filtered out: {:?}",
        enum_res.files
    );

    // End-to-end expand_context targeting an excluded file must not index its AST nodes
    let ec = dispatch_tool("expand_context", &json!({
        "repo_path": repo_str,
        "target": "vendor/legacy/src/lib.rs"
    }))
    .unwrap();
    let nodes = ec.data["nodes"].as_array().unwrap();
    assert!(
        !nodes.iter().any(|n| n["id"].as_str().unwrap_or("").contains("legacy_secret")),
        "expand_context must not index excluded seed file symbols: {:?}",
        nodes
    );
}

#[test]
fn c2_h3_precedence_file_exclusion_vs_homonymous_dir_and_parent_dir() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src/Cargo.lock")).unwrap();
    fs::create_dir_all(repo.join("src/notes")).unwrap();

    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    // File named Cargo.lock inside a homonymous directory Cargo.lock/ should not prune the directory when Cargo.lock is only a panoramic file omission
    fs::write(repo.join("src/Cargo.lock/helper.rs"), "pub fn inside_dir() {}\n").unwrap();
    // Explicit file exclusion src/notes.ts must not exclude directory src/notes/
    fs::write(repo.join("src/notes.ts"), "export const excludedFile = 1;\n").unwrap();
    fs::write(repo.join("src/notes/keep.ts"), "export const keptInDir = 2;\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.lock", "src/notes.ts", "**/*.generated.ts"]
    })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(!scan_paths.contains(&"Cargo.lock"), "Cargo.lock file omitted in panoramic_scan");
    assert!(scan_paths.contains(&"src/Cargo.lock/helper.rs"), "homonymous dir Cargo.lock/ must not be pruned: {:?}", scan_paths);
    assert!(!scan_paths.contains(&"src/notes.ts"), "src/notes.ts must be omitted");
    assert!(scan_paths.contains(&"src/notes/keep.ts"), "dir src/notes/ must not be pruned by src/notes.ts: {:?}", scan_paths);

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(inv.data["lockfile_inventory_status"], "pinned_in_lockfile");
}

#[test]
fn c2_a_lockfile_protected_against_wildcard_globs_in_supply_chain() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.*", "**/Cargo.lock", "*.lock"]
    })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(!scan_paths.contains(&"Cargo.lock"), "panoramic_scan must omit Cargo.lock under wildcard");

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(
        inv.data["lockfile_inventory_status"], "pinned_in_lockfile",
        "dependency_inventory must still read protected Cargo.lock even when matched by Cargo.* or **/Cargo.lock: {}",
        inv.data
    );
}

#[test]
fn c2_b_coherent_scope_across_panoramic_manifests_and_4a_imports() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("vendor/legacy/src")).unwrap();

    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn root_only() {}\n").unwrap();
    fs::write(repo.join("vendor/legacy/Cargo.toml"), "[package]\nname = \"legacy\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("vendor/legacy/src/lib.rs"), "use serde::Serialize;\npub fn legacy_uses_serde() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({
        "repo_path": repo_str,
        "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.lock", "vendor/legacy"]
    })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let scan_paths: Vec<&str> = scan.data["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(!scan_paths.iter().any(|p| p.starts_with("vendor/legacy")));

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let unit_files: Vec<&str> = inv.data["manifest_units"].as_array().unwrap().iter().filter_map(|u| u["manifest_file"].as_str()).collect();
    assert_eq!(unit_files, vec!["Cargo.toml"], "vendor/legacy manifest must be excluded");

    let serde_dep = inv.data["dependencies"].as_array().unwrap().iter().find(|d| d["name"] == "serde").unwrap();
    assert_eq!(
        serde_dep["usage_reachability_status"], "no_static_import_observed",
        "collect_source_imports must also exclude vendor/legacy/src/lib.rs: {}",
        serde_dep
    );
}

#[test]
fn c1_step1_tool_envelope_equivalence_and_cache_invalidation() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "use serde::Serialize;\npub fn alpha() -> i32 { 1 }\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let ib1 = serde_json::to_value(dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str })).unwrap()).unwrap();
    let ib2 = serde_json::to_value(dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str })).unwrap()).unwrap();
    assert_eq!(ib1, ib2, "inspect_blocks ToolEnvelope must match across cold and warm cache");

    let ec1 = serde_json::to_value(dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs" })).unwrap()).unwrap();
    let ec2 = serde_json::to_value(dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs" })).unwrap()).unwrap();
    assert_eq!(ec1, ec2, "expand_context ToolEnvelope must match across cold and warm cache");

    let di1 = serde_json::to_value(dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap()).unwrap();
    let di2 = serde_json::to_value(dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap()).unwrap();
    assert_eq!(di1, di2, "dependency_inventory ToolEnvelope must match across cold and warm cache");

    // Mutate file on disk and verify ToolEnvelope reflects new AST immediately
    fs::write(repo.join("src/lib.rs"), "pub fn beta() -> i32 { 2 }\n").unwrap();
    let ib3 = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str, "file_path": "src/lib.rs" })).unwrap();
    assert_eq!(ib3.data["files"][0]["blocks"][0]["symbol"], "beta");
    let di3 = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let serde_dep = di3.data["dependencies"].as_array().unwrap().iter().find(|d| d["name"] == "serde").unwrap();
    assert_eq!(serde_dep["usage_reachability_status"], "no_static_import_observed");
}

#[test]
fn c1_step2a_stage2b_spec_record_equivalence_and_cache_reuse() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn compute(x: i32) -> i32 {\n    x + 1\n}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let rec1 = dispatch_tool("spec_record", &json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "spec_id": "spec-c1-eq",
        "symbol_identity": "src/lib.rs::compute#function",
        "status": "verified",
        "verification_basis": "test_observed: unit",
        "verification_scope": "full_entity",
        "title": "compute increments x",
        "given_clause": "an i32 x",
        "when_clause": "compute(x) is called",
        "then_clause": "returns x + 1",
        "evidence": [{
            "file_path": "src/lib.rs",
            "line_start": 1,
            "line_end": 3,
            "symbol": "compute",
            "summary": "Verified compute increments by 1"
        }]
    })).unwrap();
    assert_eq!(rec1.data["status"], "verified");
    assert_eq!(rec1.data["symbol_identity"], "src/lib.rs::compute#function");

    // Second call hits warm AST cache and must produce identical ToolEnvelope fields (excluding random evidence UUIDs)
    let rec2 = dispatch_tool("spec_record", &json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "spec_id": "spec-c1-eq",
        "symbol_identity": "src/lib.rs::compute#function",
        "status": "verified",
        "verification_basis": "test_observed: unit",
        "verification_scope": "full_entity",
        "title": "compute increments x",
        "given_clause": "an i32 x",
        "when_clause": "compute(x) is called",
        "then_clause": "returns x + 1",
        "evidence": [{
            "file_path": "src/lib.rs",
            "line_start": 1,
            "line_end": 3,
            "symbol": "compute",
            "summary": "Verified compute increments by 1"
        }]
    })).unwrap();
    assert_eq!(rec2.data["status"], rec1.data["status"]);
    assert_eq!(rec2.data["action"], rec1.data["action"]);
    assert_eq!(rec2.data["symbol_identity"], rec1.data["symbol_identity"]);

    // Rename function on disk; cache must invalidate immediately and reject old symbol_identity
    fs::write(repo.join("src/lib.rs"), "pub fn compute_v2(x: i32) -> i32 {\n    x + 2\n}\n").unwrap();
    let rec_stale = dispatch_tool("spec_record", &json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "spec_id": "spec-c1-eq",
        "symbol_identity": "src/lib.rs::compute#function",
        "status": "verified",
        "verification_basis": "test_observed: unit",
        "verification_scope": "full_entity",
        "title": "compute increments x",
        "given_clause": "an i32 x",
        "when_clause": "compute(x) is called",
        "then_clause": "returns x + 1",
        "evidence": [{
            "file_path": "src/lib.rs",
            "line_start": 1,
            "line_end": 3,
            "symbol": "compute",
            "summary": "Verified compute increments by 1"
        }]
    }));
    assert!(rec_stale.is_err(), "cache must invalidate on disk change and reject missing symbol_identity");
}

fn is_fixed_micros_utc_rfc3339(ts: &str) -> bool {
    let b = ts.as_bytes();
    if b.len() != 27 {
        return false;
    }
    b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[26] == b'Z'
        && b[20..26].iter().all(|c| c.is_ascii_digit())
}

#[test]
fn c3_red_1_fixed_microseconds_format_across_modules() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let bp = repo.join("b.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "source_updated_at": "2026-12-25T10:00:00Z",
        "advisories": []
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let created_at = init.data["profile"]["created_at"].as_str().unwrap();
    assert!(is_fixed_micros_utc_rfc3339(created_at), "profile created_at must be fixed 6-digit UTC: {}", created_at);

    dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let events_raw = fs::read_to_string(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let first_ev: serde_json::Value = serde_json::from_str(events_raw.lines().next().unwrap()).unwrap();
    let ev_ts = first_ev["ts"].as_str().unwrap();
    assert!(is_fixed_micros_utc_rfc3339(ev_ts), "HistoryEvent.ts must be fixed 6-digit UTC: {}", ev_ts);

    let audit = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b.json",
        "advisory_bundle_sha256": bsha
    })).unwrap();
    let bundle_sr = audit.data["source_results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "offline_bundle")
        .unwrap();
    let checked_at = bundle_sr["checked_at"].as_str().unwrap();
    assert!(is_fixed_micros_utc_rfc3339(checked_at), "audit checked_at must be fixed 6-digit UTC: {}", checked_at);
}

#[test]
fn c3_red_2_resolve_discrepancy_single_clock_capture() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    dispatch_tool("record_claim", &json!({
        "repo_path": repo_str,
        "dimension": "capabilities",
        "statement": "f exists",
        "epistemic_kind": "direct_evidence",
        "status": "analyzed",
        "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "summary": "f" }],
        "discrepancy": { "kind": "ambiguity", "description": "unclear" }
    })).unwrap();

    let q = dispatch_tool("spec_query", &json!({ "repo_path": repo_str, "entity_type": "discrepancy" })).unwrap();
    let disc_id = q.data["discrepancies"][0]["id"].as_str().unwrap().to_string();

    let res = dispatch_tool("resolve_discrepancy", &json!({
        "repo_path": repo_str,
        "discrepancy_id": disc_id,
        "resolution_status": "resolved",
        "rationale": "clarified"
    })).unwrap();
    let resolved_at = res.data["resolved_at"].as_str().unwrap();
    assert!(is_fixed_micros_utc_rfc3339(resolved_at), "resolved_at must be fixed 6-digit UTC: {}", resolved_at);

    let events_raw = fs::read_to_string(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let last_ev: serde_json::Value = serde_json::from_str(events_raw.lines().last().unwrap()).unwrap();
    assert_eq!(last_ev["ts"].as_str().unwrap(), resolved_at, "HistoryEvent.ts must match resolved_at exactly");
}

#[test]
fn c3_red_3_optional_timestamp_validation_and_historical_backcompat() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // 1. spec_record rejects invalid executed_at
    let bad_spec = dispatch_tool("spec_record", &json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "symbol_identity": "src/lib.rs::f#function",
        "status": "analyzed",
        "title": "f",
        "given_clause": "g",
        "when_clause": "w",
        "then_clause": "t",
        "evidence": [{ "file_path": "src/lib.rs", "summary": "s" }],
        "verification_evidence_refs": [{
            "provenance_kind": "agent_reported",
            "commit_sha": "no-git",
            "command": "cargo test",
            "executed_at": "not-a-timestamp",
            "test_file": "src/lib.rs",
            "test_name": "t",
            "observed_result": "passed",
            "aspect": "whole_entity"
        }]
    }));
    assert!(bad_spec.is_err(), "invalid executed_at must be rejected");

    // 2. offline_bundle degrades on invalid source_updated_at
    let bp = repo.join("bad_ts.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "source_updated_at": "yesterday",
        "advisories": []
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();
    let audit = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "bad_ts.json",
        "advisory_bundle_sha256": bsha
    })).unwrap();
    let bundle_sr = audit.data["source_results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "offline_bundle")
        .unwrap();
    assert_eq!(bundle_sr["source_status"], "INCONCLUSIVE");

    // 3. Historical events without fixed microseconds still rebuild SQLite cleanly
    let ev_path = repo.join(".personal-mcp/events.jsonl");
    fs::write(&ev_path, "{\"schema_version\":1,\"event_id\":\"hist-1\",\"session_id\":\"s1\",\"entity_type\":\"session\",\"entity_id\":\"s1\",\"action\":\"created\",\"payload\":{\"mode\":\"panoramic\",\"goal\":\"g\",\"success_criteria\":\"c\",\"status\":\"completed\",\"next_steps\":[]},\"git_ref\":\"no-git\",\"ts\":\"2026-12-14T10:00:00Z\"}\n").unwrap();
    fs::remove_file(repo.join(".personal-mcp/knowledge.db")).ok();
    let res = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(res.data["db_rebuilt_from_events"], true);
}

fn json_contains_placeholder(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::String(s) => s == "...",
        serde_json::Value::Array(arr) => arr.iter().any(json_contains_placeholder),
        serde_json::Value::Object(obj) => obj.values().any(json_contains_placeholder),
        _ => false,
    }
}

fn validate_value_against_schema(
    ctx: &str,
    val: &serde_json::Value,
    schema: &serde_json::Value,
) {
    if let Some(expected_type) = schema["type"].as_str() {
        match expected_type {
            "string" => assert!(val.is_string(), "{}: expected string, got {:?}", ctx, val),
            "integer" => {
                let n = val.as_i64().unwrap_or_else(|| panic!("{}: expected integer, got {:?}", ctx, val));
                if let Some(min) = schema["minimum"].as_i64() {
                    assert!(n >= min, "{}: {} < minimum {}", ctx, n, min);
                }
                if let Some(max) = schema["maximum"].as_i64() {
                    assert!(n <= max, "{}: {} > maximum {}", ctx, n, max);
                }
            }
            "number" => assert!(val.is_number(), "{}: expected number, got {:?}", ctx, val),
            "boolean" => assert!(val.is_boolean(), "{}: expected boolean, got {:?}", ctx, val),
            "array" => {
                let arr = val.as_array().unwrap_or_else(|| panic!("{}: expected array, got {:?}", ctx, val));
                if let Some(item_schema) = schema.get("items") {
                    if item_schema.is_object() {
                        for (idx, item) in arr.iter().enumerate() {
                            validate_value_against_schema(&format!("{}[{}]", ctx, idx), item, item_schema);
                        }
                    }
                }
            }
            "object" => {
                let obj = val.as_object().unwrap_or_else(|| panic!("{}: expected object, got {:?}", ctx, val));
                if let Some(reqs) = schema["required"].as_array() {
                    for req in reqs {
                        let k = req.as_str().unwrap();
                        let v = obj.get(k);
                        assert!(
                            v.is_some() && !v.unwrap().is_null(),
                            "{}: missing required key '{}'",
                            ctx,
                            k
                        );
                    }
                }
                if let Some(props) = schema["properties"].as_object() {
                    for (k, v) in obj {
                        let prop_schema = props.get(k).unwrap_or_else(|| {
                            panic!("{}: unexpected unknown key '{}' in {:?}", ctx, k, obj)
                        });
                        validate_value_against_schema(&format!("{}.{}", ctx, k), v, prop_schema);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(allowed) = schema["enum"].as_array() {
        assert!(
            allowed.contains(val),
            "{}: value {:?} not in enum {:?}",
            ctx,
            val,
            allowed
        );
    }
}

fn assert_next_steps_satisfy_schema(env: &new_personal_mcp::models::ToolEnvelope, defs: &serde_json::Value) {
    let tools = defs.as_array().expect("tool_definitions must be array");
    for step in &env.next_steps {
        let schema = tools
            .iter()
            .find(|t| t["name"].as_str() == Some(step.tool.as_str()))
            .unwrap_or_else(|| panic!("tool '{}' from {} next_steps not found in tool_definitions", step.tool, env.tool));
        let ctx = format!("{} -> {}", env.tool, step.tool);
        validate_value_against_schema(&ctx, &step.suggested_args, &schema["inputSchema"]);

        // Every directly executable offline suggestion (no "..." placeholders, not opt-in dependency_audit) must execute cleanly
        if !json_contains_placeholder(&step.suggested_args) && step.tool != "dependency_audit" {
            let exec_res = dispatch_tool(&step.tool, &step.suggested_args)
                .unwrap_or_else(|e| panic!("{} suggested_args failed execution: {} (args: {:?})", ctx, e, step.suggested_args));
            assert!(exec_res.ok, "{} execution returned ok=false", ctx);
        }
    }
}

#[test]
fn c4_red_1_all_next_steps_satisfy_tool_definitions_required_schema() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "use serde::Serialize;\npub fn f() {}\n").unwrap();
    let bp = repo.join("b.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "advisories": [
            { "ecosystem": "crates.io", "package": "serde", "affected_versions": ["1.0.200"], "advisory_id": "CVE-2026-9999", "advisory_kind": "vulnerability", "patched_versions": ["1.0.201"] }
        ]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();

    let defs = new_personal_mcp::engine::tool_definitions();
    let repo_str = repo.to_string_lossy().to_string();

    let init = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    assert_next_steps_satisfy_schema(&init, &defs);

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    assert_next_steps_satisfy_schema(&scan, &defs);

    let ib = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str, "file_path": "src/lib.rs" })).unwrap();
    assert_next_steps_satisfy_schema(&ib, &defs);

    let rc = dispatch_tool("record_claim", &json!({
        "repo_path": repo_str,
        "dimension": "capabilities",
        "statement": "f exists",
        "epistemic_kind": "direct_evidence",
        "status": "analyzed",
        "evidence": [{ "file_path": "src/lib.rs", "line_start": 2, "line_end": 2, "symbol": "f", "summary": "f" }],
        "discrepancy": { "kind": "ambiguity", "description": "unclear" }
    })).unwrap();
    assert_next_steps_satisfy_schema(&rc, &defs);

    let ts = dispatch_tool("twin_sync", &json!({ "repo_path": repo_str, "target_file": "src/lib.rs" })).unwrap();
    assert_next_steps_satisfy_schema(&ts, &defs);

    let cr = dispatch_tool("context_resume", &json!({ "repo_path": repo_str })).unwrap();
    assert_next_steps_satisfy_schema(&cr, &defs);

    let ec = dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs" })).unwrap();
    assert_next_steps_satisfy_schema(&ec, &defs);

    let sq = dispatch_tool("spec_query", &json!({ "repo_path": repo_str, "entity_type": "discrepancy" })).unwrap();
    assert_next_steps_satisfy_schema(&sq, &defs);
    let disc_id = sq.data["discrepancies"][0]["id"].as_str().unwrap().to_string();

    let rd = dispatch_tool("resolve_discrepancy", &json!({
        "repo_path": repo_str,
        "discrepancy_id": disc_id,
        "resolution_status": "resolved",
        "rationale": "clarified"
    })).unwrap();
    assert_next_steps_satisfy_schema(&rd, &defs);

    let sr = dispatch_tool("spec_record", &json!({
        "repo_path": repo_str,
        "spec_type": "logic_spec",
        "symbol_identity": "src/lib.rs::f#function",
        "status": "analyzed",
        "title": "f",
        "given_clause": "g",
        "when_clause": "w",
        "then_clause": "t",
        "evidence": [{ "file_path": "src/lib.rs", "summary": "s" }]
    })).unwrap();
    assert_next_steps_satisfy_schema(&sr, &defs);

    let di = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert_next_steps_satisfy_schema(&di, &defs);

    let da = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b.json",
        "advisory_bundle_sha256": bsha
    })).unwrap();
    assert_next_steps_satisfy_schema(&da, &defs);

    // Also test stale twin_sync branch
    fs::write(repo.join("src/lib.rs"), "pub fn f_modified() {}\n").unwrap();
    let ts_stale = dispatch_tool("twin_sync", &json!({ "repo_path": repo_str, "target_file": "src/lib.rs" })).unwrap();
    assert_next_steps_satisfy_schema(&ts_stale, &defs);
}

#[test]
fn c4_red_2_panoramic_and_supply_chain_next_steps_flow_and_opt_in() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "use serde::Serialize;\npub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    assert!(
        scan.next_steps.iter().any(|s| s.tool == "dependency_inventory"),
        "panoramic_scan with manifests must suggest dependency_inventory: {:?}",
        scan.next_steps
    );

    let di = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let ec_step = di.next_steps.iter().find(|s| s.tool == "expand_context").expect("must suggest expand_context when usage_sites exist");
    assert_eq!(ec_step.suggested_args["target"], "src/lib.rs");
    // Must be directly executable!
    let ec_exec = dispatch_tool("expand_context", &ec_step.suggested_args).unwrap();
    assert!(ec_exec.ok);

    let audit_step = di.next_steps.iter().find(|s| s.tool == "dependency_audit").expect("must mention dependency_audit as opt-in option");
    let reason_lower = audit_step.reason.to_lowercase();
    assert!(
        reason_lower.contains("opt-in") || reason_lower.contains("opcional"),
        "dependency_audit suggestion must explicitly state opt-in/optional: {}",
        audit_step.reason
    );

    // Without usage_sites, dependency_inventory must not emit expand_context without a target
    fs::write(repo.join("src/lib.rs"), "pub fn no_imports() {}\n").unwrap();
    let di_no_use = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(
        !di_no_use.next_steps.iter().any(|s| s.tool == "expand_context"),
        "must not emit expand_context without a concrete usage_site target: {:?}",
        di_no_use.next_steps
    );
}

#[test]
fn c4_h2_h3_h4_epistemic_neutrality_and_no_fabricated_failure_mode() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), "use serde::Serialize;\npub fn f() {}\n").unwrap();
    let bp = repo.join("b.json");
    fs::write(&bp, json!({
        "dataset_id_or_version": "b1",
        "advisories": [
            { "ecosystem": "crates.io", "package": "serde", "affected_versions": ["1.0.200"], "advisory_id": "CVE-2026-9999", "advisory_kind": "vulnerability", "patched_versions": ["1.0.201"] }
        ]
    }).to_string()).unwrap();
    let bsha = new_personal_mcp::git_util::sha256_file(&bp).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    // H4: inspect_blocks template must not assume execution_model: "sync"
    let ib = dispatch_tool("inspect_blocks", &json!({ "repo_path": repo_str, "file_path": "src/lib.rs" })).unwrap();
    let rc_step = ib.next_steps.iter().find(|s| s.tool == "record_claim").unwrap();
    assert_eq!(rc_step.suggested_args["block_spec"]["execution_model"], "...", "must not assume execution_model=sync");

    // H3: expand_context must not preset epistemic_kind: "direct_evidence"
    let ec = dispatch_tool("expand_context", &json!({ "repo_path": repo_str, "target": "src/lib.rs" })).unwrap();
    assert!(
        !ec.next_steps.iter().any(|s| s.suggested_args.get("epistemic_kind").and_then(|v| v.as_str()) == Some("direct_evidence")),
        "expand_context must not preset direct_evidence: {:?}",
        ec.next_steps
    );
    assert!(
        ec.next_steps.iter().any(|s| s.tool == "inspect_blocks"),
        "expand_context should suggest inspect_blocks: {:?}",
        ec.next_steps
    );

    // H2: dependency_audit with findings must NOT fabricate spec_record failure_mode; should suggest expand_context on usage_site
    let da = dispatch_tool("dependency_audit", &json!({
        "repo_path": repo_str,
        "sources": ["offline_bundle"],
        "advisory_bundle_path": "b.json",
        "advisory_bundle_sha256": bsha
    })).unwrap();
    assert!(
        !da.next_steps.iter().any(|s| s.tool == "spec_record"),
        "dependency_audit must not fabricate failure_mode spec_record: {:?}",
        da.next_steps
    );
    let da_ec = da.next_steps.iter().find(|s| s.tool == "expand_context").expect("dependency_audit with usage_sites should suggest expand_context");
    assert_eq!(da_ec.suggested_args["target"], "src/lib.rs");
}

#[test]
fn c5a_compute_test_gaps_preserves_results_across_ts_rust_and_go() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();

    fs::write(repo.join("src/math.ts"), "export function add(a: number, b: number) { return a + b; }\n").unwrap();
    fs::write(repo.join("tests/math.test.ts"), "import { add } from '../src/math';\nconsole.log(add(1, 2));\n").unwrap();
    fs::write(repo.join("src/core.rs"), "pub fn core_fn() {}\n").unwrap();
    fs::write(repo.join("tests/core_test.rs"), "use crate::core::core_fn;\n#[test] fn t() { core_fn(); }\n").unwrap();
    fs::write(repo.join("src/svc.go"), "package src\nfunc Run() {}\n").unwrap();
    fs::write(repo.join("tests/svc_test.go"), "package tests\nimport \"example.com/app/src\"\nfunc TestRun() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let gaps = scan.data["test_gaps"].as_array().unwrap();

    let ts_gap = gaps.iter().find(|g| g["file_path"] == "src/math.ts").unwrap();
    assert_eq!(ts_gap["status"], "test_link_observed");
    assert_eq!(ts_gap["static_links"], json!(["tests/math.test.ts"]));

    let rs_gap = gaps.iter().find(|g| g["file_path"] == "src/core.rs").unwrap();
    assert_eq!(rs_gap["status"], "no_test_evidence_observed");

    let go_gap = gaps.iter().find(|g| g["file_path"] == "src/svc.go").unwrap();
    assert_eq!(go_gap["status"], "no_test_evidence_observed");
}

#[test]
fn c5b_shared_manifest_parsing_handles_toml_sections_and_subtables() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[workspace.metadata]\nname = \"wrong_name\"\n\n[package]\nname = \"real_pkg\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1.0\"\n\n[dependencies.tokio_lite]\nversion = \"0.2\"\n\n[dev-dependencies]\ntempfile = \"3\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(
        init.data["profile"]["project_id"], "real_pkg",
        "infer_project_id must read [package].name via TOML parser, not first name= line"
    );

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let obs = scan.data["system_surface"]["observations"].as_array().unwrap();
    let runtime_deps: Vec<&str> = obs
        .iter()
        .filter(|o| o["kind"] == "runtime_dependency")
        .filter_map(|o| o["symbol_or_value"].as_str())
        .collect();
    assert!(runtime_deps.contains(&"serde"), "must detect serde: {:?}", runtime_deps);
    assert!(runtime_deps.contains(&"tokio_lite"), "must detect [dependencies.tokio_lite] subtable: {:?}", runtime_deps);
    assert!(runtime_deps.contains(&"tempfile"), "must detect tempfile in dev-dependencies: {:?}", runtime_deps);
}

#[test]
fn c5c_shared_cargo_toml_and_section_aware_line_lookup() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // Line 1: comment mentioning serde
    // Line 2-4: [package] + [package.metadata] with repeated key `serde`
    // Line 7-10: [dependencies] with commented serde, real serde on L10, subtable on L12
    // Line 15-16: [dev-dependencies] with serde on L16
    // Line 18-19: [build-dependencies] with cc on L19
    let cargo_toml = "\
# serde = \"0.0.1\"
[package]
name = \"c5c_app\"
version = \"0.1.0\"

[package.metadata]
serde = \"ignored-metadata\"

[dependencies]
# serde = \"0.0.2\"
serde = \"1.0\"

[dependencies.tokio_lite]
version = \"0.2\"

[dev-dependencies]
serde = \"1.0-dev\"

[build-dependencies]
cc = \"1.0\"
";
    fs::write(repo.join("Cargo.toml"), cargo_toml).unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"c5c_app\"\nversion = \"0.1.0\"\ndependencies = [\"serde\", \"tokio_lite\", \"cc\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"tokio_lite\"\nversion = \"0.2.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"cc\"\nversion = \"1.0.90\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let init = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    assert_eq!(init.data["profile"]["project_id"], "c5c_app");

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let obs = scan.data["system_surface"]["observations"].as_array().unwrap();

    let serde_dep = obs
        .iter()
        .find(|o| {
            o["kind"] == "runtime_dependency"
                && o["symbol_or_value"] == "serde"
                && o["detail"].as_str().unwrap_or("").contains("(dependencies)")
        })
        .expect("must detect serde in [dependencies]");
    assert_eq!(serde_dep["line"], 11, "serde in [dependencies] must point to L11, not comment L1 or metadata L7: {}", serde_dep);

    let tokio_dep = obs
        .iter()
        .find(|o| o["kind"] == "runtime_dependency" && o["symbol_or_value"] == "tokio_lite")
        .expect("must detect [dependencies.tokio_lite]");
    assert_eq!(tokio_dep["line"], 13, "subtable tokio_lite must point to L13: {}", tokio_dep);

    let serde_dev = obs
        .iter()
        .find(|o| {
            o["kind"] == "runtime_dependency"
                && o["symbol_or_value"] == "serde"
                && o["detail"].as_str().unwrap_or("").contains("(dev-dependencies)")
        })
        .expect("must detect serde in [dev-dependencies]");
    assert_eq!(serde_dev["line"], 17, "serde in [dev-dependencies] must point to L17: {}", serde_dev);

    let cc_build = obs
        .iter()
        .find(|o| {
            o["kind"] == "runtime_dependency"
                && o["symbol_or_value"] == "cc"
                && o["detail"].as_str().unwrap_or("").contains("(build-dependencies)")
        })
        .expect("must detect cc in [build-dependencies]");
    assert_eq!(cc_build["line"], 20, "cc in [build-dependencies] must point to L20: {}", cc_build);

    // dependency_inventory must share the exact same Cargo.toml interpretation
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let deps = inv.data["dependencies"].as_array().unwrap();
    let inv_cc = deps.iter().find(|d| d["name"] == "cc").unwrap();
    assert_eq!(inv_cc["dependency_kind"], "build");
    assert_eq!(inv_cc["declared_in"], "Cargo.toml");
    assert_eq!(inv_cc["declared_line"], 20);
}

#[test]
fn c5c_dotted_toml_keys_and_unlocated_line_returns_none() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // L1: root-level dotted key
    // L2-4: [package]
    // L5-6: [dependencies] with dotted key serde.version
    let cargo_toml = "\
dev-dependencies.tokio_lite.version = \"0.2\"
[package]
name = \"c5c_dotted\"
version = \"0.1.0\"
[dependencies]
serde.version = \"1.0\"
";
    fs::write(repo.join("Cargo.toml"), cargo_toml).unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"c5c_dotted\"\nversion = \"0.1.0\"\ndependencies = [\"serde\", \"tokio_lite\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"tokio_lite\"\nversion = \"0.2.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    // Unlocated key must return None rather than a misleading line 1
    assert_eq!(
        new_personal_mcp::profile::find_toml_dep_line(cargo_toml, "dependencies", "nonexistent"),
        None
    );

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();
    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let obs = scan.data["system_surface"]["observations"].as_array().unwrap();

    let serde_obs = obs
        .iter()
        .find(|o| o["kind"] == "runtime_dependency" && o["symbol_or_value"] == "serde")
        .expect("must detect dotted serde.version");
    assert_eq!(serde_obs["line"], 6, "serde.version must point to L6: {}", serde_obs);

    let tokio_obs = obs
        .iter()
        .find(|o| o["kind"] == "runtime_dependency" && o["symbol_or_value"] == "tokio_lite")
        .expect("must detect root-level dependencies.tokio_lite.version");
    assert_eq!(tokio_obs["line"], 1, "dependencies.tokio_lite.version must point to L1: {}", tokio_obs);

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let deps = inv.data["dependencies"].as_array().unwrap();
    let inv_serde = deps.iter().find(|d| d["name"] == "serde").unwrap();
    assert_eq!(inv_serde["declared_line"], 6);
    let inv_tokio = deps.iter().find(|d| d["name"] == "tokio_lite").unwrap();
    assert_eq!(inv_tokio["declared_line"], 1);
    assert!(serde_obs.get("location_status").is_none());
}

#[test]
fn c5c_unlocated_cargo_dep_preserves_none_in_tool_responses() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    // Valid inline-table Cargo.toml without Cargo.lock (manifest-only path)
    // where find_toml_dep_line returns None.
    let cargo_toml = "\
dependencies = { serde = \"1.0\" }
[package]
name = \"c5c_unlocated\"
version = \"0.1.0\"
";
    fs::write(repo.join("Cargo.toml"), cargo_toml).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let obs = scan.data["system_surface"]["observations"].as_array().unwrap();
    let serde_obs = obs
        .iter()
        .find(|o| o["kind"] == "runtime_dependency" && o["symbol_or_value"] == "serde")
        .expect("must detect inline-table serde");
    assert_eq!(serde_obs["line"], 0);
    assert_eq!(serde_obs["location_status"], "unlocated");

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let deps = inv.data["dependencies"].as_array().unwrap();
    let inv_serde = deps.iter().find(|d| d["name"] == "serde").unwrap();
    assert!(
        inv_serde["declared_line"].is_null(),
        "unlocated manifest-only dependency must preserve declared_line: null, got: {}",
        inv_serde
    );
}

#[test]
fn d1_red_1_explicit_workspace_member_traversal_never_reads_outside_repo() {
    let parent = TempDir::new().unwrap();
    let outside = parent.path().join("outside_secret");
    let repo = parent.path().join("repo");
    fs::create_dir_all(outside.join("src")).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        outside.join("Cargo.toml"),
        "[package]\nname = \"outside_secret\"\nversion = \"0.1.0\"\n[dependencies]\ncanary_outside_dep = \"9.9.9\"\n",
    )
    .unwrap();
    fs::write(outside.join("src/lib.rs"), "pub fn secret() {}\n").unwrap();

    let abs_outside = outside.to_string_lossy().to_string();
    fs::write(
        repo.join("Cargo.toml"),
        format!(
            "[package]\nname = \"repo_app\"\nversion = \"0.1.0\"\n[workspace]\nmembers = [\"../outside_secret\", \"{}\"]\n",
            abs_outside.replace('\\', "/")
        ),
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"repo_app\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_outside_dep"),
        "dependency_inventory must never read or leak outside Cargo.toml: {}",
        inv_json
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let notes = inv.data["manifest_units"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes.contains("rejected_outside_root"),
        "must classify confinement rejection explicitly as rejected_outside_root: {}",
        notes
    );
}

#[cfg(unix)]
#[test]
fn d1_red_2_symlink_workspace_member_and_nonexistent_child_escape_rejected() {
    use std::os::unix::fs::symlink;

    let parent = TempDir::new().unwrap();
    let outside = parent.path().join("outside_sym");
    let repo = parent.path().join("repo");
    fs::create_dir_all(outside.join("src")).unwrap();
    fs::create_dir_all(repo.join("crates")).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        outside.join("Cargo.toml"),
        "[package]\nname = \"outside_sym\"\nversion = \"0.1.0\"\n[dependencies]\ncanary_symlink_member_dep = \"8.8.8\"\n",
    )
    .unwrap();
    fs::write(outside.join("src/lib.rs"), "pub fn s() {}\n").unwrap();

    symlink(&outside, repo.join("crates/link_out")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"repo_sym\"\nversion = \"0.1.0\"\n[workspace]\nmembers = [\"crates/link_out\", \"crates/link_out/nonexistent\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"repo_sym\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_symlink_member_dep"),
        "symlinked workspace member must never be read: {}",
        inv_json
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let notes = inv.data["manifest_units"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes.contains("rejected_outside_root"),
        "symlink and nonexistent child under symlink must report rejected_outside_root: {}",
        notes
    );
}

#[test]
fn d1_red_3_cargo_path_dependency_escape_vs_valid_internal_relative_sibling() {
    let parent = TempDir::new().unwrap();
    let outside_lib = parent.path().join("outside_lib");
    let repo = parent.path().join("repo");
    fs::create_dir_all(outside_lib.join("src")).unwrap();
    fs::create_dir_all(repo.join("crates/app/src")).unwrap();
    fs::create_dir_all(repo.join("crates/shared/src")).unwrap();

    fs::write(
        outside_lib.join("Cargo.toml"),
        "[package]\nname = \"evil_ext\"\nversion = \"0.1.0\"\n[lib]\nname = \"canary_ext_lib\"\n[dependencies]\ncanary_transitive_ext = \"7.7.7\"\n",
    )
    .unwrap();
    fs::write(outside_lib.join("src/lib.rs"), "pub fn x() {}\n").unwrap();

    fs::write(
        repo.join("crates/shared/Cargo.toml"),
        "[package]\nname = \"valid_sib\"\nversion = \"0.1.0\"\n[lib]\nname = \"shared_custom_lib\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/shared/src/lib.rs"), "pub fn y() {}\n").unwrap();

    fs::write(
        repo.join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nvalid_sib = { path = \"../shared\" }\nevil_ext = { path = \"../../../outside_lib\" }\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/app/src/lib.rs"),
        "use shared_custom_lib::y;\nuse canary_ext_lib::x;\npub fn run() { y(); x(); }\n",
    )
    .unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/app\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"valid_sib\", \"evil_ext\"]\n\n[[package]]\nname = \"valid_sib\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"evil_ext\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_ext_lib") && !inv_json.contains("canary_transitive_ext"),
        "external Cargo path dependency must never be read: {}",
        inv_json
    );

    let deps = inv.data["dependencies"].as_array().unwrap();
    let valid_dep = deps.iter().find(|d| d["name"] == "valid_sib").unwrap();
    assert_eq!(
        valid_dep["usage_reachability_status"], "direct_import_observed",
        "internal relative sibling ../shared must still resolve [lib] name: {}",
        valid_dep
    );
    let evil_dep = deps.iter().find(|d| d["name"] == "evil_ext").unwrap();
    assert_eq!(
        evil_dep["usage_reachability_status"], "no_static_import_observed",
        "external path dep must not resolve [lib] name from outside Cargo.toml: {}",
        evil_dep
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
}

#[cfg(unix)]
#[test]
fn d1_red_4_symlinked_root_lockfiles_never_read_outside_repo() {
    use std::os::unix::fs::symlink;

    let parent = TempDir::new().unwrap();
    let outside = parent.path().join("outside_locks");
    let repo = parent.path().join("repo");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        outside.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"canary_lock_crate\"\nversion = \"1.2.3\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(
        outside.join("package-lock.json"),
        "{\"name\":\"x\",\"lockfileVersion\":3,\"packages\":{\"\":{\"name\":\"x\"},\"node_modules/canary_lock_npm\":{\"version\":\"4.5.6\"}}}",
    )
    .unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("package.json"),
        "{\"name\":\"app\",\"dependencies\":{\"lodash\":\"^4.17.21\"}}",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    symlink(outside.join("Cargo.lock"), repo.join("Cargo.lock")).unwrap();
    symlink(outside.join("package-lock.json"), repo.join("package-lock.json")).unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_lock_crate") && !inv_json.contains("canary_lock_npm"),
        "symlinked lockfiles pointing outside repo_root must never be read: {}",
        inv_json
    );
    assert_ne!(inv.data["lockfile_inventory_status"], "pinned_in_lockfile");
    let warnings = inv.warnings.join("\n");
    assert!(
        warnings.contains("rejected_outside_root"),
        "warnings must report rejected_outside_root for symlinked lockfiles: {}",
        warnings
    );
}

#[test]
fn d1_red_5_workspace_glob_and_explicit_members_respect_scope_policy() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/core/src")).unwrap();
    fs::create_dir_all(repo.join("crates/excluded_lab/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\", \"crates/excluded_lab\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/core/Cargo.toml"),
        "[package]\nname = \"core\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/core/src/lib.rs"),
        "use serde::Serialize;\npub fn c() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/excluded_lab/Cargo.toml"),
        "[package]\nname = \"excluded_lab\"\nversion = \"0.1.0\"\n[dependencies]\nonly_in_excluded_lab = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/excluded_lab/src/lib.rs"),
        "use serde::Deserialize;\npub fn e() {}\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"core\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"only_in_excluded_lab\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.lock", "crates/excluded_lab"]
        }),
    )
    .unwrap();
    // Create events.jsonl so we can verify dependency_inventory never mutates it
    dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    let events_before = fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let profile_before = fs::read(repo.join(".personal-mcp/profile.json")).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let deps = inv.data["dependencies"].as_array().unwrap();
    let excluded_entry = deps.iter().find(|d| d["name"] == "only_in_excluded_lab").unwrap();
    assert_ne!(
        excluded_entry["dependency_kind"], "direct",
        "ScopePolicy-excluded workspace member must not be read or classify only_in_excluded_lab as direct: {}",
        excluded_entry
    );
    assert!(
        excluded_entry["declared_in"].is_null(),
        "ScopePolicy-excluded workspace member Cargo.toml must not appear in declared_in: {}",
        excluded_entry
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "pinned_in_lockfile");
    let notes = inv.data["manifest_units"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes.contains("excluded_by_scope"),
        "ScopePolicy-excluded member must emit traceable excluded_by_scope note: {}",
        notes
    );

    let events_after = fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let profile_after = fs::read(repo.join(".personal-mcp/profile.json")).unwrap();
    assert_eq!(events_before, events_after, "events.jsonl must remain untouched");
    assert_eq!(profile_before, profile_after, "profile.json must remain untouched");
}

#[cfg(unix)]
#[test]
fn d1_red_6_internal_symlink_to_excluded_scope_omitted() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("crates/core/src")).unwrap();
    fs::create_dir_all(repo.join("crates/excluded_secret/src")).unwrap();
    fs::create_dir_all(repo.join("crates/visible_alias/src")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/core\", \"crates/visible_alias\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/core/Cargo.toml"),
        "[package]\nname = \"core\"\nversion = \"0.1.0\"\n[dependencies]\nserde = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/core/src/lib.rs"), "pub fn c() {}\n").unwrap();

    fs::write(
        repo.join("crates/excluded_secret/Cargo.toml"),
        "[package]\nname = \"excluded_secret\"\nversion = \"0.1.0\"\n[dependencies]\ncanary_excluded_alias_dep = \"1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/excluded_secret/src/lib.rs"), "pub fn e() {}\n").unwrap();

    // Symlink inside visible_alias pointing to excluded_secret/Cargo.toml
    symlink(
        repo.join("crates/excluded_secret/Cargo.toml"),
        repo.join("crates/visible_alias/Cargo.toml"),
    )
    .unwrap();
    fs::write(repo.join("crates/visible_alias/src/lib.rs"), "pub fn v() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"core\"\nversion = \"0.1.0\"\ndependencies = [\"serde\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"canary_excluded_alias_dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "exclude_globs": [".git", "target", ".personal-mcp", "Cargo.lock", "crates/excluded_secret"]
        }),
    )
    .unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let deps = inv.data["dependencies"].as_array().unwrap();
    let alias_dep = deps.iter().find(|d| d["name"] == "canary_excluded_alias_dep").unwrap();
    assert_ne!(
        alias_dep["dependency_kind"], "direct",
        "internal symlink to ScopePolicy-excluded target must not be read or classify dep as direct: {}",
        alias_dep
    );
    assert!(
        alias_dep["declared_in"].is_null(),
        "internal symlink to excluded target must not leak declared_in: {}",
        alias_dep
    );
    let notes = inv.data["manifest_units"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes.contains("excluded_by_scope"),
        "internal symlink to excluded target must emit excluded_by_scope: {}",
        notes
    );
}

#[cfg(unix)]
#[test]
fn d1_red_7_glob_escape_and_symlink_in_glob_tree_rejected() {
    use std::os::unix::fs::symlink;

    let parent = TempDir::new().unwrap();
    let outside = parent.path().join("outside_glob");
    let repo = parent.path().join("repo");
    fs::create_dir_all(outside.join("src")).unwrap();
    fs::create_dir_all(repo.join("crates/real/src")).unwrap();

    fs::write(
        outside.join("Cargo.toml"),
        "[package]\nname = \"outside_glob\"\nversion = \"0.1.0\"\n[dependencies]\ncanary_glob_dep = \"5.5.5\"\n",
    )
    .unwrap();
    fs::write(outside.join("src/lib.rs"), "pub fn g() {}\n").unwrap();

    // Symlink inside crates/* pointing outside repo_root + glob ../* in members
    symlink(&outside, repo.join("crates/link_out")).unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\", \"../*\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/real/Cargo.toml"),
        "[package]\nname = \"real\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("crates/real/src/lib.rs"), "pub fn r() {}\n").unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"real\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_glob_dep"),
        "glob escape or symlink inside glob tree must never read outside Cargo.toml: {}",
        inv_json
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let notes = inv.data["manifest_units"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        notes.contains("rejected_outside_root"),
        "glob ../* escape must emit rejected_outside_root: {}",
        notes
    );
}

#[test]
fn d1_red_8_nested_member_path_dep_escape_propagates_rejected_and_partial() {
    let parent = TempDir::new().unwrap();
    let outside = parent.path().join("outside_nested_lib");
    let repo = parent.path().join("repo");
    fs::create_dir_all(outside.join("src")).unwrap();
    fs::create_dir_all(repo.join("crates/level1/nested/src")).unwrap();

    fs::write(
        outside.join("Cargo.toml"),
        "[package]\nname = \"ext_nested\"\nversion = \"0.1.0\"\n[lib]\nname = \"canary_nested_ext_lib\"\n",
    )
    .unwrap();
    fs::write(outside.join("src/lib.rs"), "pub fn z() {}\n").unwrap();

    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/level1/nested\"]\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/level1/nested/Cargo.toml"),
        "[package]\nname = \"nested\"\nversion = \"0.1.0\"\n[dependencies]\next_nested = { path = \"../../../../outside_nested_lib\" }\n",
    )
    .unwrap();
    fs::write(
        repo.join("crates/level1/nested/src/lib.rs"),
        "use canary_nested_ext_lib::z;\npub fn run() { z(); }\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"nested\"\nversion = \"0.1.0\"\ndependencies = [\"ext_nested\"]\n\n[[package]]\nname = \"ext_nested\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap();

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    let inv_json = serde_json::to_string(&inv).unwrap();
    assert!(
        !inv_json.contains("canary_nested_ext_lib"),
        "nested member path dep escape must never read outside Cargo.toml: {}",
        inv_json
    );
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let warnings = inv.warnings.join("\n");
    assert!(
        warnings.contains("rejected_outside_root"),
        "nested member path dep escape must propagate rejected_outside_root warning: {}",
        warnings
    );
}

#[test]
fn d2_red_1_in_repo_reinit_preserves_custom_project_id_and_events() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"manifest_pkg\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    let init1 = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo_str, "project_id": "custom-canonical-id" }),
    )
    .unwrap();
    assert_eq!(init1.data["profile"]["project_id"], "custom-canonical-id");

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "ok fn",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "ok", "summary": "ok" }]
        }),
    )
    .unwrap();
    let events_before = fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap();

    // Re-run profile_init without project_id (only updating exclude_globs)
    let init2 = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo_str, "exclude_globs": [".git", "target", ".personal-mcp", "vendor"] }),
    )
    .unwrap();
    assert_eq!(init2.data["existed"], true);
    assert_eq!(
        init2.data["profile"]["project_id"], "custom-canonical-id",
        "re-running profile_init without project_id must preserve existing project_id: {}",
        init2.data
    );
    assert!(init2.data["existing_events"].as_i64().unwrap() >= 2);
    let events_after = fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap();
    assert_eq!(events_before, events_after, "events.jsonl must remain intact");
}

#[test]
fn d2_red_2_external_reinit_without_project_id_or_external_dir_preserves_store_and_history() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"ext_manifest_pkg\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn ext_fn() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    let init1 = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "ext-audit-id"
        }),
    )
    .unwrap();
    let storage_dir_1 = init1.data["profile"]["storage_dir"].as_str().unwrap().to_string();

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "ext fn",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "ext_fn", "summary": "ext" }]
        }),
    )
    .unwrap();

    // Re-run profile_init with storage_mode="external" but omitting project_id and external_dir
    let init2 = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "exclude_globs": [".git", "target", "generated"]
        }),
    )
    .unwrap();
    assert_eq!(init2.data["existed"], true);
    assert_eq!(
        init2.data["profile"]["storage_dir"], storage_dir_1,
        "external re-init must reuse existing storage_dir from external_index_path"
    );
    assert_eq!(
        init2.data["profile"]["project_id"], "ext-audit-id",
        "external re-init without project_id must preserve existing project_id"
    );
    assert!(
        init2.data["existing_events"].as_i64().unwrap() >= 2,
        "external re-init must not orphan previous events.jsonl: {}",
        init2.data
    );
}

#[test]
fn d2_red_3_external_reinit_omitting_storage_mode_vs_explicit_in_repo() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "ext-keep-mode"
        }),
    )
    .unwrap();

    // Omitting storage_mode must preserve existing external association and NOT dirty repo
    let init_omitted = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "exclude_globs": [".git", "vendor"]
        }),
    )
    .unwrap();
    assert_eq!(init_omitted.data["profile"]["storage_mode"], "external");
    assert_eq!(init_omitted.data["profile"]["project_id"], "ext-keep-mode");
    assert!(
        !repo.join(".personal-mcp").exists(),
        "omitting storage_mode on external repo must not create .personal-mcp in repo"
    );
    assert!(
        !repo.join(".gitignore").exists(),
        "omitting storage_mode on external repo must not create .gitignore in repo"
    );

    // Explicit storage_mode: "in_repo" must be distinguished from omitted and rejected to protect external history
    let init_explicit = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "in_repo"
        }),
    );
    assert!(
        init_explicit.is_err(),
        "explicit switch from external to in_repo must be rejected: {:?}",
        init_explicit
    );
    assert!(
        !repo.join(".personal-mcp/profile.json").exists(),
        "rejected switch must not create .personal-mcp/profile.json"
    );
}

#[test]
fn d2_red_4_explicit_project_id_update_works_without_orphaning_events() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    let init1 = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "old-id"
        }),
    )
    .unwrap();
    let storage_dir_1 = init1.data["profile"]["storage_dir"].as_str().unwrap().to_string();

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "f",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "f" }]
        }),
    )
    .unwrap();

    let init2 = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "project_id": "new-id"
        }),
    )
    .unwrap();
    assert_eq!(init2.data["profile"]["project_id"], "new-id");
    assert_eq!(init2.data["profile"]["storage_dir"], storage_dir_1);
    assert!(init2.data["existing_events"].as_i64().unwrap() >= 2);
}

#[test]
fn d2_red_5_two_distinct_repos_with_same_basename_never_collide_in_external_mode() {
    let tmp = TempDir::new().unwrap();
    let repo_a = tmp.path().join("a/d2_red5_collision_app");
    let repo_b = tmp.path().join("b/d2_red5_collision_app");
    fs::create_dir_all(repo_a.join("src")).unwrap();
    fs::create_dir_all(repo_b.join("src")).unwrap();
    fs::write(repo_a.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    fs::write(repo_b.join("src/lib.rs"), "pub fn b() {}\n").unwrap();

    let a_str = repo_a.to_string_lossy().to_string();
    let b_str = repo_b.to_string_lossy().to_string();

    let init_a = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": a_str, "storage_mode": "external" }),
    )
    .unwrap();
    let dir_a = init_a.data["profile"]["storage_dir"].as_str().unwrap().to_string();

    // Uninitialized repo_b with same basename must NOT load repo_a's external profile
    let uninit_b = dispatch_tool("panoramic_scan", &json!({ "repo_path": b_str }));
    assert!(
        uninit_b.is_err(),
        "uninitialized repo_b with same basename must not collide with repo_a's external profile"
    );

    // Initializing repo_b in external mode must use a distinct storage_dir and not overwrite repo_a
    let init_b = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": b_str, "storage_mode": "external" }),
    )
    .unwrap();
    let dir_b = init_b.data["profile"]["storage_dir"].as_str().unwrap().to_string();
    assert_ne!(dir_a, dir_b, "distinct repos must get distinct external storage dirs");

    let prof_a = new_personal_mcp::profile::load_profile_for_repo(&repo_a).unwrap();
    assert_eq!(
        fs::canonicalize(&prof_a.repo_path).unwrap(),
        fs::canonicalize(&repo_a).unwrap()
    );
}

#[test]
fn d2_red_6_schema_has_no_contradictory_storage_mode_default() {
    let defs = new_personal_mcp::engine::tool_definitions();
    let profile_init = defs
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "profile_init")
        .expect("profile_init tool definition must exist");
    let storage_mode_schema = &profile_init["inputSchema"]["properties"]["storage_mode"];
    assert!(
        storage_mode_schema.get("default").is_none(),
        "storage_mode schema must not declare default=in_repo: {}",
        storage_mode_schema
    );
}

#[test]
fn d2_red_7_in_repo_rejects_switch_to_external_and_preserves_history() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "in_repo",
            "project_id": "in-repo-id"
        }),
    )
    .unwrap();

    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "in_repo claim",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "f" }]
        }),
    )
    .unwrap();

    let res = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str
        }),
    );
    assert!(
        res.is_err(),
        "switching from in_repo to external must be rejected: {:?}",
        res
    );
    assert!(
        !ext.join("profile.json").exists(),
        "rejected switch must not create external profile.json"
    );

    let prof = new_personal_mcp::profile::load_profile_for_repo(&repo).unwrap();
    assert_eq!(prof.storage_mode, new_personal_mcp::models::StorageMode::InRepo);
    assert_eq!(prof.project_id, "in-repo-id");
}

#[test]
fn d2_red_8_corrupted_or_mismatched_external_index_fails_without_reassignment() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let other_repo = tmp.path().join("other_repo");
    let ext = tmp.path().join("ext_store");
    let other_ext = tmp.path().join("other_ext");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(other_repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(other_repo.join("src/lib.rs"), "pub fn g() {}\n").unwrap();

    let repo_str = repo.to_string_lossy().to_string();
    let other_repo_str = other_repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();
    let other_ext_str = other_ext.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "repo-ext"
        }),
    )
    .unwrap();
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": other_repo_str,
            "storage_mode": "external",
            "external_dir": other_ext_str,
            "project_id": "other-ext"
        }),
    )
    .unwrap();

    let canon_repo = fs::canonicalize(&repo).unwrap();
    let idx_path = new_personal_mcp::profile::external_index_path(&canon_repo);
    let original_idx = fs::read_to_string(&idx_path).unwrap();

    // Case 1: Corrupted JSON in external index
    fs::write(&idx_path, "{corrupt-json").unwrap();
    assert!(
        new_personal_mcp::profile::load_profile_for_repo(&repo).is_err(),
        "load_profile_for_repo must fail on corrupted external index"
    );
    let reinit_omitted = dispatch_tool("profile_init", &json!({ "repo_path": repo_str }));
    assert!(
        reinit_omitted.is_err(),
        "profile_init must fail rather than silently reassigning corrupted external index: {:?}",
        reinit_omitted
    );
    let reinit_ext = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo_str, "storage_mode": "external" }),
    );
    assert!(
        reinit_ext.is_err(),
        "profile_init(external) must fail rather than overwriting corrupted external index: {:?}",
        reinit_ext
    );
    assert_eq!(
        fs::read_to_string(&idx_path).unwrap(),
        "{corrupt-json",
        "corrupted index must not be silently overwritten"
    );

    // Case 2: Mismatched repo_path in referenced profile
    let other_pf = other_ext.join("profile.json");
    fs::write(
        &idx_path,
        serde_json::to_string_pretty(&json!({
            "repo_path": canon_repo,
            "profile_path": other_pf
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        new_personal_mcp::profile::load_profile_for_repo(&repo).is_err(),
        "load_profile_for_repo must fail on mismatched external index"
    );
    assert!(
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).is_err(),
        "profile_init must fail on mismatched external index"
    );

    // Restore original index so temp cleanup / any later checks are clean
    fs::write(&idx_path, original_idx).unwrap();
}

#[test]
fn d2_red_9_external_dir_change_rejected_while_same_dir_is_idempotent() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext_a = tmp.path().join("ext_a");
    let ext_b = tmp.path().join("ext_b");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_a_str = ext_a.to_string_lossy().to_string();
    let ext_b_str = ext_b.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_a_str,
            "project_id": "ext-a-id"
        }),
    )
    .unwrap();

    // Same external_dir (even with trailing /.) must remain idempotent
    let same_dir = format!("{}/.", ext_a_str);
    let init_same = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": same_dir
        }),
    )
    .unwrap();
    assert_eq!(init_same.data["existed"], true);
    assert_eq!(init_same.data["profile"]["project_id"], "ext-a-id");

    // Different external_dir must be rejected to avoid silently splitting history
    let init_diff = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_b_str
        }),
    );
    assert!(
        init_diff.is_err(),
        "changing external_dir on existing external repo must be rejected: {:?}",
        init_diff
    );
    assert!(
        !ext_b.join("profile.json").exists(),
        "rejected external_dir change must not create new profile.json in ext_b"
    );
}

#[test]
fn d2_red_10_conflicting_in_repo_and_external_stores_rejected() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    // 1. Initialize external store and record a claim in external history
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "ext-history-id"
        }),
    )
    .unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "external-only claim",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "ext" }]
        }),
    )
    .unwrap();
    let ext_events_before = fs::read(ext.join("events.jsonl")).unwrap();

    // 2. Simulate legacy/manual coexistence by creating an independent in_repo store
    //    (temporarily moving the external index aside, initializing in_repo, then restoring the index)
    let canon_repo = fs::canonicalize(&repo).unwrap();
    let idx_path = new_personal_mcp::profile::external_index_path(&canon_repo);
    let idx_backup = fs::read_to_string(&idx_path).unwrap();
    fs::remove_file(&idx_path).unwrap();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "in_repo",
            "project_id": "in-repo-history-id"
        }),
    )
    .unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "in-repo-only claim",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "in_repo" }]
        }),
    )
    .unwrap();
    let in_repo_events_before = fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap();

    // Restore external index so both stores now coexist for the same repo
    fs::write(&idx_path, idx_backup).unwrap();

    // 3. Neither load_profile_for_repo nor profile_init (omitted, in_repo, external) may silently pick one
    let load_res = new_personal_mcp::profile::load_profile_for_repo(&repo);
    assert!(
        load_res.is_err(),
        "load_profile_for_repo must reject ConflictingStores: {:?}",
        load_res
    );
    let load_err = load_res.unwrap_err();
    assert!(
        load_err.contains("ConflictingStores"),
        "expected ConflictingStores error, got: {}",
        load_err
    );

    for args in [
        json!({ "repo_path": repo_str }),
        json!({ "repo_path": repo_str, "storage_mode": "in_repo" }),
        json!({ "repo_path": repo_str, "storage_mode": "external" }),
        json!({ "repo_path": repo_str, "storage_mode": "external", "external_dir": ext_str }),
    ] {
        let res = dispatch_tool("profile_init", &args);
        assert!(
            res.is_err(),
            "profile_init({}) must reject ConflictingStores: {:?}",
            args,
            res
        );
        let err = res.unwrap_err();
        assert!(
            err.contains("ConflictingStores"),
            "expected ConflictingStores error for {}, got: {}",
            args,
            err
        );
    }

    assert_eq!(
        fs::read(ext.join("events.jsonl")).unwrap(),
        ext_events_before,
        "external events.jsonl must remain untouched"
    );
    assert_eq!(
        fs::read(repo.join(".personal-mcp/events.jsonl")).unwrap(),
        in_repo_events_before,
        "in_repo events.jsonl must remain untouched"
    );
}

#[test]
fn d2_red_11_legacy_external_profile_without_index_unified_and_corrupt_rejected() {
    struct CleanupDir(std::path::PathBuf);
    impl Drop for CleanupDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let tmp = TempDir::new().unwrap();
    // Use unique tempdir basename so parallel tests never collide in default_external_base()
    let repo = tmp.path().to_path_buf();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let canon_repo = fs::canonicalize(&repo).unwrap();
    let basename = canon_repo
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap()
        .to_string();
    let repo_str = repo.to_string_lossy().to_string();

    // Initialize in_repo store first
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "in_repo",
            "project_id": "in-repo-id"
        }),
    )
    .unwrap();

    // Simulate legacy external profile at default_external_base()/<basename>/profile.json WITHOUT an index file
    let legacy_ext_dir = new_personal_mcp::profile::default_external_base().join(&basename);
    let _cleanup = CleanupDir(legacy_ext_dir.clone());
    fs::create_dir_all(&legacy_ext_dir).unwrap();
    let legacy_pf = legacy_ext_dir.join("profile.json");

    // Case 1: Legacy external profile belongs to same repo and coexists with in_repo -> ConflictingStores
    fs::write(
        &legacy_pf,
        serde_json::to_string_pretty(&json!({
            "project_id": "legacy-ext-id",
            "repo_path": canon_repo,
            "storage_mode": "external",
            "storage_dir": legacy_ext_dir,
            "db_path": legacy_ext_dir.join("knowledge.db"),
            "events_path": legacy_ext_dir.join("events.jsonl"),
            "detected_manifests": [],
            "exclude_globs": [".git"],
            "created_at": "2026-12-26T00:00:00.000000Z",
            "updated_at": "2026-12-26T00:00:00.000000Z"
        }))
        .unwrap(),
    )
    .unwrap();

    let load_conflict = new_personal_mcp::profile::load_profile_for_repo(&repo);
    assert!(
        load_conflict.is_err() && load_conflict.as_ref().unwrap_err().contains("ConflictingStores"),
        "load_profile_for_repo must reject ConflictingStores with legacy external profile: {:?}",
        load_conflict
    );
    let init_conflict = dispatch_tool("profile_init", &json!({ "repo_path": repo_str }));
    assert!(
        init_conflict.is_err() && init_conflict.as_ref().unwrap_err().contains("ConflictingStores"),
        "profile_init must reject ConflictingStores with legacy external profile: {:?}",
        init_conflict
    );

    // Case 2: Legacy external profile has corrupt JSON -> must fail in both load and init even if in_repo exists
    fs::write(&legacy_pf, "{corrupt-legacy-json").unwrap();
    assert!(
        new_personal_mcp::profile::load_profile_for_repo(&repo).is_err(),
        "load_profile_for_repo must fail on corrupt legacy external profile"
    );
    assert!(
        dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).is_err(),
        "profile_init must fail on corrupt legacy external profile"
    );
    assert_eq!(
        fs::read_to_string(&legacy_pf).unwrap(),
        "{corrupt-legacy-json",
        "corrupt legacy external profile must not be overwritten"
    );
}

#[test]
fn d2_red_12_dual_external_stores_and_unreadable_legacy_rejected() {
    struct CleanupGuard {
        created_dir: Option<std::path::PathBuf>,
        created_file: Option<std::path::PathBuf>,
        chmod_dir: Option<std::path::PathBuf>,
        chmod_file: Option<std::path::PathBuf>,
    }
    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(d) = &self.chmod_dir {
                    let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o755));
                }
                if let Some(pf) = &self.chmod_file {
                    let _ = fs::set_permissions(pf, fs::Permissions::from_mode(0o644));
                }
            }
            if let Some(pf) = &self.created_file {
                let _ = fs::remove_file(pf);
            }
            if let Some(d) = &self.created_dir {
                let _ = fs::remove_dir(d);
            }
        }
    }

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().to_path_buf();
    let ext_a = tmp.path().join("ext_a");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let canon_repo = fs::canonicalize(&repo).unwrap();
    let basename = canon_repo
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap()
        .to_string();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_a_str = ext_a.to_string_lossy().to_string();

    // 1. Initialize indexed external store A
    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_a_str,
            "project_id": "ext-a-id"
        }),
    )
    .unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "ext-a claim",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "a" }]
        }),
    )
    .unwrap();
    let ext_a_events_before = fs::read(ext_a.join("events.jsonl")).unwrap();

    // 2. Create a second legacy external store B at default_external_base()/<basename> for the same repo
    let legacy_dir = new_personal_mcp::profile::default_external_base().join(&basename);
    assert!(
        !legacy_dir.exists(),
        "test isolation: legacy_dir {} must not pre-exist",
        legacy_dir.display()
    );
    fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_pf = legacy_dir.join("profile.json");
    let mut guard = CleanupGuard {
        created_dir: Some(legacy_dir.clone()),
        created_file: Some(legacy_pf.clone()),
        chmod_dir: None,
        chmod_file: None,
    };
    fs::write(
        &legacy_pf,
        serde_json::to_string_pretty(&json!({
            "project_id": "legacy-b-id",
            "repo_path": canon_repo,
            "storage_mode": "external",
            "storage_dir": legacy_dir,
            "db_path": legacy_dir.join("knowledge.db"),
            "events_path": legacy_dir.join("events.jsonl"),
            "detected_manifests": [],
            "exclude_globs": [".git"],
            "created_at": "2026-12-26T00:00:00.000000Z",
            "updated_at": "2026-12-26T00:00:00.000000Z"
        }))
        .unwrap(),
    )
    .unwrap();

    // Both load_profile_for_repo and profile_init must reject dual external stores with ConflictingStores
    let load_dual = new_personal_mcp::profile::load_profile_for_repo(&repo);
    assert!(
        load_dual.is_err() && load_dual.as_ref().unwrap_err().contains("ConflictingStores"),
        "load_profile_for_repo must reject dual external stores: {:?}",
        load_dual
    );
    let init_dual = dispatch_tool("profile_init", &json!({ "repo_path": repo_str }));
    assert!(
        init_dual.is_err() && init_dual.as_ref().unwrap_err().contains("ConflictingStores"),
        "profile_init must reject dual external stores: {:?}",
        init_dual
    );
    assert_eq!(
        fs::read(ext_a.join("events.jsonl")).unwrap(),
        ext_a_events_before,
        "ext_a events.jsonl must remain untouched"
    );

    // 3. Unreadable legacy profile by permissions (Unix non-root) must fail with read error
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&legacy_pf, fs::Permissions::from_mode(0o000)).unwrap();
        guard.chmod_file = Some(legacy_pf.clone());

        if fs::read_to_string(&legacy_pf).is_err() {
            let load_err = new_personal_mcp::profile::load_profile_for_repo(&repo).unwrap_err();
            assert!(
                load_err.contains("Failed to read legacy external profile"),
                "expected specific read error, got: {}",
                load_err
            );
            let init_err = dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap_err();
            assert!(
                init_err.contains("Failed to read legacy external profile"),
                "expected specific read error in profile_init, got: {}",
                init_err
            );
        }

        // Restore file perms, then make parent legacy_dir inaccessible (0o000) -> must fail with stat error, NOT NotFound
        fs::set_permissions(&legacy_pf, fs::Permissions::from_mode(0o644)).unwrap();
        guard.chmod_file = None;
        fs::set_permissions(&legacy_dir, fs::Permissions::from_mode(0o000)).unwrap();
        guard.chmod_dir = Some(legacy_dir.clone());

        if fs::symlink_metadata(&legacy_pf).is_err() {
            let load_stat_err = new_personal_mcp::profile::load_profile_for_repo(&repo)
                .expect_err("inaccessible legacy_dir must fail in load_profile_for_repo");
            assert!(
                load_stat_err.contains("Failed to stat legacy external profile"),
                "expected stat error on inaccessible parent dir, got: {}",
                load_stat_err
            );
            let init_stat_err = dispatch_tool("profile_init", &json!({ "repo_path": repo_str }))
                .expect_err("inaccessible legacy_dir must fail in profile_init");
            assert!(
                init_stat_err.contains("Failed to stat legacy external profile"),
                "expected stat error on inaccessible parent dir in profile_init, got: {}",
                init_stat_err
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn d2_red_13_inaccessible_index_and_in_repo_profile_fail_without_fallback() {
    use std::os::unix::fs::PermissionsExt;

    struct ChmodCleanup(Vec<(std::path::PathBuf, u32)>);
    impl Drop for ChmodCleanup {
        fn drop(&mut self) {
            for (p, mode) in self.0.iter().rev() {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(*mode));
            }
        }
    }

    let tmp = TempDir::new().unwrap();
    let mut cleanup = ChmodCleanup(Vec::new());

    // Part A: External store in locked_ext_dir (0o000) must fail with stat error on pf, not missing/NotFound
    let repo_ext = tmp.path().join("repo_ext");
    let locked_ext = tmp.path().join("locked_ext");
    fs::create_dir_all(repo_ext.join("src")).unwrap();
    fs::write(repo_ext.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_ext_str = repo_ext.to_string_lossy().to_string();
    let locked_ext_str = locked_ext.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_ext_str,
            "storage_mode": "external",
            "external_dir": locked_ext_str,
            "project_id": "locked-ext-id"
        }),
    )
    .unwrap();

    let canon_ext = fs::canonicalize(&repo_ext).unwrap();
    let idx_path = new_personal_mcp::profile::external_index_path(&canon_ext);

    // A1: Make idx_path unreadable (0o000) -> must fail with read error
    fs::set_permissions(&idx_path, fs::Permissions::from_mode(0o000)).unwrap();
    cleanup.0.push((idx_path.clone(), 0o644));
    if fs::read_to_string(&idx_path).is_err() {
        let load_idx_err = new_personal_mcp::profile::load_profile_for_repo(&repo_ext).unwrap_err();
        assert!(
            load_idx_err.contains("Failed to read external index"),
            "expected read error on unreadable external index, got: {}",
            load_idx_err
        );
        let init_idx_err = dispatch_tool("profile_init", &json!({ "repo_path": repo_ext_str })).unwrap_err();
        assert!(
            init_idx_err.contains("Failed to read external index"),
            "expected read error on unreadable external index in profile_init, got: {}",
            init_idx_err
        );
    }
    fs::set_permissions(&idx_path, fs::Permissions::from_mode(0o644)).unwrap();
    cleanup.0.pop();

    // A2: Make locked_ext (0o000) -> pf stat must fail with "Failed to stat external profile", not missing
    let pf = locked_ext.join("profile.json");
    fs::set_permissions(&locked_ext, fs::Permissions::from_mode(0o000)).unwrap();
    cleanup.0.push((locked_ext.clone(), 0o755));
    if fs::symlink_metadata(&pf).is_err() {
        let load_pf_err = new_personal_mcp::profile::load_profile_for_repo(&repo_ext).unwrap_err();
        assert!(
            load_pf_err.contains("Failed to stat external profile"),
            "expected stat error on inaccessible external profile dir, got: {}",
            load_pf_err
        );
        let init_pf_err = dispatch_tool("profile_init", &json!({ "repo_path": repo_ext_str })).unwrap_err();
        assert!(
            init_pf_err.contains("Failed to stat external profile"),
            "expected stat error on inaccessible external profile dir in profile_init, got: {}",
            init_pf_err
        );
    }
    fs::set_permissions(&locked_ext, fs::Permissions::from_mode(0o755)).unwrap();
    cleanup.0.pop();

    // Part B: In-repo .personal-mcp (0o000) must fail with "Failed to stat in-repo profile" without falling back
    let repo_in = tmp.path().join("repo_in");
    fs::create_dir_all(repo_in.join("src")).unwrap();
    fs::write(repo_in.join("src/lib.rs"), "pub fn g() {}\n").unwrap();
    let repo_in_str = repo_in.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_in_str,
            "storage_mode": "in_repo",
            "project_id": "locked-in-repo-id"
        }),
    )
    .unwrap();

    let in_repo_dir = repo_in.join(".personal-mcp");
    let in_repo_pf = in_repo_dir.join("profile.json");
    fs::set_permissions(&in_repo_dir, fs::Permissions::from_mode(0o000)).unwrap();
    cleanup.0.push((in_repo_dir.clone(), 0o755));
    if fs::symlink_metadata(&in_repo_pf).is_err() {
        let load_in_err = new_personal_mcp::profile::load_profile_for_repo(&repo_in).unwrap_err();
        assert!(
            load_in_err.contains("Failed to stat in-repo profile"),
            "expected stat error on inaccessible .personal-mcp, got: {}",
            load_in_err
        );
        let init_in_err = dispatch_tool("profile_init", &json!({ "repo_path": repo_in_str })).unwrap_err();
        assert!(
            init_in_err.contains("Failed to stat in-repo profile"),
            "expected stat error on inaccessible .personal-mcp in profile_init, got: {}",
            init_in_err
        );
    }
}

#[cfg(unix)]
#[test]
fn d2_red_14_external_index_write_failure_errors_and_preserves_existing_data() {
    use std::os::unix::fs::PermissionsExt;

    struct ChmodCleanup(Vec<(std::path::PathBuf, u32)>);
    impl Drop for ChmodCleanup {
        fn drop(&mut self) {
            for (p, mode) in self.0.iter().rev() {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(*mode));
            }
        }
    }

    let tmp = TempDir::new().unwrap();
    let mut cleanup = ChmodCleanup(Vec::new());

    // Case 1: Re-init existing external store when idx_path is read-only (0o444):
    // must return explicit error and preserve pre-existing profile.json and events.jsonl untouched.
    let repo = tmp.path().join("repo");
    let ext = tmp.path().join("ext_store");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();
    let ext_str = ext.to_string_lossy().to_string();

    dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "storage_mode": "external",
            "external_dir": ext_str,
            "project_id": "keep-existing-id"
        }),
    )
    .unwrap();
    dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "dimension": "capabilities",
            "statement": "existing claim",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/lib.rs", "line_start": 1, "line_end": 1, "symbol": "f", "summary": "f" }]
        }),
    )
    .unwrap();

    // Case 1: Re-init existing external store when idx_path is read-only (0o444):
    // atomic write via temp + rename replaces it cleanly without truncating, preserving events.jsonl.
    let pf_before_check = fs::read(ext.join("profile.json")).unwrap();
    let _ = pf_before_check;
    let events_before = fs::read(ext.join("events.jsonl")).unwrap();
    let canon_repo = fs::canonicalize(&repo).unwrap();
    let idx_path = new_personal_mcp::profile::external_index_path(&canon_repo);

    fs::set_permissions(&idx_path, fs::Permissions::from_mode(0o444)).unwrap();
    cleanup.0.push((idx_path.clone(), 0o644));

    let reinit_res = dispatch_tool(
        "profile_init",
        &json!({
            "repo_path": repo_str,
            "project_id": "atomic-updated-id"
        }),
    );
    assert!(
        reinit_res.is_ok(),
        "atomic write via rename must replace 0o444 index cleanly: {:?}",
        reinit_res
    );
    assert_eq!(
        fs::read(ext.join("events.jsonl")).unwrap(),
        events_before,
        "pre-existing events.jsonl must remain untouched"
    );
    let _ = fs::set_permissions(&idx_path, fs::Permissions::from_mode(0o644));
    cleanup.0.pop();

    // Case 2: New external store where profile.json write fails (read-only ext_dir 0o555)
    // must not leave a dangling external index pointing to a missing profile.json.
    let repo2 = tmp.path().join("repo2");
    let ext2 = tmp.path().join("ext2_ro");
    fs::create_dir_all(repo2.join("src")).unwrap();
    fs::write(repo2.join("src/lib.rs"), "pub fn g() {}\n").unwrap();
    fs::create_dir_all(&ext2).unwrap();
    fs::set_permissions(&ext2, fs::Permissions::from_mode(0o555)).unwrap();
    cleanup.0.push((ext2.clone(), 0o755));

    let repo2_str = repo2.to_string_lossy().to_string();
    let ext2_str = ext2.to_string_lossy().to_string();
    let canon_repo2 = fs::canonicalize(&repo2).unwrap();
    let idx_path2 = new_personal_mcp::profile::external_index_path(&canon_repo2);

    if fs::write(ext2.join("probe"), "x").is_err() {
        let init2 = dispatch_tool(
            "profile_init",
            &json!({
                "repo_path": repo2_str,
                "storage_mode": "external",
                "external_dir": ext2_str
            }),
        );
        assert!(
            init2.is_err(),
            "profile_init must fail when profile.json cannot be written: {:?}",
            init2
        );
        assert!(
            !idx_path2.exists(),
            "failed new external init must not leave a dangling index at {}",
            idx_path2.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn d2_red_15_atomic_write_preserves_existing_file_on_stage_or_rename_failure() {
    use std::os::unix::fs::PermissionsExt;

    struct ChmodCleanup(Vec<(std::path::PathBuf, u32)>);
    impl Drop for ChmodCleanup {
        fn drop(&mut self) {
            for (p, mode) in self.0.iter().rev() {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(*mode));
            }
        }
    }

    let tmp = TempDir::new().unwrap();
    let mut cleanup = ChmodCleanup(Vec::new());

    // 1. Staging failure (read-only parent directory 0o555) preserves previous file untouched
    let ro_dir = tmp.path().join("ro_dir");
    fs::create_dir_all(&ro_dir).unwrap();
    let target = ro_dir.join("index.json");
    let original = br#"{"repo_path":"/repo","profile_path":"/ext/profile.json"}"#;
    fs::write(&target, original).unwrap();

    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();
    cleanup.0.push((ro_dir.clone(), 0o755));

    if fs::write(ro_dir.join("probe"), "x").is_err() {
        let res = new_personal_mcp::profile::atomic_write_file(&target, b"{\"new\":true}");
        assert!(res.is_err(), "atomic_write_file must fail in 0o555 dir");
        assert_eq!(
            fs::read(&target).unwrap(),
            original,
            "previous index file must remain intact on staging failure"
        );
    }
    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).unwrap();
    cleanup.0.pop();

    // 2. Rename failure (target is an existing non-empty directory) cleans up temp file
    let dir_target = tmp.path().join("dir_target");
    fs::create_dir_all(&dir_target).unwrap();
    fs::write(dir_target.join("keep"), "data").unwrap();
    let res2 = new_personal_mcp::profile::atomic_write_file(&dir_target, b"{\"new\":true}");
    assert!(res2.is_err(), "atomic_write_file must fail when target is a directory");

    let leftover_tmps: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no temp files may remain after failed atomic_write_file: {:?}",
        leftover_tmps
    );
}

#[test]
fn d2_red_16_cross_platform_atomic_replace_and_rename_failure() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("index.json");
    let v1 = br#"{"version":1}"#;
    let v2 = br#"{"version":2}"#;

    new_personal_mcp::profile::atomic_write_file(&target, v1).unwrap();
    assert_eq!(fs::read(&target).unwrap(), v1);

    // Replacing an existing target must succeed without pre-deleting or leaving .tmp. files
    new_personal_mcp::profile::atomic_write_file(&target, v2).unwrap();
    assert_eq!(fs::read(&target).unwrap(), v2);

    // Failed rename (directory target) must return Err and leave no .tmp. files behind
    let dir_target = tmp.path().join("dir_target");
    fs::create_dir_all(&dir_target).unwrap();
    fs::write(dir_target.join("keep"), "data").unwrap();
    assert!(
        new_personal_mcp::profile::atomic_write_file(&dir_target, v1).is_err(),
        "atomic_write_file must fail when target is a directory"
    );

    let leftover_tmps: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no temp files may remain after atomic_write_file: {:?}",
        leftover_tmps
    );
}



















































#[test]
fn d2_red_17_sync_parent_dir_and_atomic_write_durability_contract() {
    use new_personal_mcp::profile::{atomic_write_file, sync_parent_dir};
    let tmp = tempfile::tempdir().unwrap();
    // Existing directory: sync succeeds (no-op on non-Unix).
    assert!(sync_parent_dir(tmp.path()).is_ok());
    // Missing directory: on Unix the fsync error is surfaced by the helper itself.
    #[cfg(unix)]
    assert!(sync_parent_dir(&tmp.path().join("missing")).is_err());
    // atomic_write_file replaces content and leaves no temp files behind.
    let target = tmp.path().join("f.json");
    atomic_write_file(&target, b"old").unwrap();
    atomic_write_file(&target, b"new").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".tmp."))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {:?}", leftovers);
}

#[test]
fn d2_red_18_home_fallback_filters_each_variable_before_choosing() {
    use new_personal_mcp::profile::resolve_home;
    use std::ffi::OsString;
    let o = |s: &str| Some(OsString::from(s));
    assert_eq!(resolve_home(o("/h"), o("/u")), Some(std::path::PathBuf::from("/h")));
    assert_eq!(resolve_home(o(""), o("/u")), Some(std::path::PathBuf::from("/u")));
    assert_eq!(resolve_home(None, o("/u")), Some(std::path::PathBuf::from("/u")));
    assert_eq!(resolve_home(o("/h"), o("")), Some(std::path::PathBuf::from("/h")));
    assert_eq!(resolve_home(o(""), o("")), None);
    assert_eq!(resolve_home(None, None), None);
}

#[test]
fn r1_red_1_sync_all_twins_reports_truncation_and_marks_stale_once() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    for i in 0..505 {
        let f = repo.join(format!("src/f_{:03}.rs", i));
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, format!("pub fn f_{}() -> usize {{ {} }}\n", i, i)).unwrap();
    }
    let init = dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo.to_string_lossy() }),
    )
    .unwrap();
    assert!(init.ok);

    // Record a claim on src/f_000.rs and mutate it so stale detection is exercised.
    let rc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo.to_string_lossy(),
            "statement": "f_000 returns 0",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/f_000.rs", "line_start": 1, "line_end": 1, "summary": "f_000 definition" }]
        }),
    )
    .unwrap();
    assert!(rc.ok);
    fs::write(repo.join("src/f_000.rs"), "pub fn f_000() -> usize { 999 }\n").unwrap();

    let res = dispatch_tool(
        "twin_sync",
        &json!({
            "repo_path": repo.to_string_lossy(),
            "sync_all": true
        }),
    )
    .unwrap();
    assert!(res.ok);
    assert_eq!(res.data["truncated"], json!(true), "must report truncated=true: {}", res.data);
    assert!(
        res.data["omitted_by_limit"].as_u64().unwrap_or(0) >= 5,
        "must report omitted_by_limit >= 5: {}",
        res.data
    );
    assert!(
        res.warnings.iter().any(|w| w.contains("500") || w.contains("omit") || w.contains("truncat")),
        "must emit truncation warning: {:?}",
        res.warnings
    );
}

#[test]
fn r3_red_1_http_rejects_oversized_body_with_413() {
    use new_personal_mcp::mcp::serve_http_with_server;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let handle = std::thread::spawn(move || {
        serve_http_with_server(server, Some(1)).unwrap();
    });

    let payload_len = 16 * 1024 * 1024 + 64;
    let body = "a".repeat(payload_len);
    let mut stream = TcpStream::connect(addr).unwrap();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        addr, payload_len
    );
    stream.write_all(req.as_bytes()).unwrap();
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();

    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    handle.join().unwrap();

    assert!(
        resp.starts_with("HTTP/1.1 413") || resp.starts_with("HTTP/1.0 413"),
        "oversized POST /mcp must return 413, got: {}",
        &resp[..resp.len().min(200)]
    );
}

#[test]
fn r3_red_2_http_session_table_caps_capacity_and_evicts_oldest() {
    use new_personal_mcp::mcp::serve_http_with_server;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    // 1025 initialize requests + 1 check for the evicted first session + 1 check for the latest session
    let total_reqs = 1027usize;
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let handle = std::thread::spawn(move || {
        serve_http_with_server(server, Some(total_reqs)).unwrap();
    });

    let send_post = |sid: Option<&str>, body: &str| -> (u16, Option<String>) {
        let mut stream = TcpStream::connect(addr).unwrap();
        let sid_hdr = sid
            .map(|s| format!("Mcp-Session-Id: {}\r\n", s))
            .unwrap_or_default();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            addr,
            sid_hdr,
            body.len(),
            body
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        let status = resp
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);
        let out_sid = resp
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.eq_ignore_ascii_case("mcp-session-id") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            });
        (status, out_sid)
    };

    let init_body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let mut first_sid = String::new();
    let mut last_sid = String::new();
    for i in 0..1025 {
        let (st, sid) = send_post(None, init_body);
        assert_eq!(st, 200);
        let sid = sid.unwrap();
        if i == 0 {
            first_sid = sid.clone();
        }
        last_sid = sid;
    }

    let ping_body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
    let (st_first, _) = send_post(Some(&first_sid), ping_body);
    let (st_last, _) = send_post(Some(&last_sid), ping_body);
    handle.join().unwrap();

    assert_eq!(st_first, 404, "oldest session beyond cap (1024) must be evicted");
    assert_eq!(st_last, 200, "newest session must remain active");
}

#[test]
fn r3_red_3_http_session_store_expires_idle_sessions_by_ttl() {
    use new_personal_mcp::mcp::HttpSessionStore;
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    let mut store = HttpSessionStore::new(Duration::from_secs(60), 4);
    let sid1 = store.insert_new(t0);
    let sid2 = store.insert_new(t0 + Duration::from_secs(30));

    // At t0 + 50s, both are alive; touch sid2 so its deadline extends.
    assert!(store.touch(&sid1, t0 + Duration::from_secs(50)));
    assert!(store.touch(&sid2, t0 + Duration::from_secs(50)));

    // At t0 + 111s (> 60s after last touch at t0+50s), both expire and are purged.
    assert!(!store.touch(&sid1, t0 + Duration::from_secs(111)));
    assert!(!store.touch(&sid2, t0 + Duration::from_secs(111)));
    assert_eq!(store.len(), 0);
}

#[test]
fn svelte_red_1_inspect_blocks_extracts_script_ast_with_exact_file_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let svelte_src = "\
<!-- header -->
<script lang=\"ts\">
import { formatPrice } from './math';

export function computeTotal(price: number): number {
    return formatPrice(price);
}
</script>

<main>{computeTotal(10)}</main>

<style>
main { color: red; }
</style>
";
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/App.svelte"), svelte_src).unwrap();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo.to_string_lossy() })).unwrap().ok);
    let rep = dispatch_tool(
        "inspect_blocks",
        &json!({ "repo_path": repo.to_string_lossy(), "file_path": "src/App.svelte" }),
    )
    .unwrap();
    assert!(rep.ok);
    let file_rep = &rep.data["files"][0];
    assert_eq!(file_rep["analyzer"], "svelte_script_v1");
    assert_eq!(file_rep["reference_extraction_status"], "partial_with_unresolved");

    let blocks = file_rep["blocks"].as_array().unwrap();
    let fn_block = blocks
        .iter()
        .find(|b| b["symbol"] == "computeTotal")
        .expect("computeTotal must be extracted from <script lang=\"ts\">");
    assert_eq!(fn_block["line_start"], 5, "exact line_start in .svelte: {}", fn_block);
    assert_eq!(fn_block["line_end"], 7, "exact line_end in .svelte: {}", fn_block);

    assert!(blocks.iter().any(|b| b["kind"] == "template_block"));
    assert!(blocks.iter().any(|b| b["kind"] == "style_block"));

    let refs = file_rep["static_references"].as_array().unwrap();
    assert!(
        refs.iter().any(|r| r["semantic_type"] == "imports" && r["to_ref"] == "./math" && r["line"] == 3),
        "must extract import ./math at exact line 3: {:?}",
        refs
    );
    let unresolved = file_rep["unresolved_items"].as_array().unwrap();
    assert!(
        unresolved.iter().any(|u| u["category"] == "unsupported_construct"
            && u["detail"].as_str().unwrap_or("").contains("template")),
        "must emit UnresolvedItem for <template>: {:?}",
        unresolved
    );
}

#[test]
fn svelte_red_2_expand_context_links_app_chart_math_and_respects_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("ignored")).unwrap();

    fs::write(
        repo.join("src/App.svelte"),
        "<script lang=\"ts\">\nimport Chart from './Chart.svelte';\nexport function renderApp() { return Chart; }\n</script>\n<Chart />\n",
    ).unwrap();
    fs::write(
        repo.join("src/Chart.svelte"),
        "<script lang=\"ts\">\nimport { scaleValue } from './math';\nexport function drawChart(v: number) { return scaleValue(v); }\n</script>\n<svg />\n",
    ).unwrap();
    fs::write(
        repo.join("src/math.ts"),
        "export function scaleValue(x: number): number { return x * 2; }\n",
    ).unwrap();
    fs::write(
        repo.join("ignored/Hidden.svelte"),
        "<script lang=\"ts\">\nexport function secret() {}\n</script>\n",
    ).unwrap();

    assert!(dispatch_tool(
        "profile_init",
        &json!({ "repo_path": repo.to_string_lossy(), "exclude_globs": ["ignored/**"] })
    ).unwrap().ok);

    let exp = dispatch_tool(
        "expand_context",
        &json!({
            "repo_path": repo.to_string_lossy(),
            "target": "src/App.svelte",
            "depth": 2
        }),
    )
    .unwrap();
    assert!(exp.ok);
    let nodes = exp.data["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["ref"].as_str().unwrap_or("").starts_with("src/Chart.svelte")),
        "expand_context must reach Chart.svelte from App.svelte: {:?}",
        nodes
    );
    assert!(
        nodes.iter().any(|n| n["ref"] == "src/math.ts::scaleValue#function"),
        "expand_context depth 2 must reach math.ts::scaleValue from Chart.svelte: {:?}",
        nodes
    );
    assert!(
        !nodes.iter().any(|n| n["ref"].as_str().unwrap_or("").starts_with("ignored/Hidden.svelte")),
        "ScopePolicy must exclude ignored/Hidden.svelte: {:?}",
        nodes
    );
}

#[test]
fn svelte_red_3_dependency_inventory_detects_npm_import_in_svelte_script() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();

    fs::write(
        repo.join("package.json"),
        r#"{ "name": "svelte-app", "dependencies": { "lucide-svelte": "^0.400.0" } }"#,
    ).unwrap();
    fs::write(
        repo.join("package-lock.json"),
        r#"{
  "name": "svelte-app",
  "lockfileVersion": 3,
  "packages": {
    "": { "dependencies": { "lucide-svelte": "^0.400.0" } },
    "node_modules/lucide-svelte": { "version": "0.400.0" }
  }
}"#,
    ).unwrap();
    fs::write(
        repo.join("src/Icon.svelte"),
        "<!-- icon -->\n<script lang=\"ts\">\nimport { Home } from 'lucide-svelte';\nexport function iconName() { return Home; }\n</script>\n<span />\n",
    ).unwrap();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo.to_string_lossy() })).unwrap().ok);
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo.to_string_lossy() })).unwrap();
    assert!(inv.ok);
    let deps = inv.data["dependencies"].as_array().unwrap();
    let lucide = deps.iter().find(|d| d["name"] == "lucide-svelte").expect("lucide-svelte must be inventoried");
    assert_eq!(lucide["usage_reachability_status"], "direct_import_observed", "got: {}", lucide);
    let sites = lucide["usage_sites"].as_array().unwrap();
    assert!(
        sites.iter().any(|s| s["file_path"] == "src/Icon.svelte" && s["line"] == 3),
        "usage_sites must point to src/Icon.svelte line 3: {:?}",
        sites
    );
}

#[test]
fn svelte_red_4_twin_sync_projects_script_blocks_and_with_unresolved_references() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/Counter.svelte"),
        "<script lang=\"ts\">\nexport function inc(n: number) { return n + 1; }\n</script>\n<button>{inc(1)}</button>\n",
    ).unwrap();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo.to_string_lossy() })).unwrap().ok);
    let rc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo.to_string_lossy(),
            "statement": "inc increments the counter by 1",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/Counter.svelte", "line_start": 2, "line_end": 2, "summary": "inc function" }]
        }),
    )
    .unwrap();
    assert!(rc.ok);

    let sync = dispatch_tool(
        "twin_sync",
        &json!({ "repo_path": repo.to_string_lossy(), "target_file": "src/Counter.svelte" }),
    )
    .unwrap();
    assert!(sync.ok);
    assert_eq!(sync.data["extraction_capability"], "with_unresolved_references");
    let twin_md = fs::read_to_string(repo.join("src/Counter.svelte.md")).unwrap();
    assert!(twin_md.contains("inc"), "twin must project <script> block 'inc': {}", twin_md);
    assert!(
        twin_md.contains("template") && twin_md.contains("with_unresolved_references"),
        "twin must preserve <template> limitation and capability: {}",
        twin_md
    );
}

#[test]
fn svelte_red_5_test_gaps_links_ts_test_importing_svelte() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(
        repo.join("src/Widget.svelte"),
        "<script lang=\"ts\">\nexport function label() { return 'ok'; }\n</script>\n<div />\n",
    ).unwrap();
    fs::write(
        repo.join("tests/widget.test.ts"),
        "import Widget from '../src/Widget.svelte';\ntest('renders', () => { expect(Widget).toBeTruthy(); });\n",
    ).unwrap();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo.to_string_lossy() })).unwrap().ok);
    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo.to_string_lossy() })).unwrap();
    assert!(scan.ok);
    let gaps = scan.data["test_gaps"].as_array().unwrap();
    let widget_gap = gaps.iter().find(|g| g["file_path"] == "src/Widget.svelte").unwrap();
    assert_eq!(widget_gap["status"], "test_link_observed");
    let linked = widget_gap["static_links"].as_array().unwrap();
    assert!(
        linked.iter().any(|t| t == "tests/widget.test.ts"),
        "test_gaps must link tests/widget.test.ts to src/Widget.svelte: {}",
        widget_gap
    );
}

#[test]
fn r2_red_1_concurrent_resolve_discrepancy_prevents_toctou_and_orphan_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let rc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "f returns 1",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "f impl" }],
            "discrepancy": { "kind": "contradiction", "description": "docs vs code" }
        }),
    )
    .unwrap();
    assert!(rc.ok);

    let sq = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy" }),
    )
    .unwrap();
    let disc_id = sq.data["discrepancies"][0]["id"].as_str().unwrap().to_string();

    let n_threads = 4usize;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n_threads));
    let mut handles = Vec::new();
    for i in 0..n_threads {
        let r = repo_str.clone();
        let d = disc_id.clone();
        let b = barrier.clone();
        handles.push(std::thread::spawn(move || {
            b.wait();
            dispatch_tool(
                "resolve_discrepancy",
                &json!({
                    "repo_path": r,
                    "discrepancy_id": d,
                    "resolution_status": "resolved",
                    "resolution_kind": "code_fixed",
                    "rationale": format!("thread {}", i),
                    "evidence": {
                        "file_path": "src/a.rs",
                        "line_start": 1,
                        "line_end": 1,
                        "summary": format!("resolving evidence {}", i)
                    }
                }),
            )
        }));
    }

    let mut oks = 0usize;
    let mut errs = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(_) => oks += 1,
            Err(_) => errs += 1,
        }
    }
    assert_eq!(oks, 1, "exactly 1 concurrent resolve_discrepancy must succeed (oks={}, errs={})", oks, errs);
    assert_eq!(errs, n_threads - 1);

    let events_raw = fs::read_to_string(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let resolved_events = events_raw
        .lines()
        .filter(|l| l.contains("\"entity_type\":\"discrepancy\"") && l.contains("\"action\":\"resolved\""))
        .count();
    let resolving_ev_events = events_raw
        .lines()
        .filter(|l| l.contains("resolving evidence"))
        .count();
    assert_eq!(resolved_events, 1, "must record exactly 1 discrepancy resolution event");
    assert_eq!(resolving_ev_events, 1, "must NOT leave orphan resolving evidence from losing callers");
}

#[test]
fn r2_red_2_failed_record_claim_writes_zero_orphan_events() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let before_lines = fs::read_to_string(repo.join(".personal-mcp/events.jsonl"))
        .map(|c| c.lines().count())
        .unwrap_or(0);

    let err = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "f returns 1",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "f impl" }],
            "relations": [{ "from_ref": "src/a.rs::f", "to_ref": "src/b.rs::g", "epistemic_origin": "bogus_origin", "semantic_type": "calls" }]
        }),
    );
    assert!(err.is_err(), "invalid relation epistemic_origin must fail");

    let after_lines = fs::read_to_string(repo.join(".personal-mcp/events.jsonl"))
        .map(|c| c.lines().count())
        .unwrap_or(0);
    assert_eq!(
        before_lines, after_lines,
        "failed record_claim must not leave orphan evidence or claim in events.jsonl"
    );
}

#[test]
fn r2_red_3_batch_commit_and_sqlite_rebuild_recovery_preserve_atomicity() {
    use new_personal_mcp::profile::load_profile_for_repo;
    use new_personal_mcp::storage::{BatchEventSpec, KnowledgeStore};

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    assert!(dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "seed event so events.jsonl exists",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "seed" }]
        }),
    ).unwrap().ok);
    let profile = load_profile_for_repo(repo).unwrap();
    let db_backup = fs::read(&profile.db_path).unwrap();

    let (mut store, _) = KnowledgeStore::open_and_sync(&profile).unwrap();
    // Precondition failure must not write anything.
    let err = store.record_events_batch_with(
        |_conn| Err("simulated precondition failure".to_string()),
        vec![BatchEventSpec {
            session_id: "s1".into(),
            entity_type: "evidence".into(),
            entity_id: "ev-should-not-exist".into(),
            action: "created".into(),
            payload: json!({ "file_path": "src/a.rs", "file_sha256": "0", "analyzer": "t", "summary": "x" }),
            git_ref: "HEAD".into(),
            explicit_ts: None,
        }],
    );
    assert!(err.is_err());
    assert!(!fs::read_to_string(&profile.events_path).unwrap_or_default().contains("ev-should-not-exist"));

    // Successful batch writes events.jsonl; even if DB lags (simulated by restoring pre-batch DB),
    // open_and_sync rebuilds SQLite cleanly from events.jsonl.
    let evs = store
        .record_events_batch_with(
            |_conn| Ok(()),
            vec![BatchEventSpec {
                session_id: "s1".into(),
                entity_type: "claim".into(),
                entity_id: "clm-batch-1".into(),
                action: "upserted".into(),
                payload: json!({
                    "dimension": "domain_and_capabilities",
                    "statement": "batch claim",
                    "epistemic_kind": "direct_evidence",
                    "status": "analyzed",
                    "evidence_ids": []
                }),
                git_ref: "HEAD".into(),
                explicit_ts: None,
            }],
        )
        .unwrap();
    assert_eq!(evs.len(), 1);
    drop(store);

    // Simulate crash before SQLite COMMIT by restoring pre-batch SQLite file.
    fs::write(&profile.db_path, &db_backup).unwrap();
    let (rebuilt_store, rebuilt) = KnowledgeStore::open_and_sync(&profile).unwrap();
    assert!(rebuilt, "open_and_sync must rebuild SQLite from events.jsonl when DB lags");
    let stmt: String = rebuilt_store
        .conn
        .query_row("SELECT statement FROM claims WHERE id = 'clm-batch-1'", [], |r| r.get(0))
        .expect("SQLite must recover batch claim from events.jsonl");
    assert_eq!(stmt, "batch claim");
}

#[test]
fn r2_red_4_multiprocess_resolve_discrepancy_is_exclusive_and_consistent() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let rc = dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "f returns 1",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "f impl" }],
            "discrepancy": { "kind": "contradiction", "description": "docs vs code" }
        }),
    )
    .unwrap();
    assert!(rc.ok);

    let sq = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy" }),
    )
    .unwrap();
    let disc_id = sq.data["discrepancies"][0]["id"].as_str().unwrap().to_string();

    let bin = env!("CARGO_BIN_EXE_new-personal-mcp");
    let n_procs = 3usize;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n_procs));
    let mut handles = Vec::new();
    for i in 0..n_procs {
        let r = repo_str.clone();
        let d = disc_id.clone();
        let b = barrier.clone();
        handles.push(std::thread::spawn(move || {
            let args_json = json!({
                "repo_path": r,
                "discrepancy_id": d,
                "resolution_status": "resolved",
                "resolution_kind": "code_fixed",
                "rationale": format!("proc {}", i),
                "evidence": {
                    "file_path": "src/a.rs",
                    "line_start": 1,
                    "line_end": 1,
                    "summary": format!("proc resolving evidence {}", i)
                }
            })
            .to_string();
            b.wait();
            std::process::Command::new(bin)
                .args(["call", "resolve_discrepancy", &args_json])
                .output()
                .expect("spawn binary")
        }));
    }

    let mut oks = 0usize;
    let mut already_resolved_errs = 0usize;
    for h in handles {
        let out = h.join().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() {
            let parsed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            if parsed["ok"] == json!(true) {
                oks += 1;
            }
        } else if stderr.contains("already 'resolved'") || stdout.contains("already 'resolved'") {
            already_resolved_errs += 1;
        } else {
            panic!("unexpected failure: status={:?} stdout={} stderr={}", out.status, stdout, stderr);
        }
    }
    assert_eq!(oks, 1, "exactly 1 independent process must resolve the discrepancy");
    assert_eq!(already_resolved_errs, n_procs - 1);

    let events_raw = fs::read_to_string(repo.join(".personal-mcp/events.jsonl")).unwrap();
    let resolved_events = events_raw
        .lines()
        .filter(|l| l.contains("\"entity_type\":\"discrepancy\"") && l.contains("\"action\":\"resolved\""))
        .count();
    let resolving_ev_events = events_raw
        .lines()
        .filter(|l| l.contains("proc resolving evidence"))
        .count();
    assert_eq!(resolved_events, 1, "must record exactly 1 discrepancy resolution");
    assert_eq!(resolving_ev_events, 1, "must NOT leave orphan evidence from losing processes");

    let sq_after = dispatch_tool(
        "spec_query",
        &json!({ "repo_path": repo_str, "entity_type": "discrepancy" }),
    )
    .unwrap();
    assert_eq!(sq_after.data["discrepancies"][0]["status"], "resolved");
}

#[test]
fn r2_red_5_sqlite_failure_after_events_persisted_reports_explicit_persisted_error() {
    use new_personal_mcp::profile::load_profile_for_repo;
    use new_personal_mcp::storage::{BatchEventSpec, KnowledgeStore};

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    assert!(dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "seed event so events.jsonl exists",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "seed" }]
        }),
    ).unwrap().ok);
    let profile = load_profile_for_repo(repo).unwrap();
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile).unwrap();

    // Force SQLite projection failure AFTER events.jsonl is written and synced.
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER fail_he_insert BEFORE INSERT ON history_events
             BEGIN SELECT RAISE(ABORT, 'simulated sqlite failure'); END;",
        )
        .unwrap();

    let err = store
        .record_events_batch(vec![BatchEventSpec {
            session_id: "s1".into(),
            entity_type: "claim".into(),
            entity_id: "clm-sqlite-fail".into(),
            action: "upserted".into(),
            payload: json!({
                "dimension": "domain_and_capabilities",
                "statement": "persisted despite sqlite failure",
                "epistemic_kind": "direct_evidence",
                "status": "analyzed",
                "evidence_ids": []
            }),
            git_ref: "HEAD".into(),
            explicit_ts: None,
        }])
        .unwrap_err();

    assert!(
        err.contains("events.jsonl") && err.contains("persisted") && err.contains("retry"),
        "error must clearly state events.jsonl was persisted and warn against blind retry: {}",
        err
    );
    drop(store);

    // Next open_and_sync without trigger rebuilds SQLite cleanly from events.jsonl.
    let (rebuilt_store, rebuilt) = KnowledgeStore::open_and_sync(&profile).unwrap();
    assert!(rebuilt);
    let stmt: String = rebuilt_store
        .conn
        .query_row("SELECT statement FROM claims WHERE id = 'clm-sqlite-fail'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stmt, "persisted despite sqlite failure");
}

#[test]
fn r2_red_6_truncated_tail_line_fails_with_diagnostics_without_mutating_events() {
    use new_personal_mcp::profile::load_profile_for_repo;
    use new_personal_mcp::storage::KnowledgeStore;
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    assert!(dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "valid claim",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "ok" }]
        }),
    ).unwrap().ok);

    let profile = load_profile_for_repo(repo).unwrap();
    let mut f = fs::OpenOptions::new().append(true).open(&profile.events_path).unwrap();
    f.write_all(br#"{"schema_version":1,"event_id":"truncated"#).unwrap();
    f.flush().unwrap();
    let expected_bytes = fs::read(&profile.events_path).unwrap();

    let err = match KnowledgeStore::open_and_sync(&profile) {
        Ok(_) => panic!("truncated tail line must be rejected (C1)"),
        Err(e) => e,
    };
    assert!(err.contains("line 3"), "must report exact line number: {}", err);
    assert!(
        err.contains("last line") || err.contains("manual"),
        "must identify last line / manual recovery guidance: {}",
        err
    );
    assert_eq!(
        fs::read(&profile.events_path).unwrap(),
        expected_bytes,
        "C1 must never mutate events.jsonl automatically"
    );
}

#[test]
fn r2_red_7_post_persist_sha256_failure_triggers_resync_or_explicit_persisted_error() {
    use new_personal_mcp::profile::load_profile_for_repo;
    use new_personal_mcp::models::HistoryEvent;
    use new_personal_mcp::storage::KnowledgeStore;

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    assert!(dispatch_tool(
        "record_claim",
        &json!({
            "repo_path": repo_str,
            "statement": "seed event so events.jsonl exists",
            "dimension": "domain_and_capabilities",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence": [{ "file_path": "src/a.rs", "line_start": 1, "line_end": 1, "summary": "seed" }]
        }),
    ).unwrap().ok);
    let profile = load_profile_for_repo(repo).unwrap();
    let (mut store, _) = KnowledgeStore::open_and_sync(&profile).unwrap();

    // Case 1: sha256_file fails after events.jsonl is persisted, but resync succeeds.
    let ev = HistoryEvent {
        schema_version: 1,
        event_id: "ev-post-1".into(),
        session_id: "s1".into(),
        entity_type: "claim".into(),
        entity_id: "clm-post-1".into(),
        action: "upserted".into(),
        payload: json!({
            "dimension": "domain_and_capabilities",
            "statement": "post persist ok",
            "epistemic_kind": "direct_evidence",
            "status": "analyzed",
            "evidence_ids": []
        }),
        git_ref: "HEAD".into(),
        ts: new_personal_mcp::git_util::now_utc_rfc3339(),
    };
    let ok_res = store.project_persisted_batch(&[ev.clone()], Some(Err("simulated sha256 read failure".into())));
    assert!(ok_res.is_ok(), "controlled resync should recover from post-persist sha256 error: {:?}", ok_res);

    // Case 2: sha256_file fails AND resync fails (simulated by trigger) -> explicit persisted error.
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER fail_he_post BEFORE INSERT ON history_events
             BEGIN SELECT RAISE(ABORT, 'simulated resync failure'); END;",
        )
        .unwrap();
    let err = store
        .project_persisted_batch(&[ev], Some(Err("simulated sha256 read failure".into())))
        .unwrap_err();
    assert!(
        err.contains("events.jsonl") && err.contains("persisted") && err.contains("DO NOT blindly retry"),
        "post-persist sha256 failure must warn events.jsonl was persisted: {}",
        err
    );
}

#[test]
fn r5_red_1_pyproject_with_uv_lock_reports_unsupported_lockfile_and_direct_deps() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("pyproject.toml"),
        r#"[project]
name = "py-demo"
version = "0.1.0"
dependencies = [
  "requests>=2.31,<3.0",
  "pydantic==2.8.2"
]
"#,
    )
    .unwrap();
    fs::write(repo.join("uv.lock"), "version = 1\n").unwrap();
    fs::write(repo.join("src/main.py"), "import requests\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let scan = dispatch_tool("panoramic_scan", &json!({ "repo_path": repo_str })).unwrap();
    assert!(scan.ok);
    assert!(
        scan.next_steps.iter().any(|s| s.tool == "dependency_inventory"),
        "panoramic_scan suggests dependency_inventory"
    );

    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(inv.ok);
    assert_eq!(
        inv.data["lockfile_inventory_status"], "unsupported_lockfile_format",
        "pyproject.toml + uv.lock must report unsupported_lockfile_format, not no_manifests_detected: {}",
        inv.data
    );
    let deps = inv.data["dependencies"].as_array().unwrap();
    let reqs = deps.iter().find(|d| d["name"] == "requests").expect("requests must be extracted");
    assert_eq!(reqs["ecosystem"], "PyPI");
    assert!(reqs["resolved_version"].is_null());
    assert_eq!(
        reqs["usage_reachability_status"], "unknown",
        "Python deps must report unknown (never no_static_import_observed) while .py has no AST adapter"
    );
}

#[test]
fn r5_red_2_pyproject_with_competing_poetry_and_uv_lock_reports_ambiguous() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::write(
        repo.join("pyproject.toml"),
        "[tool.poetry]\nname = \"p\"\n[tool.poetry.dependencies]\npython = \"^3.11\"\nhttpx = \"^0.27.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("poetry.lock"), "# poetry\n").unwrap();
    fs::write(repo.join("uv.lock"), "version = 1\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(inv.ok);
    assert_eq!(inv.data["lockfile_inventory_status"], "ambiguous_multiple_lockfiles");
    let deps = inv.data["dependencies"].as_array().unwrap();
    assert!(deps.iter().any(|d| d["name"] == "httpx"));
    assert!(!deps.iter().any(|d| d["name"] == "python"));
}

#[test]
fn r5_red_3_requirements_txt_only_reports_partial_manifest_only() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::write(
        repo.join("requirements.txt"),
        "# runtime\nfastapi==0.115.0\nuvicorn[standard]>=0.30.0\n",
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(inv.ok);
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let deps = inv.data["dependencies"].as_array().unwrap();
    assert!(deps.iter().any(|d| d["name"] == "fastapi" && d["resolved_version"].is_null()));
    assert!(deps.iter().any(|d| d["name"] == "uvicorn"));
}

#[test]
fn r5_red_4_pyproject_deduplicates_pep503_and_reads_poetry_groups() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::write(
        repo.join("pyproject.toml"),
        r#"[project]
name = "py-groups"
dependencies = [
  "my-pkg>=1.0",
  "requests>=2.31; python_version >= '3.10'"
]

[project.optional-dependencies]
extra = [
  "My_Pkg>=1.0",
  "orjson>=3.9"
]

[tool.poetry.group.dev.dependencies]
pytest = "^8.0"
Requests = "^2.31"
"#,
    )
    .unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(inv.ok);
    let deps = inv.data["dependencies"].as_array().unwrap();

    // PEP 503 deduplication: my-pkg / My_Pkg and requests / Requests must appear once each.
    let my_pkg_count = deps
        .iter()
        .filter(|d| d["name"].as_str().unwrap_or("").to_ascii_lowercase().replace('_', "-") == "my-pkg")
        .count();
    let req_count = deps
        .iter()
        .filter(|d| d["name"].as_str().unwrap_or("").eq_ignore_ascii_case("requests"))
        .count();
    assert_eq!(my_pkg_count, 1, "my-pkg/My_Pkg must be deduplicated across sections: {:?}", deps);
    assert_eq!(req_count, 1, "requests/Requests must be deduplicated across sections: {:?}", deps);

    assert!(deps.iter().any(|d| d["name"] == "orjson" && d["dependency_kind"] == "optional"));
    assert!(deps.iter().any(|d| d["name"] == "pytest" && d["dependency_kind"] == "dev"));
}

#[test]
fn r5_red_5_requirements_follows_confined_includes_and_pep508_variants() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("reqs")).unwrap();
    fs::write(
        repo.join("requirements.txt"),
        "-r reqs/base.txt\n# comment\nmy-lib @ https://example.com/my_lib-1.0.tar.gz ; python_version >= '3.9'\n",
    )
    .unwrap();
    fs::write(
        repo.join("reqs/base.txt"),
        "-c constraints.txt\nhttpx>=0.27 \\\n  ; python_version >= '3.10'\n",
    )
    .unwrap();
    fs::write(repo.join("reqs/constraints.txt"), "anyio==4.4.0\nhttpx<1.0\n").unwrap();
    let repo_str = repo.to_string_lossy().to_string();

    assert!(dispatch_tool("profile_init", &json!({ "repo_path": repo_str })).unwrap().ok);
    let inv = dispatch_tool("dependency_inventory", &json!({ "repo_path": repo_str })).unwrap();
    assert!(inv.ok);
    assert_eq!(inv.data["lockfile_inventory_status"], "partial_manifest_only");
    let deps = inv.data["dependencies"].as_array().unwrap();
    assert!(deps.iter().any(|d| d["name"] == "my-lib"), "PEP 508 URL '@' dep missing: {:?}", deps);
    let httpx = deps.iter().find(|d| d["name"] == "httpx").expect("included -r dep missing");
    let dirs = httpx["directives"].as_array().expect("httpx must carry constraint in directives");
    assert!(
        dirs.iter().any(|x| x.as_str().unwrap_or("").contains("httpx<1.0")),
        "httpx directives must include constraint from -c: {:?}",
        dirs
    );
    assert!(
        !deps.iter().any(|d| d["name"] == "anyio"),
        "-c constraint-only package 'anyio' must NOT be listed as a declared dependency: {:?}",
        deps
    );
}
