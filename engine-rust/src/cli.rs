use crate::engine::Engine;
use crate::ipc;
use crate::store::Store;
use chrono::{DateTime, Local};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

pub const APP_VERSION: &str = "v0.0.1-rc1-alpha3";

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

const USAGE: &str = "\
PotatoKing CLI

Usage: potatoking [--data-dir PATH] [--json] <command> [args]

Commands:
  serve [--port N]                 run the local engine in the foreground
  status                            engine snapshot
  send <text...>                    submit a trigger to the router
  tasks                             list tasks
  task <id>                         show a task
  cancel <worker>                   cancel a running worker
  flows [--limit N] [--kind K]     inspect the event timeline
  sessions [--limit N]             list persisted sessions
  session <id>                      show one session
  usage [--range R] [--granularity G]
  usage-tools [--range R]
  usage-errors [--range R]
  usage-export [--range R] [--format csv|json] [--out PATH]
  usage-cleanup [--days N]
  prices                            price table status
  models                            registered providers
  model-add <id> [--kind K] [--base-url URL] [--api-key KEY] [--models m1,m2]
            [--headers JSON] [--body JSON]
  model-probe                       probe configured providers
  catalog [query] [--limit N] [--reasoning]
  capabilities <provider> <model>
  watchdog                          watchdog state
  ask <question...>                 ask the watchdog
  memory <path>                     read a memory file
  stop                              stop the local engine
  version                           print the version
";

struct Invocation {
    command: String,
    data_dir: PathBuf,
    port: u16,
    json: bool,
    positional: Vec<String>,
    flags: HashMap<String, String>,
}

fn parse_invocation(raw: &[String]) -> Result<Invocation, String> {
    let mut command = String::new();
    let mut data_dir = default_data_directory();
    let mut port: u16 = 0;
    let mut json = false;
    let mut positional = Vec::new();
    let mut flags = HashMap::new();
    let value_options = [
        "--data-dir",
        "--port",
        "--range",
        "--granularity",
        "--format",
        "--out",
        "--limit",
        "--kind",
        "--days",
        "--base-url",
        "--api-key",
        "--models",
        "--headers",
        "--body",
        "--keep-days",
    ];
    let mut index = 0;
    while index < raw.len() {
        let item = raw[index].clone();
        let (name, inline) = match item.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
            _ => (item.clone(), None),
        };
        if name == "--json" {
            json = true;
            index += 1;
            continue;
        }
        if name == "--help" || name == "-h" {
            print!("{USAGE}");
            std::process::exit(0);
        }
        if name == "--version" || name == "-V" {
            println!("{APP_VERSION}");
            std::process::exit(0);
        }
        if value_options.contains(&name.as_str()) {
            let value = match inline {
                Some(value) => value,
                None => {
                    index += 1;
                    raw.get(index).cloned().ok_or_else(|| format!("{name} requires a value"))?
                }
            };
            match name.as_str() {
                "--data-dir" => data_dir = PathBuf::from(value),
                "--port" => {
                    port = value
                        .parse::<u16>()
                        .map_err(|_| format!("invalid port: {value}"))?;
                }
                other => {
                    flags.insert(other.trim_start_matches("--").to_string(), value);
                }
            }
            index += 1;
            continue;
        }
        if name == "--reasoning" {
            flags.insert("reasoning".to_string(), "true".to_string());
            index += 1;
            continue;
        }
        if item.starts_with("--") {
            return Err(format!("unknown option: {item}"));
        }
        if command.is_empty() {
            command = item;
        } else {
            positional.push(item);
        }
        index += 1;
    }
    if command.is_empty() {
        command = "help".to_string();
    }
    Ok(Invocation { command, data_dir, port, json, positional, flags })
}

fn exit_usage(message: &str) -> i32 {
    eprintln!("error: {message}");
    eprintln!();
    eprint!("{USAGE}");
    2
}

