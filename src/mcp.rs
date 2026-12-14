use crate::engine::{dispatch_tool, tool_definitions};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use uuid::Uuid;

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

fn header_value<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn prefers_sse(accept: Option<&str>) -> bool {
    match accept {
        Some(val) => {
            let lower = val.to_lowercase();
            lower.contains("text/event-stream") && !lower.contains("application/json")
        }
        None => false,
    }
}

pub fn is_origin_allowed(origin: &str, allowed_origins_env: Option<&str>) -> bool {
    let norm = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    if norm.is_empty() {
        return false;
    }

    for scheme in ["http://", "https://"] {
        for host in ["localhost", "127.0.0.1", "[::1]"] {
            let exact = format!("{}{}", scheme, host);
            if norm == exact {
                return true;
            }
            let with_colon = format!("{}:", exact);
            if let Some(port) = norm.strip_prefix(&with_colon) {
                if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && port.parse::<u16>().is_ok() {
                    return true;
                }
            }
        }
    }

    if let Some(cfg) = allowed_origins_env {
        for entry in cfg.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if entry == "*" {
                return true;
            }
            if norm == entry.trim_end_matches('/').to_ascii_lowercase() {
                return true;
            }
        }
    }

    false
}

pub fn run_http(bind_addr: &str) -> Result<(), String> {
    let server = Server::http(bind_addr)
        .map_err(|e| format!("Failed to bind HTTP server on {}: {}", bind_addr, e))?;
    eprintln!(
        "new-personal-mcp Streamable HTTP listening on http://{}/mcp",
        bind_addr
    );
    serve_http_with_server(server, None)
}

pub fn serve_http_with_server(server: Server, max_requests: Option<usize>) -> Result<(), String> {
    let mut sessions: HashSet<String> = HashSet::new();
    let mut handled = 0usize;
    let allowed_origins_env = std::env::var("MCP_ALLOWED_ORIGINS").ok();

    for mut request in server.incoming_requests() {
        handled += 1;
        let url = request.url().to_string();
        let method = request.method().clone();

        if let Some(origin) = header_value(&request, "Origin") {
            if !is_origin_allowed(origin, allowed_origins_env.as_deref()) {
                let body = r#"{"error":"Forbidden: Origin not allowed"}"#;
                let ct = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                let _ = request.respond(
                    Response::from_string(body)
                        .with_status_code(StatusCode(403))
                        .with_header(ct),
                );
                if max_requests.map_or(false, |m| handled >= m) {
                    break;
                }
                continue;
            }
        }

        if method == Method::Get && url == "/health" {
            let body = r#"{"status":"ok","service":"new-personal-mcp"}"#;
            let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = request.respond(Response::from_string(body).with_header(header));
        } else if method == Method::Get && (url == "/mcp" || url == "/") {
            // Server does not push unsolicited SSE notifications; per MCP Streamable HTTP spec, return 405.
            let body = r#"{"error":"Method Not Allowed: server-initiated GET SSE stream is not enabled in MVP"}"#;
            let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = request.respond(
                Response::from_string(body)
                    .with_status_code(StatusCode(405))
                    .with_header(header),
            );
        } else if method == Method::Delete && (url == "/mcp" || url == "/") {
            let sid = header_value(&request, "Mcp-Session-Id").map(|s| s.to_string());
            match sid {
                Some(id) if sessions.remove(&id) => {
                    let _ = request.respond(Response::empty(StatusCode(200)));
                }
                _ => {
                    let _ = request.respond(Response::empty(StatusCode(404)));
                }
            }
        } else if method == Method::Post && (url == "/mcp" || url == "/") {
            let incoming_sid = header_value(&request, "Mcp-Session-Id").map(|s| s.to_string());
            let want_sse = prefers_sse(header_value(&request, "Accept"));

            let mut body = String::new();
            if let Err(e) = request.as_reader().read_to_string(&mut body) {
                let _ = request.respond(
                    Response::from_string(format!("{{\"error\":\"{}\"}}", e))
                        .with_status_code(StatusCode(400)),
                );
                if max_requests.map_or(false, |m| handled >= m) {
                    break;
                }
                continue;
            }

            let trimmed = body.trim();
            let parsed_req: Option<Value> = serde_json::from_str(trimmed).ok();
            let is_initialize = parsed_req
                .as_ref()
                .and_then(|v| v.get("method"))
                .and_then(|m| m.as_str())
                == Some("initialize");

            // Validate session if client sent Mcp-Session-Id on non-initialize request
            if !is_initialize {
                if let Some(ref sid) = incoming_sid {
                    if !sessions.contains(sid) {
                        let _ = request.respond(Response::empty(StatusCode(404)));
                        if max_requests.map_or(false, |m| handled >= m) {
                            break;
                        }
                        continue;
                    }
                }
            }

            let active_sid = if is_initialize {
                let new_sid = Uuid::new_v4().to_string();
                sessions.insert(new_sid.clone());
                Some(new_sid)
            } else {
                incoming_sid
            };

            match handle_jsonrpc_message(trimmed) {
                Some(resp) => {
                    let json_str = serde_json::to_string(&resp).unwrap_or_default();
                    let mut response = if want_sse {
                        let sse_body = format!("event: message\ndata: {}\n\n", json_str);
                        let ct = Header::from_bytes(
                            &b"Content-Type"[..],
                            &b"text/event-stream; charset=utf-8"[..],
                        )
                        .unwrap();
                        Response::from_string(sse_body).with_header(ct)
                    } else {
                        let ct = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                            .unwrap();
                        Response::from_string(json_str).with_header(ct)
                    };

                    if let Some(sid) = active_sid {
                        if let Ok(sh) = Header::from_bytes(&b"Mcp-Session-Id"[..], sid.as_bytes()) {
                            response = response.with_header(sh);
                        }
                    }
                    let _ = request.respond(response);
                }
                None => {
                    let mut response = Response::empty(StatusCode(202));
                    if let Some(sid) = active_sid {
                        if let Ok(sh) = Header::from_bytes(&b"Mcp-Session-Id"[..], sid.as_bytes()) {
                            response = response.with_header(sh);
                        }
                    }
                    let _ = request.respond(response);
                }
            }
        } else {
            let _ = request.respond(Response::empty(StatusCode(404)));
        }

        if max_requests.map_or(false, |m| handled >= m) {
            break;
        }
    }

    Ok(())
}
