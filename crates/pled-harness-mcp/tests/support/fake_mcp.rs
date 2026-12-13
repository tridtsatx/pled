//! A tiny fake MCP server over stdio, the helper the crate's tests start as a child process.
//!
//! It is a binary of the crate (`pled-fake-mcp`, `test = false`) so the tests need no
//! interpreter: it runs the same on every OS. Behaviour switches, all by environment:
//!
//! - `FAKE_MCP_RESOURCES=1` / `FAKE_MCP_PROMPTS=1`: advertise and serve resources / prompts.
//! - `FAKE_MCP_PIDFILE=<path>`: write this process's id to the file before the first reply.
//! - `FAKE_MCP_START_GATE=<port>`: wait for a byte on a loopback connection before replying.
//! - `FAKE_MCP_CHILD_PIDFILE=<path>`: start an idle child of this server (`--idle`) and write
//!   its id to the file; the server is then the root of a process tree of two.

use std::io::{BufRead, Write};
use std::time::Duration;

use serde_json::{Value, json};

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

fn reply(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn text_result(text: &str, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn send(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// One line from stdin, `None` at the end of input. The lock is held for this read only: the
/// handlers read the client's answers themselves, so the main loop must not hold it.
fn read_line() -> Option<String> {
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

fn read_message() -> Option<Value> {
    serde_json::from_str(read_line()?.trim()).ok()
}

fn resources_list(id: &Value, params: &Value) -> Value {
    match params.get("cursor").and_then(Value::as_str) {
        None => reply(
            id,
            json!({
                "resources": [{
                    "uri": "fake://resource1",
                    "name": "Resource 1",
                    "description": "First test resource",
                    "mimeType": "text/plain",
                }],
                "nextCursor": "res_page_2",
            }),
        ),
        Some("res_page_2") => reply(
            id,
            json!({"resources": [{
                "uri": "fake://resource2",
                "name": "Resource 2",
                "description": "Second test resource",
                "mimeType": "image/png",
            }]}),
        ),
        Some(_) => reply(id, json!({"resources": []})),
    }
}

fn resources_read(id: &Value, params: &Value) -> Value {
    let uri = params.get("uri").and_then(Value::as_str);
    if uri == Some("fake://resource1") {
        reply(
            id,
            json!({"contents": [{
                "uri": "fake://resource1",
                "mimeType": "text/plain",
                "text": "content of resource1",
            }]}),
        )
    } else {
        reply(
            id,
            json!({"contents": [{"uri": uri, "mimeType": "image/png", "blob": "aW1hZ2VkYXRh"}]}),
        )
    }
}

fn prompts_list(id: &Value) -> Value {
    reply(
        id,
        json!({"prompts": [{
            "name": "test_prompt",
            "description": "A test prompt",
            "arguments": [{
                "name": "topic",
                "description": "The prompt topic",
                "required": true,
            }],
        }]}),
    )
}

fn prompts_get(id: &Value, params: &Value) -> Value {
    let topic = params
        .get("arguments")
        .and_then(|a| a.get("topic"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    reply(
        id,
        json!({
            "description": "Rendered test prompt",
            "messages": [{
                "role": "user",
                "content": {"type": "text", "text": format!("Tell me about {topic}")},
            }],
        }),
    )
}

fn tools_list(id: &Value, params: &Value) -> Value {
    match params.get("cursor").and_then(Value::as_str) {
        None => reply(
            id,
            json!({
                "tools": [{
                    "name": "echo",
                    "description": "Echoes arguments",
                    "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
                }],
                "nextCursor": "page_2",
            }),
        ),
        Some("page_2") => reply(
            id,
            json!({"tools": [
                {"name": "fail", "description": "Fails tool call", "inputSchema": {"type": "object"}},
                {"name": "slow", "description": "Sleeps 3 seconds", "inputSchema": {"type": "object"}},
            ]}),
        ),
        Some(_) => reply(id, json!({"tools": []})),
    }
}

/// Send a request to the client and read its answer, the way a server asks for sampling.
fn ask_client(request_id: u64, method: &str, params: Value) -> Option<Value> {
    send(&json!({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}));
    read_message()
}

fn call_sampling(id: &Value) -> Value {
    let params = json!({
        "messages": [{
            "role": "user",
            "content": {"type": "text", "text": "hello AI from fake_mcp"},
        }],
        "maxTokens": 4096,
    });
    let text = ask_client(8888, "sampling/createMessage", params)
        .and_then(|r| r["result"]["content"]["text"].as_str().map(str::to_owned));
    match text {
        Some(text) => reply(
            id,
            text_result(&format!("sampling response received: {text}"), false),
        ),
        None => reply(id, text_result("sampling failed: no usable reply", true)),
    }
}

fn call_server_request(id: &Value) -> Value {
    let code =
        ask_client(9999, "custom/request", json!({})).and_then(|r| r["error"]["code"].as_i64());
    if code == Some(-32601) {
        reply(
            id,
            text_result("server request handled successfully", false),
        )
    } else {
        reply(id, text_result("failed to get -32601 error", true))
    }
}

/// The arguments as `{"key": value}`: sorted keys (`serde_json` keeps them sorted) and a space
/// after each colon, the shape the tests look for in the echo.
fn spaced_json(args: &Value) -> String {
    let Some(map) = args.as_object() else {
        return args.to_string();
    };
    let fields: Vec<String> = map.iter().map(|(k, v)| format!("{k:?}: {v}")).collect();
    format!("{{{}}}", fields.join(", "))
}

/// `echo`: the arguments back as text. `_media` adds an image and an embedded text resource;
/// `_big` replaces the text with that many `x`.
fn echo(id: &Value, args: &Value) -> Value {
    let text = match args.get("_big").and_then(Value::as_u64) {
        Some(n) => "x".repeat(usize::try_from(n).unwrap_or(0)),
        None => spaced_json(args),
    };
    let mut content = vec![json!({"type": "text", "text": text})];
    if args
        .get("_media")
        .is_some_and(|m| m.as_bool() == Some(true))
    {
        content.push(json!({"type": "image", "data": "aW1hZ2VkYXRh", "mimeType": "image/png"}));
        content.push(json!({"type": "resource", "resource": {
            "uri": "fake://r", "text": "resource text", "mimeType": "text/plain",
        }}));
    }
    reply(id, json!({"content": content, "isError": false}))
}

fn tools_call(id: &Value, params: &Value) -> Value {
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match params.get("name").and_then(Value::as_str) {
        Some("echo") => echo(id, &args),
        Some("test_sampling") => call_sampling(id),
        Some("fail") => reply(id, text_result("failed intentionally", true)),
        Some("slow") => {
            std::thread::sleep(Duration::from_secs(3));
            reply(id, text_result("slow done", false))
        }
        Some("count_and_wait") => {
            let path = args["counter"].as_str().unwrap();
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap()
                .write_all(b"1")
                .unwrap();
            loop {
                std::thread::park();
            }
        }
        Some("crash_once") => {
            let flag_file = args.get("flag_file").and_then(Value::as_str);
            if flag_file.is_some_and(|f| std::path::Path::new(f).exists()) {
                return reply(id, text_result("recovered after restart", false));
            }
            if let Some(f) = flag_file {
                let _ = std::fs::write(f, "1");
            }
            std::process::exit(1);
        }
        Some("test_server_request") => call_server_request(id),
        other => reply(
            id,
            text_result(&format!("unknown tool: {}", other.unwrap_or("None")), true),
        ),
    }
}

fn handle(method: &str, id: &Value, params: &Value) -> Value {
    let resources = flag("FAKE_MCP_RESOURCES");
    let prompts = flag("FAKE_MCP_PROMPTS");
    match method {
        "initialize" => {
            if let Ok(path) = std::env::var("FAKE_MCP_HANDSHAKE_GATE") {
                std::fs::write(format!("{path}.ready"), "ready").unwrap();
                while !std::path::Path::new(&path).exists() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            let mut caps = json!({"tools": {}});
            if resources {
                caps["resources"] = json!({});
            }
            if prompts {
                caps["prompts"] = json!({});
            }
            reply(
                id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": caps,
                    "serverInfo": {"name": "fake_mcp", "version": "0.1.0"},
                }),
            )
        }
        "resources/list" if resources => resources_list(id, params),
        "resources/read" if resources => resources_read(id, params),
        "prompts/list" if prompts => prompts_list(id),
        "prompts/get" if prompts => prompts_get(id, params),
        "tools/list" => tools_list(id, params),
        "tools/call" => tools_call(id, params),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {method}")},
        }),
    }
}

/// Record the ids the process-tree tests look for, and start the idle child they ask for.
fn announce() {
    if let Ok(port) = std::env::var("FAKE_MCP_START_GATE") {
        let mut gate = std::net::TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
        std::io::Read::read_exact(&mut gate, &mut [0]).unwrap();
    }
    if let Ok(path) = std::env::var("FAKE_MCP_PIDFILE") {
        let _ = std::fs::write(path, std::process::id().to_string());
    }
    if let Ok(path) = std::env::var("FAKE_MCP_CHILD_PIDFILE")
        && let Ok(exe) = std::env::current_exe()
        && let Ok(child) = std::process::Command::new(exe)
            .arg("--idle")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    {
        let _ = std::fs::write(path, child.id().to_string());
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--idle") {
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    announce();
    while let Some(line) = read_line() {
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        // A notification (no id) gets no reply.
        let Some(id) = msg.get("id").filter(|id| !id.is_null()) else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        send(&handle(method, id, &params));
    }
}