struct Wire {
    host: String,
    port: u16,
    token: String,
    pid: u64,
}

fn read_wire(data_dir: &PathBuf) -> Result<Wire, String> {
    let text = std::fs::read_to_string(data_dir.join("connection.json"))
        .map_err(|error| format!("engine descriptor unavailable: {error}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| format!("invalid descriptor: {error}"))?;
    let host = value.get("host").and_then(Value::as_str).unwrap_or("");
    let port = value.get("port").and_then(Value::as_u64).unwrap_or(0);
    let token = value.get("token").and_then(Value::as_str).unwrap_or("");
    let pid = value.get("pid").and_then(Value::as_u64).unwrap_or(0);
    if host != "127.0.0.1" || port == 0 || port > 65535 || token.is_empty() {
        return Err("invalid local engine descriptor".to_string());
    }
    Ok(Wire { host: host.to_string(), port: port as u16, token: token.to_string(), pid })
}

fn rpc(args: &Invocation, method: &str, params: Value) -> Result<Value, String> {
    let wire = read_wire(&args.data_dir)?;
    let payload = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let mut stream = TcpStream::connect((wire.host.as_str(), wire.port))
        .map_err(|error| format!("cannot reach the engine at {}:{}: {error}", wire.host, wire.port))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(300)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        wire.host,
        wire.token,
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
    let status_line = header.lines().next().unwrap_or("");
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return Err(format!("engine rejected the request: {status_line}"));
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

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()));
}

pub async fn run(raw: Vec<String>) -> i32 {
    let args = match parse_invocation(&raw) {
        Ok(args) => args,
        Err(message) => return exit_usage(&message),
    };
    match args.command.as_str() {
        "help" => {
            print!("{USAGE}");
            0
        }
        "version" => {
            println!("{APP_VERSION}");
            0
        }
        "serve" => serve(args).await,
        "status" => command_status(&args),
        "send" | "submit" => command_send(&args),
        "tasks" | "list" => command_tasks(&args),
        "task" => command_task(&args),
        "cancel" => command_cancel(&args),
        "flows" | "events" => command_flows(&args),
        "sessions" => command_sessions(&args),
        "session" => command_session(&args),
        "usage" => command_usage(&args),
        "usage-tools" | "tools" => command_usage_tools(&args),
        "usage-errors" | "errors" => command_usage_errors(&args),
        "usage-export" | "export" => command_usage_export(&args),
        "usage-cleanup" | "cleanup" => command_cleanup(&args),
        "prices" => command_prices(&args),
        "models" => command_models(&args),
        "model-add" => command_model_add(&args),
        "model-probe" => command_model_probe(&args),
        "catalog" => command_catalog(&args),
        "capabilities" => command_capabilities(&args),
        "watchdog" => command_watchdog(&args),
        "ask" => command_ask(&args),
        "memory" => command_memory(&args),
        "stop" => command_stop(&args),
        other => exit_usage(&format!("unknown command: {other}")),
    }
}

fn digits(value: u64) -> String {
    let text = value.to_string();
    let mut out = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index > 0 && (text.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn money(value: f64) -> String {
    if value == 0.0 {
        "$0".to_string()
    } else if value.abs() < 0.001 {
        format!("${value:.6}")
    } else {
        format!("${value:.4}")
    }
}

fn stamp(value: i64) -> String {
    match DateTime::from_timestamp_millis(value) {
        Some(time) => time.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string(),
        None => value.to_string(),
    }
}

fn table(headers: &[&str], rows: Vec<Vec<String>>) {
    let mut widths: Vec<usize> = headers.iter().map(|value| value.chars().count()).collect();
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            if index < widths.len() {
                let width = cell.chars().count();
                if width > widths[index] {
                    widths[index] = width;
                }
            }
        }
    }
    let print_row = |cells: &[String]| {
        let mut line = String::new();
        for (index, cell) in cells.iter().enumerate() {
            let width = widths[index];
            let padding = width.saturating_sub(cell.chars().count());
            line.push_str(cell);
            if index + 1 < cells.len() {
                line.push_str(&" ".repeat(padding + 2));
            }
        }
        println!("{}", line.trim_end());
    };
    let header_cells: Vec<String> = headers.iter().map(|value| value.to_string()).collect();
    print_row(&header_cells);
    let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width.max(&1))).collect();
    print_row(&rule);
    for row in rows {
        print_row(&row);
    }
}

