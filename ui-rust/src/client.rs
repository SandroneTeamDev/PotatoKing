use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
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

pub fn read_connection(dir: &PathBuf) -> Result<Connection, String> {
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
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|error| error.to_string())?;
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        connection.token,
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("cannot send request: {error}"))?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|error| format!("cannot read response: {error}"))?;
    let body = response.split("\r\n\r\n").nth(1).unwrap_or("").trim();
    let value: Value = serde_json::from_str(body).map_err(|error| format!("invalid response: {error}"))?;
    if let Some(error) = value.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("request failed")
            .to_string());
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

pub fn snapshot(connection: &Connection) -> Result<Value, String> {
    call(connection, "snapshot", json!({}))
}

pub fn submit(connection: &Connection, text: &str) -> Result<Value, String> {
    call(connection, "trigger.submit", json!({ "text": text }))
}
