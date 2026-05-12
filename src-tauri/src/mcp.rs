use crate::db::{CardStatus, CreateCard, KanbanDb, UpdateCard};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, str::FromStr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub const MCP_ADDR: &str = "127.0.0.1:46327";
pub const MCP_ENDPOINT: &str = "/mcp";
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

pub fn spawn_http_server(db: KanbanDb) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = run_http_server(db).await {
            eprintln!("mitorero MCP server stopped: {error}");
        }
    });
}

async fn run_http_server(db: KanbanDb) -> anyhow::Result<()> {
    let listener = TcpListener::bind(MCP_ADDR).await?;

    loop {
        let (stream, _) = listener.accept().await?;
        let db = db.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = handle_connection(stream, db).await {
                eprintln!("mitorero MCP request failed: {error}");
            }
        });
    }
}

async fn handle_connection(mut stream: TcpStream, db: KanbanDb) -> anyhow::Result<()> {
    let request = read_http_request(&mut stream).await?;

    if !is_allowed_origin(&request.headers) {
        write_response(
            &mut stream,
            403,
            "Forbidden",
            "application/json",
            br#"{"error":"forbidden origin"}"#,
        )
        .await?;
        return Ok(());
    }

    match (request.method.as_str(), request.path.as_str()) {
        ("OPTIONS", MCP_ENDPOINT) => {
            write_response(&mut stream, 204, "No Content", "text/plain", b"").await?;
        }
        ("GET", MCP_ENDPOINT) => {
            write_response(
                &mut stream,
                200,
                "OK",
                "text/event-stream",
                b": mitorero ready\n\n",
            )
            .await?;
        }
        ("POST", MCP_ENDPOINT) => {
            let response = match serde_json::from_slice::<JsonRpcRequest>(&request.body) {
                Ok(request) => handle_request(&db, request).await,
                Err(error) => Some(error_response(Value::Null, -32700, error.to_string())),
            };

            if let Some(response) = response {
                let body = serde_json::to_vec(&response)?;
                write_response(&mut stream, 200, "OK", "application/json", &body).await?;
            } else {
                write_response(&mut stream, 202, "Accepted", "text/plain", b"").await?;
            }
        }
        _ => {
            write_response(
                &mut stream,
                404,
                "Not Found",
                "application/json",
                br#"{"error":"not found"}"#,
            )
            .await?;
        }
    }

    Ok(())
}

async fn handle_request(db: &KanbanDb, request: JsonRpcRequest) -> Option<JsonRpcResponse> {
    let id = request.id.unwrap_or(Value::Null);

    if id.is_null() {
        return None;
    }

    let result = match request.method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name": "mitorero",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "tools/list" => Ok(json!({
            "tools": tools()
        })),
        "tools/call" => call_tool(db, request.params).await,
        _ => Err(format!("method not found: {}", request.method)),
    };

    Some(match result {
        Ok(result) => success_response(id, result),
        Err(message) => error_response(id, -32603, message),
    })
}

async fn call_tool(db: &KanbanDb, params: Value) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing tool name".to_string())?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let value = match name {
        "list_cards" => json!(db.list_cards().await.map_err(|error| error.to_string())?),
        "create_card" => {
            let title = required_string(&args, "title")?;
            let description = optional_string(&args, "description");
            let status = optional_status(&args, "status")?;
            json!(db
                .create_card(CreateCard {
                    title,
                    description,
                    status,
                })
                .await
                .map_err(|error| error.to_string())?)
        }
        "update_card" => {
            let id = required_string(&args, "id")?;
            let title = optional_string(&args, "title");
            let description = optional_string(&args, "description");
            let status = optional_status(&args, "status")?;
            json!(db
                .update_card(
                    id,
                    UpdateCard {
                        title,
                        description,
                        status,
                    },
                )
                .await
                .map_err(|error| error.to_string())?)
        }
        "delete_card" => {
            let id = required_string(&args, "id")?;
            db.delete_card(id)
                .await
                .map_err(|error| error.to_string())?;
            json!({ "deleted": true })
        }
        "move_card" => {
            let id = required_string(&args, "id")?;
            let status = required_status(&args, "status")?;
            let position = args.get("position").and_then(Value::as_i64).unwrap_or(0);
            json!(db
                .move_card(id, status, position)
                .await
                .map_err(|error| error.to_string())?)
        }
        "set_card_dependencies" => {
            let id = required_string(&args, "id")?;
            let depends_on_ids = string_array(&args, "depends_on_ids")?;
            json!(db
                .set_card_dependencies(id, depends_on_ids)
                .await
                .map_err(|error| error.to_string())?)
        }
        _ => return Err(format!("unknown tool: {name}")),
    };

    Ok(json!({
        "content": [
            {
                "type": "text",
                "text": serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?
            }
        ],
        "structuredContent": value
    }))
}