fn text_of(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn number_of(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn flag_number(args: &Invocation, key: &str, fallback: usize) -> Result<usize, String> {
    match args.flags.get(key) {
        None => Ok(fallback),
        Some(raw) => match raw.parse::<usize>() {
            Ok(value) if value > 0 => Ok(value),
            _ => Err(format!("--{key} must be a positive number: {raw}")),
        },
    }
}

fn command_status(args: &Invocation) -> i32 {
    match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
                return 0;
            }
            let snapshot = value;
            println!("engine      online");
            println!("model       {}", if snapshot["modelConfigured"].as_bool().unwrap_or(false) { "configured" } else { "not configured" });
            println!("message     {}", text_of(&snapshot, "message"));
            println!("uptime      {}", crate::usage::format_uptime(number_of(&snapshot, "uptimeMs")));
            println!("flows       {}", snapshot["flows"].as_array().map(|list| list.len()).unwrap_or(0));
            println!("tasks       {}", snapshot["tasks"].as_array().map(|list| list.len()).unwrap_or(0));
            println!("workers     {}", snapshot["workers"].as_array().map(|list| list.len()).unwrap_or(0));
            println!("providers   {}", snapshot["providers"].as_array().map(|list| list.len()).unwrap_or(0));
            let watchdog = &snapshot["watchdog"];
            println!(
                "watchdog    {} ({} alerts)",
                if watchdog["healthy"].as_bool().unwrap_or(false) { "healthy" } else { "attention" },
                watchdog["alerts"].as_array().map(|list| list.len()).unwrap_or(0)
            );
            0
        }
    }
}

fn command_send(args: &Invocation) -> i32 {
    let text = args.positional.join(" ");
    if text.trim().is_empty() {
        return exit_usage("send requires text");
    }
    match rpc(args, "trigger.submit", json!({ "text": text })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                let state = text_of(&value, "state");
                if state == "pending_configuration" {
                    println!("{} {state} (waiting for a configured model)", text_of(&value, "triggerId"));
                } else {
                    println!("{} {state}", text_of(&value, "triggerId"));
                }
            }
            0
        }
    }
}

fn command_tasks(args: &Invocation) -> i32 {
    match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(snapshot) => {
            if args.json {
                print_json(&snapshot["tasks"]);
                return 0;
            }
            let tasks = snapshot["tasks"].as_array().cloned().unwrap_or_default();
            if tasks.is_empty() {
                println!("no tasks");
                return 0;
            }
            let rows: Vec<Vec<String>> = tasks
                .iter()
                .map(|task| {
                    vec![
                        text_of(task, "id").chars().take(14).collect(),
                        text_of(task, "status"),
                        text_of(task, "title"),
                    ]
                })
                .collect();
            table(&["id", "status", "title"], rows);
            0
        }
    }
}

