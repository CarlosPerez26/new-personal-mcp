use crate::engine::{dispatch_tool, tool_definitions};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use tiny_http::{Header, Method, Response, Server, StatusCode};

pub fn handle_jsonrpc_message(raw: &str) -> Option<Value> {
    let req: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {}", e) }
            }));
        }
    };

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));

    // Notifications have no "id"
    if id.is_none() {
        return None;
    }
    let id = id.unwrap();

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "new-personal-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions()
            }
        }),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match dispatch_tool(tool_name, &args) {
                Ok(envelope) => {
                    let text = serde_json::to_string_pretty(&envelope).unwrap_or_default();
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    })
                }
                Err(err_msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": json!({ "ok": false, "error": err_msg }).to_string() }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {}", method) }
        }),
    };

    Some(response)
}

pub fn run_stdio() -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("stdin read error: {}", e))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_jsonrpc_message(trimmed) {
            let out = serde_json::to_string(&resp)
                .map_err(|e| format!("Failed to serialize response: {}", e))?;
            writeln!(stdout, "{}", out).map_err(|e| format!("stdout write error: {}", e))?;
            stdout
                .flush()
                .map_err(|e| format!("stdout flush error: {}", e))?;
        }
    }
    Ok(())
}

pub fn run_http(bind_addr: &str) -> Result<(), String> {
    let server = Server::http(bind_addr)
        .map_err(|e| format!("Failed to bind HTTP server on {}: {}", bind_addr, e))?;
    eprintln!("new-personal-mcp Streamable HTTP listening on http://{}/mcp", bind_addr);

    for mut request in server.incoming_requests() {
        let url = request.url().to_string();
        let method = request.method().clone();

        if method == Method::Get && url == "/health" {
            let body = r#"{"status":"ok","service":"new-personal-mcp"}"#;
            let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = request.respond(Response::from_string(body).with_header(header));
            continue;
        }

        if method == Method::Post && (url == "/mcp" || url == "/") {
            let mut body = String::new();
            if let Err(e) = request.as_reader().read_to_string(&mut body) {
                let _ = request.respond(
                    Response::from_string(format!("{{\"error\":\"{}\"}}", e))
                        .with_status_code(StatusCode(400)),
                );
                continue;
            }

            match handle_jsonrpc_message(body.trim()) {
                Some(resp) => {
                    let json_str = serde_json::to_string(&resp).unwrap_or_default();
                    let header =
                        Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                    let _ = request.respond(Response::from_string(json_str).with_header(header));
                }
                None => {
                    let _ = request.respond(Response::empty(StatusCode(202)));
                }
            }
            continue;
        }

        let _ = request.respond(Response::empty(StatusCode(404)));
    }

    Ok(())
}
