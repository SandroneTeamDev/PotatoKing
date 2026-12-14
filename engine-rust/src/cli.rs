use crate::engine::Engine;
use crate::ipc;
use crate::store::Store;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;

pub fn default_data_directory() -> PathBuf {
    if cfg!(target_os = "windows") {
        std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("PotatoKing")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support/PotatoKing")
    } else {
        std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home().join(".local/share"))
            .join("potatoking")
    }
}

fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

struct Args {
    command: String,
    data_dir: PathBuf,
    port: u16,
    positional: Vec<String>,
}

fn parse_args(raw: &[String]) -> Args {
    let mut command = "serve".to_string();
    let mut data_dir = default_data_directory();
    let mut port = 0u16;
    let mut positional = Vec::new();
    let mut index = 0;
    let mut command_taken = false;
    while index < raw.len() {
        let item = raw[index].clone();
        match item.as_str() {
            "--data-dir" => {
                if let Some(value) = raw.get(index + 1) {
                    data_dir = PathBuf::from(value);
                    index += 1;
                }
            }
            "--port" => {
                if let Some(value) = raw.get(index + 1) {
                    port = value.parse().unwrap_or(0);
                    index += 1;
                }
            }
            other if !other.starts_with('-') && !command_taken => {
                command = other.to_string();
                command_taken = true;
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }
    Args { command, data_dir, port, positional }
}

pub async fn run(raw: Vec<String>) -> i32 {
    let args = parse_args(&raw);
    match args.command.as_str() {
        "serve" => serve(args).await,
        "status" => request(&args, "snapshot", json!({})),
        "stop" => request(&args, "engine.stop", json!({})),
        "send" => request(&args, "trigger.submit", json!({ "text": args.positional.join(" ") })),
        _ => {
            eprintln!("Usage: potatoking [serve|status|stop|send] [--data-dir PATH] [TEXT]");
            1
        }
    }
}

async fn serve(args: Args) -> i32 {
    let store = match Store::open(&args.data_dir) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("cannot open data directory: {error}");
            return 1;
        }
    };
    let engine = Engine::new(store, args.data_dir.clone());
    let (address, shutdown) = match ipc::serve(engine.clone(), &args.data_dir, args.port).await {
        Ok(value) => value,
        Err(error) => {
            eprintln!("cannot start ipc listener: {error}");
            return 1;
        }
    };
    println!("PotatoKing local engine listening on 127.0.0.1:{}", address.port());

    let watchdog = engine.clone();
    let heartbeat = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            watchdog.heartbeat();
        }
    });

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = wait_for_stop(engine.clone()) => {}
    }

    heartbeat.abort();
    let _ = shutdown.send(());
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let _ = std::fs::remove_file(std::path::Path::new(&args.data_dir).join("connection.json"));
    0
}

async fn wait_for_stop(engine: std::sync::Arc<Engine>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if engine.stopping() {
            return;
        }
    }
}

fn request(args: &Args, method: &str, params: Value) -> i32 {
    let descriptor = args.data_dir.join("connection.json");
    let text = match std::fs::read_to_string(&descriptor) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("cannot read connection descriptor: {error}");
            return 1;
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("invalid connection descriptor: {error}");
            return 1;
        }
    };
    let host = value.get("host").and_then(Value::as_str).unwrap_or("127.0.0.1");
    let port = value.get("port").and_then(Value::as_u64).unwrap_or(0);
    let token = value.get("token").and_then(Value::as_str).unwrap_or("");
    if host != "127.0.0.1" || port == 0 || port > 65535 || token.is_empty() {
        eprintln!("invalid local engine descriptor");
        return 1;
    }

    let payload = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let mut stream = match TcpStream::connect(("127.0.0.1", port as u16)) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("cannot reach the engine: {error}");
            return 1;
        }
    };
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    if stream.write_all(request.as_bytes()).is_err() {
        eprintln!("cannot send the request");
        return 1;
    }
    let mut response = String::new();
    if stream.read_to_string(&mut response).is_err() {
        eprintln!("cannot read the response");
        return 1;
    }
    let body = response.split("\r\n\r\n").nth(1).unwrap_or("").trim();
    match serde_json::from_str::<Value>(body) {
        Ok(value) => {
            if let Some(error) = value.get("error") {
                eprintln!("{}", error.get("message").and_then(Value::as_str).unwrap_or("request failed"));
                return 1;
            }
            let pretty = value.get("result").cloned().unwrap_or(Value::Null);
            println!("{}", serde_json::to_string_pretty(&pretty).unwrap_or_default());
            0
        }
        Err(_) => {
            eprintln!("unexpected response from the engine");
            1
        }
    }
}