fn command_task(args: &Invocation) -> i32 {
    let needle = match args.positional.first() {
        Some(value) => value,
        None => return exit_usage("task requires an id"),
    };
    match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(snapshot) => {
            let tasks = snapshot["tasks"].as_array().cloned().unwrap_or_default();
            let found = tasks
                .iter()
                .find(|task| text_of(task, "id").starts_with(needle.as_str()));
            match found {
                None => {
                    eprintln!("error: task not found: {needle}");
                    1
                }
                Some(task) => {
                    if args.json {
                        print_json(task);
                        return 0;
                    }
                    println!("id       {}", text_of(task, "id"));
                    println!("title    {}", text_of(task, "title"));
                    println!("status   {}", text_of(task, "status"));
                    println!("worker   {}", text_of(task, "assignedWorker"));
                    println!("created  {}", stamp(task["createdAt"].as_i64().unwrap_or(0)));
                    println!("updated  {}", stamp(task["updatedAt"].as_i64().unwrap_or(0)));
                    if let Some(result) = task.get("result") {
                        if !result.is_null() {
                            println!();
                            match result.as_str() {
                                Some(text) => println!("{text}"),
                                None => print_json(result),
                            }
                        }
                    }
                    0
                }
            }
        }
    }
}

fn command_cancel(args: &Invocation) -> i32 {
    let needle = match args.positional.first() {
        Some(value) => value.clone(),
        None => return exit_usage("cancel requires a worker id"),
    };
    let worker = match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            return 1;
        }
        Ok(snapshot) => {
            let workers = snapshot["workers"].as_array().cloned().unwrap_or_default();
            workers
                .iter()
                .find(|worker| text_of(worker, "id") == needle)
                .or_else(|| workers.iter().find(|worker| text_of(worker, "id").starts_with(needle.as_str())))
                .map(|worker| text_of(worker, "id"))
        }
    };
    let worker = match worker {
        Some(value) => value,
        None => {
            eprintln!("error: worker not found: {needle}");
            return 1;
        }
    };
    match rpc(args, "task.cancel", json!({ "workerId": worker })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if value["cancelled"].as_bool().unwrap_or(false) {
                if args.json {
                    print_json(&value);
                } else {
                    println!("cancelled {needle}");
                }
                0
            } else {
                eprintln!("error: worker is no longer running: {needle}");
                1
            }
        }
    }
}

fn command_flows(args: &Invocation) -> i32 {
    match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(snapshot) => {
            let mut flows = snapshot["flows"].as_array().cloned().unwrap_or_default();
            if let Some(kind) = args.flags.get("kind") {
                flows.retain(|flow| text_of(flow, "type") == *kind);
            }
            let limit = match flag_number(args, "limit", 40) {
                Ok(value) => value,
                Err(message) => return exit_usage(&message),
            };
            if flows.len() > limit {
                let start = flows.len() - limit;
                flows = flows.split_off(start);
            }
            if args.json {
                print_json(&Value::Array(flows));
                return 0;
            }
            if flows.is_empty() {
                println!("no events");
                return 0;
            }
            let rows: Vec<Vec<String>> = flows
                .iter()
                .map(|flow| {
                    vec![
                        stamp(flow["timestamp"].as_i64().unwrap_or(0)),
                        text_of(flow, "type"),
                        text_of(flow, "label"),
                    ]
                })
                .collect();
            table(&["time", "type", "label"], rows);
            0
        }
    }
}

fn command_sessions(args: &Invocation) -> i32 {
    match rpc(args, "session.list", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            let mut sessions = value.as_array().cloned().unwrap_or_default();
            let limit = match flag_number(args, "limit", 50) {
                Ok(value) => value,
                Err(message) => return exit_usage(&message),
            };
            sessions.truncate(limit);
            if args.json {
                print_json(&Value::Array(sessions));
                return 0;
            }
            if sessions.is_empty() {
                println!("no sessions");
                return 0;
            }
            let rows: Vec<Vec<String>> = sessions
                .iter()
                .map(|session| {
                    vec![
                        text_of(session, "id").chars().take(14).collect(),
                        text_of(session, "role"),
                        text_of(session, "modelId"),
                        session["subscriptions"].as_array().map(|list| list.len()).unwrap_or(0).to_string(),
                    ]
                })
                .collect();
            table(&["id", "role", "model", "threads"], rows);
            0
        }
    }
}

