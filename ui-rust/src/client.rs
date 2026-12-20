use crate::model::{CatalogHit, Snapshot, ToolBucket, UsageSummary};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Connection {
    pub port: u16,
    pub token: String,
}

pub fn default_data_dir() -> PathBuf {
    if cfg!(target_os = "windows") {
        std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("PotatoKing")
    } else if cfg!(target_os = "macos") {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Library/Application Support/PotatoKing")
    } else {
        std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                PathBuf::from(home).join(".local/share")
            })
            .join("potatoking")
    }
}

pub fn read_connection(dir: &Path) -> Result<Connection, String> {
    let text = std::fs::read_to_string(dir.join("connection.json"))
        .map_err(|error| format!("engine descriptor unavailable: {error}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let host = value.get("host").and_then(Value::as_str).unwrap_or("127.0.0.1");
    let port = value.get("port").and_then(Value::as_u64).unwrap_or(0);
    let token = value.get("token").and_then(Value::as_str).unwrap_or("");
    if host != "127.0.0.1" || port == 0 || port > 65535 || token.is_empty() {
        return Err("invalid local engine descriptor".to_string());
    }
    Ok(Connection { port: port as u16, token: token.to_string() })
}

pub fn call(connection: &Connection, method: &str, params: Value) -> Result<Value, String> {
    let payload = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", connection.port))
        .map_err(|error| format!("cannot reach engine: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(180)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        connection.token,
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("cannot send request: {error}"))?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| format!("cannot read response: {error}"))?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "invalid local HTTP response".to_string())?;
    let header = String::from_utf8_lossy(&response[..split]);
    if !header.starts_with("HTTP/1.1 200") && !header.starts_with("HTTP/1.0 200") {
        return Err(format!("local engine request failed: {}", header.lines().next().unwrap_or("")));
    }
    let body = &response[split + 4..];
    let value: Value = serde_json::from_slice(body).map_err(|error| format!("invalid response: {error}"))?;
    if let Some(error) = value.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("request failed")
            .to_string());
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

fn typed<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| format!("invalid engine payload: {error}"))
}

pub fn snapshot(connection: &Connection) -> Result<Snapshot, String> {
    typed(call(connection, "snapshot", json!({}))?)
}

pub fn submit(connection: &Connection, text: &str) -> Result<Value, String> {
    call(connection, "trigger.submit", json!({ "text": text }))
}

pub fn cancel(connection: &Connection, worker_id: &str) -> Result<Value, String> {
    call(connection, "task.cancel", json!({ "workerId": worker_id }))
}

pub fn ask_watchdog(connection: &Connection, question: &str) -> Result<Value, String> {
    call(connection, "watchdog.query", json!({ "question": question }))
}

pub fn register_provider(
    connection: &Connection,
    id: &str,
    kind: &str,
    base_url: &str,
    api_key: &str,
    models: &[String],
    headers: &Value,
    body: &Value,
) -> Result<Value, String> {
    let mut config = json!({
        "id": id,
        "kind": kind,
        "baseUrl": base_url,
        "models": models,
    });
    if !api_key.trim().is_empty() {
        config["apiKey"] = json!(api_key);
    }
    if headers.is_object() && headers.as_object().map(|value| !value.is_empty()).unwrap_or(false) {
        config["headers"] = headers.clone();
    }
    if body.is_object() && body.as_object().map(|value| !value.is_empty()).unwrap_or(false) {
        config["body"] = body.clone();
    }
    call(connection, "model.register", json!({ "config": config }))
}

pub fn probe(connection: &Connection) -> Result<Value, String> {
    call(connection, "model.probe", json!({}))
}

pub fn usage_summary(
    connection: &Connection,
    range: &str,
    granularity: &str,
) -> Result<UsageSummary, String> {
    typed(call(
        connection,
        "usage.summary",
        json!({ "range": range, "granularity": granularity }),
    )?)
}

pub fn usage_tools(connection: &Connection, range: &str) -> Result<Vec<ToolBucket>, String> {
    typed(call(connection, "usage.tools", json!({ "range": range }))?)
}

pub fn usage_export(connection: &Connection, range: &str, format: &str) -> Result<Value, String> {
    call(connection, "usage.export", json!({ "range": range, "format": format }))
}

pub fn cleanup_usage(connection: &Connection, keep_days: i64) -> Result<Value, String> {
    call(connection, "usage.cleanup", json!({ "keepDays": keep_days }))
}

pub fn price_status(connection: &Connection) -> Result<Value, String> {
    call(connection, "usage.prices", json!({}))
}

pub fn catalog_status(connection: &Connection) -> Result<Value, String> {
    call(connection, "model.catalogStatus", json!({}))
}

pub fn catalog_search(
    connection: &Connection,
    query: &str,
    provider: Option<&str>,
    reasoning: bool,
    limit: usize,
) -> Result<Vec<CatalogHit>, String> {
    typed(call(
        connection,
        "model.catalog",
        json!({
            "query": query,
            "provider": provider,
            "reasoning": reasoning,
            "limit": limit,
        }),
    )?)
}

pub fn model_capabilities(connection: &Connection, provider: &str, model: &str) -> Result<Value, String> {
    call(connection, "model.capabilities", json!({ "provider": provider, "model": model }))
}

pub fn sessions(connection: &Connection) -> Result<Value, String> {
    call(connection, "session.list", json!({}))
}

pub fn session_get(connection: &Connection, id: &str) -> Result<Value, String> {
    call(connection, "session.get", json!({ "id": id }))
}

pub fn memory_read(connection: &Connection, path: &str) -> Result<Value, String> {
    call(connection, "memory.read", json!({ "path": path }))
}

pub fn engine_stop(connection: &Connection) -> Result<Value, String> {
    call(connection, "engine.stop", json!({}))
}