fn tools() -> Value {
    json!([
        {
            "name": "list_cards",
            "description": "List all cards in the local Kanban board.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "create_card",
            "description": "Create a card. Status defaults to todo.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "status": { "type": "string", "enum": ["todo", "doing", "done"] }
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "update_card",
            "description": "Update a card title, description, or status.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "status": { "type": "string", "enum": ["todo", "doing", "done"] }
                },
                "required": ["id"],
                "additionalProperties": false
            }
        },
        {
            "name": "delete_card",
            "description": "Delete a card.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"],
                "additionalProperties": false
            }
        },
        {
            "name": "move_card",
            "description": "Move a card to a status column and position.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "status": { "type": "string", "enum": ["todo", "doing", "done"] },
                    "position": { "type": "integer", "minimum": 0 }
                },
                "required": ["id", "status"],
                "additionalProperties": false
            }
        },
        {
            "name": "set_card_dependencies",
            "description": "Replace the list of cards that this card depends on.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "depends_on_ids": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                },
                "required": ["id", "depends_on_ids"],
                "additionalProperties": false
            }
        }
    ])
}

fn required_string(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| format!("missing string argument: {key}"))
}

fn optional_string(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn required_status(args: &Value, key: &str) -> Result<CardStatus, String> {
    let value = required_string(args, key)?;
    CardStatus::from_str(&value).map_err(|error| error.to_string())
}

fn optional_status(args: &Value, key: &str) -> Result<Option<CardStatus>, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(CardStatus::from_str)
        .transpose()
        .map_err(|error| error.to_string())
}

fn string_array(args: &Value, key: &str) -> Result<Vec<String>, String> {
    args.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing array argument: {key}"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(ToString::to_string)
                .ok_or_else(|| format!("{key} must contain only strings"))
        })
        .collect()
}

fn success_response(id: Value, result: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    }
}

fn error_response(id: Value, code: i64, message: String) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(JsonRpcError { code, message }),
    }
}

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> anyhow::Result<HttpRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    let header_end;

    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            anyhow::bail!("connection closed before headers");
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > MAX_HEADER_BYTES + MAX_BODY_BYTES {
            anyhow::bail!("request too large");
        }
        if let Some(position) = find_header_end(&buffer) {
            header_end = position;
            break;
        }
        if buffer.len() > MAX_HEADER_BYTES {
            anyhow::bail!("headers too large");
        }
    }

    let header_text = std::str::from_utf8(&buffer[..header_end])?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing request line"))?;
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing method"))?
        .to_string();
    let path = request_parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing path"))?
        .split('?')
        .next()
        .unwrap_or(MCP_ENDPOINT)
        .to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let content_length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        anyhow::bail!("body too large");
    }

    let body_start = header_end + 4;
    while buffer.len() < body_start + content_length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            anyhow::bail!("connection closed before body");
        }
        buffer.extend_from_slice(&chunk[..read]);
    }

    Ok(HttpRequest {
        method,
        path,
        headers,
        body: buffer[body_start..body_start + content_length].to_vec(),
    })
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn is_allowed_origin(headers: &HashMap<String, String>) -> bool {
    let Some(origin) = headers.get("origin") else {
        return true;
    };

    matches!(
        origin.as_str(),
        "http://127.0.0.1:46327" | "http://localhost:46327" | "tauri://localhost"
    )
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> anyhow::Result<()> {
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: http://127.0.0.1:46327\r\n\
         Access-Control-Allow-Methods: POST, GET, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept, MCP-Protocol-Version, MCP-Session-Id\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}