fn command_session(args: &Invocation) -> i32 {
    let needle = match args.positional.first() {
        Some(value) => value.clone(),
        None => return exit_usage("session requires an id"),
    };
    let found = match rpc(args, "session.list", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            return 1;
        }
        Ok(value) => {
            let sessions = value.as_array().cloned().unwrap_or_default();
            sessions
                .iter()
                .find(|session| text_of(session, "id") == needle)
                .or_else(|| sessions.iter().find(|session| text_of(session, "id").starts_with(needle.as_str())))
                .map(|session| text_of(session, "id"))
        }
    };
    let id = match found {
        Some(value) => value,
        None => {
            eprintln!("error: session not found: {needle}");
            return 1;
        }
    };
    match rpc(args, "session.get", json!({ "id": id })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("id       {}", text_of(&value, "id"));
                println!("role     {}", text_of(&value, "role"));
                println!("model    {}", text_of(&value, "modelId"));
                println!("updated  {}", stamp(value["updatedAt"].as_i64().unwrap_or(0)));
                let calls = value["toolCalls"].as_array().cloned().unwrap_or_default();
                println!("tools    {}", calls.len());
                for call in calls {
                    println!("  - {} {} {}", text_of(&call, "name"), text_of(&call, "status"), text_of(&call, "id"));
                }
            }
            0
        }
    }
}

fn range_of(args: &Invocation) -> String {
    match args.flags.get("range").map(String::as_str) {
        Some(value @ ("today" | "7d" | "30d" | "all")) => value.to_string(),
        Some(other) => {
            eprintln!("error: invalid range: {other} (expected today, 7d, 30d or all)");
            std::process::exit(2);
        }
        None => "7d".to_string(),
    }
}

fn command_usage(args: &Invocation) -> i32 {
    let range = range_of(args);
    let granularity = match args.flags.get("granularity").map(String::as_str) {
        Some(value @ ("hour" | "day" | "week")) => value.to_string(),
        Some(other) => {
            eprintln!("error: invalid granularity: {other} (expected hour, day or week)");
            return 2;
        }
        None => "day".to_string(),
    };
    match rpc(args, "usage.summary", json!({ "range": range, "granularity": granularity })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
                return 0;
            }
            let totals = &value["totals"];
            println!(
                "range {}  granularity {}",
                text_of(&value, "range"),
                text_of(&value, "granularity")
            );
            println!("requests   {}", number_of(totals, "requests"));
            println!("failures   {}", number_of(totals, "failures"));
            println!("tokens     {} ({} in, {} out, {} cached)",
                digits(number_of(totals, "tokens")),
                digits(number_of(totals, "tokensIn")),
                digits(number_of(totals, "tokensOut")),
                digits(number_of(totals, "cacheHits")));
            println!("cost       {} (billed {})",
                money(totals["cost"].as_f64().unwrap_or(0.0)),
                money(totals["actualCost"].as_f64().unwrap_or(0.0)));
            let points = value["byPoint"].as_array().cloned().unwrap_or_default();
            if !points.is_empty() {
                println!();
                let rows: Vec<Vec<String>> = points
                    .iter()
                    .map(|point| {
                        vec![
                            text_of(point, "key"),
                            digits(number_of(point, "tokens")),
                            number_of(point, "requests").to_string(),
                            money(point["actualCost"].as_f64().unwrap_or(0.0)),
                        ]
                    })
                    .collect();
                table(&["point", "tokens", "requests", "cost"], rows);
            }
            let models = value["byModel"].as_array().cloned().unwrap_or_default();
            if !models.is_empty() {
                println!();
                let rows: Vec<Vec<String>> = models
                    .iter()
                    .map(|model| {
                        vec![
                            format!("{}/{}", text_of(model, "provider"), text_of(model, "model")),
                            digits(number_of(model, "tokens")),
                            number_of(model, "requests").to_string(),
                            money(model["actualCost"].as_f64().unwrap_or(0.0)),
                        ]
                    })
                    .collect();
                table(&["model", "tokens", "requests", "cost"], rows);
            }
            0
        }
    }
}

fn command_usage_tools(args: &Invocation) -> i32 {
    let range = range_of(args);
    match rpc(args, "usage.tools", json!({ "range": range })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
                return 0;
            }
            let tools = value.as_array().cloned().unwrap_or_default();
            if tools.is_empty() {
                println!("no tool calls");
                return 0;
            }
            let rows: Vec<Vec<String>> = tools
                .iter()
                .map(|tool| {
                    vec![
                        text_of(tool, "tool"),
                        number_of(tool, "calls").to_string(),
                        number_of(tool, "failures").to_string(),
                        format!("{}ms", number_of(tool, "avgDurationMs")),
                    ]
                })
                .collect();
            table(&["tool", "calls", "failures", "avg"], rows);
            0
        }
    }
}

fn command_usage_errors(args: &Invocation) -> i32 {
    let range = range_of(args);
    match rpc(args, "usage.errors", json!({ "range": range })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
                return 0;
            }
            let errors = value.as_array().cloned().unwrap_or_default();
            if errors.is_empty() {
                println!("no errors");
                return 0;
            }
            let rows: Vec<Vec<String>> = errors
                .iter()
                .map(|entry| vec![text_of(entry, "category"), number_of(entry, "requests").to_string()])
                .collect();
            table(&["category", "requests"], rows);
            0
        }
    }
}

fn command_usage_export(args: &Invocation) -> i32 {
    let range = range_of(args);
    let format = args.flags.get("format").cloned().unwrap_or_else(|| "csv".to_string());
    if format != "csv" && format != "json" {
        return exit_usage("format must be csv or json");
    }
    match rpc(args, "usage.export", json!({ "range": range, "format": format })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            let content = text_of(&value, "content");
            match args.flags.get("out") {
                Some(path) => {
                    let target = PathBuf::from(path);
                    if let Some(parent) = target.parent() {
                        if !parent.as_os_str().is_empty() {
                            if let Err(error) = std::fs::create_dir_all(parent) {
                                eprintln!("error: {error}");
                                return 1;
                            }
                        }
                    }
                    if let Err(error) = std::fs::write(&target, content) {
                        eprintln!("error: {error}");
                        return 1;
                    }
                    if args.json {
                        print_json(&json!({ "out": target.display().to_string(), "rows": number_of(&value, "rows") }));
                    } else {
                        println!("{} rows -> {}", number_of(&value, "rows"), target.display());
                    }
                }
                None => {
                    if args.json {
                        print_json(&value);
                    } else {
                        println!("{content}");
                    }
                }
            }
            0
        }
    }
}

fn command_cleanup(args: &Invocation) -> i32 {
    let raw = args
        .flags
        .get("days")
        .or_else(|| args.flags.get("keep-days"))
        .map(String::as_str)
        .unwrap_or("90");
    let days = match raw.parse::<i64>() {
        Ok(value) if (1..=3650).contains(&value) => value,
        _ => return exit_usage("--days must be a number between 1 and 3650"),
    };
    match rpc(args, "usage.cleanup", json!({ "keepDays": days })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("deleted {} records, cutoff {}", number_of(&value, "deleted"), stamp(value["cutoff"].as_i64().unwrap_or(0)));
            }
            0
        }
    }
}

fn command_prices(args: &Invocation) -> i32 {
    match rpc(args, "usage.prices", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("source   {}", text_of(&value, "source"));
                println!("models   {}", number_of(&value, "models"));
                println!("loaded   {}", stamp(value["loadedAt"].as_i64().unwrap_or(0)));
            }
            0
        }
    }
}

fn command_models(args: &Invocation) -> i32 {
    match rpc(args, "snapshot", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(snapshot) => {
            let providers = snapshot["providers"].as_array().cloned().unwrap_or_default();
            if args.json {
                print_json(&Value::Array(providers));
                return 0;
            }
            if providers.is_empty() {
                println!("no providers");
                return 0;
            }
            for provider in providers {
                let models = provider["models"]
                    .as_array()
                    .map(|list| list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                println!("{} [{}] {}", text_of(&provider, "id"), text_of(&provider, "kind"), text_of(&provider, "baseUrl"));
                println!("  models: {}", if models.is_empty() { "-".to_string() } else { models });
            }
            0
        }
    }
}

fn command_model_add(args: &Invocation) -> i32 {
    let id = match args.positional.first() {
        Some(value) => value.clone(),
        None => return exit_usage("model-add requires a provider id"),
    };
    let base_url = match args.flags.get("base-url") {
        Some(value) => value.clone(),
        None => return exit_usage("model-add requires --base-url"),
    };
    let models: Vec<String> = args
        .flags
        .get("models")
        .map(|value| value.split(',').map(str::trim).filter(|item| !item.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    if models.is_empty() {
        return exit_usage("model-add requires --models");
    }
    let kind = args.flags.get("kind").cloned().unwrap_or_else(|| "openai".to_string());
    if !matches!(kind.as_str(), "openai" | "anthropic" | "gemini" | "ollama" | "llama_cpp" | "mnn" | "custom") {
        return exit_usage(&format!("unknown provider kind: {kind}"));
    }
    let mut config = json!({
        "id": id,
        "kind": kind,
        "baseUrl": base_url,
        "models": models,
    });
    if let Some(key) = args.flags.get("api-key") {
        config["apiKey"] = json!(key);
    }
    if let Some(headers) = args.flags.get("headers") {
        match serde_json::from_str::<Value>(headers) {
            Ok(value) if value.is_object() => config["headers"] = value,
            _ => return exit_usage("--headers must be a JSON object"),
        }
    }
    if let Some(body) = args.flags.get("body") {
        match serde_json::from_str::<Value>(body) {
            Ok(value) if value.is_object() => config["body"] = value,
            _ => return exit_usage("--body must be a JSON object"),
        }
    }
    match rpc(args, "model.register", json!({ "config": config })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("registered {} with {} models", id, value["models"].as_array().map(|list| list.len()).unwrap_or(0));
            }
            0
        }
    }
}

fn command_model_probe(args: &Invocation) -> i32 {
    match rpc(args, "model.probe", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!(
                    "healthy={} configured={}",
                    value["healthy"].as_bool().unwrap_or(false),
                    value["configured"].as_bool().unwrap_or(false)
                );
            }
            if value["healthy"].as_bool().unwrap_or(false) { 0 } else { 1 }
        }
    }
}

fn command_catalog(args: &Invocation) -> i32 {
    let query = args.positional.join(" ");
    let limit = match flag_number(args, "limit", 50) {
        Ok(value) => value,
        Err(message) => return exit_usage(&message),
    };
    let mut params = json!({ "query": query, "limit": limit });
    if args.flags.get("reasoning").map(String::as_str) == Some("true") {
        params["reasoning"] = json!(true);
    }
    match rpc(args, "model.catalog", params) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
                return 0;
            }
            let hits = value.as_array().cloned().unwrap_or_default();
            if hits.is_empty() {
                println!("no matches");
                return 0;
            }
            let rows: Vec<Vec<String>> = hits
                .iter()
                .take(limit)
                .map(|hit| {
                    let model = &hit["model"];
                    vec![
                        text_of(hit, "provider"),
                        text_of(model, "id"),
                        model["context"].as_u64().unwrap_or(0).to_string(),
                        if model["reasoning"].as_bool().unwrap_or(false) { "yes".to_string() } else { "no".to_string() },
                    ]
                })
                .collect();
            table(&["provider", "model", "context", "reasoning"], rows);
            0
        }
    }
}

fn command_capabilities(args: &Invocation) -> i32 {
    if args.positional.len() < 2 {
        return exit_usage("capabilities requires a provider and a model");
    }
    match rpc(
        args,
        "model.capabilities",
        json!({ "provider": args.positional[0], "model": args.positional[1] }),
    ) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else if value["known"].as_bool().unwrap_or(false) {
                let caps = &value["capabilities"];
                println!("model      {}", text_of(caps, "id"));
                println!("type       {}", text_of(caps, "type"));
                println!(
                    "context    {}",
                    caps["context"]
                        .as_u64()
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "unknown".to_string())
                );
                println!("reasoning  {}", caps["reasoning"].as_bool().unwrap_or(false));
                println!("tools      {}", caps["tools"].as_bool().unwrap_or(false));
            } else {
                println!("unknown model");
            }
            0
        }
    }
}

fn command_watchdog(args: &Invocation) -> i32 {
    match rpc(args, "watchdog.state", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("healthy    {}", value["healthy"].as_bool().unwrap_or(false));
                println!("heartbeat  {}", stamp(value["lastHeartbeat"].as_i64().unwrap_or(0)));
                let alerts = value["alerts"].as_array().cloned().unwrap_or_default();
                if alerts.is_empty() {
                    println!("alerts     none");
                } else {
                    for alert in alerts {
                        println!("alert      {}", alert.as_str().unwrap_or(""));
                    }
                }
            }
            0
        }
    }
}

fn command_ask(args: &Invocation) -> i32 {
    let question = args.positional.join(" ");
    if question.trim().is_empty() {
        return exit_usage("ask requires a question");
    }
    match rpc(args, "watchdog.query", json!({ "question": question })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("{}", text_of(&value, "answer"));
            }
            0
        }
    }
}

fn command_memory(args: &Invocation) -> i32 {
    let path = match args.positional.first() {
        Some(value) => value.clone(),
        None => return exit_usage("memory requires a path"),
    };
    match rpc(args, "memory.read", json!({ "path": path })) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                let content = text_of(&value, "content");
                print!("{content}");
                if !content.is_empty() && !content.ends_with('\n') {
                    println!();
                }
            }
            0
        }
    }
}

fn command_stop(args: &Invocation) -> i32 {
    match rpc(args, "engine.stop", json!({})) {
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
        Ok(value) => {
            if args.json {
                print_json(&value);
            } else {
                println!("engine stopping");
            }
            0
        }
    }
}

async fn serve(args: Invocation) -> i32 {
    if let Ok(wire) = read_wire(&args.data_dir) {
        if TcpStream::connect((wire.host.as_str(), wire.port)).is_ok() {
            eprintln!("error: an engine is already running on 127.0.0.1:{} (pid {})", wire.port, wire.pid);
            return 1;
        }
    }
    let store = match Store::open(&args.data_dir) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("error: cannot open data directory: {error}");
            return 1;
        }
    };
    let engine = Engine::new(store, args.data_dir.clone());
    let (address, shutdown) = match ipc::serve(engine.clone(), &args.data_dir, args.port).await {
        Ok(value) => value,
        Err(error) => {
            eprintln!("error: cannot start ipc listener: {error}");
            return 1;
        }
    };
    if args.json {
        println!("{}", json!({ "status": "ready", "port": address.port(), "pid": std::process::id() }));
    } else {
        println!("PotatoKing local engine listening on 127.0.0.1:{}", address.port());
    }

    let watchdog = engine.clone();
    let heartbeat = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            watchdog.heartbeat();
        }
    });

    tokio::select! {
        _ = shutdown_signal() => {}
        _ = wait_for_stop(engine.clone()) => {}
    }

    heartbeat.abort();
    let _ = shutdown.send(());
    tokio::time::sleep(Duration::from_millis(120)).await;
    let _ = std::fs::remove_file(args.data_dir.join("connection.json"));
    0
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn wait_for_stop(engine: std::sync::Arc<Engine>) {
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if engine.stopping() {
            return;
        }
    }
}
