use crate::engine::Engine;
use crate::types::{ProviderConfig, RpcError};
use hyper::header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE, ORIGIN};
use hyper::service::{make_service_fn, service_fn};
use hyper::{Body, Method, Request, Response, Server, StatusCode};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::oneshot;

pub struct Connection {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn escape_json(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn write_descriptor(dir: &Path, connection: &Connection) -> std::io::Result<()> {
    let body = format!(
        "{{\"host\":{},\"port\":{},\"token\":{},\"pid\":{}}}",
        escape_json(&connection.host),
        connection.port,
        escape_json(&connection.token),
        connection.pid
    );
    let temp = dir.join(format!("connection.{}.tmp", uuid::Uuid::new_v4()));
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(body.as_bytes())?;
        file.flush()?;
    }
    std::fs::rename(&temp, dir.join("connection.json"))
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": RpcError { code, message: message.to_string() },
    })
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn text_param(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(|value| value.to_string())
}

fn range_param(params: &Value) -> String {
    match params.get("range").and_then(Value::as_str) {
        Some("today") => "today".to_string(),
        Some("30d") => "30d".to_string(),
        Some("all") => "all".to_string(),
        _ => "7d".to_string(),
    }
}

pub async fn dispatch(engine: &Arc<Engine>, body: &Value) -> Value {
    let id = body.get("id").cloned().unwrap_or(Value::Null);
    if body.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return rpc_error(id, -32600, "Invalid Request");
    }
    let method = match body.get("method").and_then(Value::as_str) {
        Some(value) => value,
        None => return rpc_error(id, -32600, "Invalid Request"),
    };
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "snapshot" => rpc_ok(id, engine.snapshot()),
        "trigger.submit" => match text_param(&params, "text") {
            Some(text) if !text.trim().is_empty() && text.len() <= 64_000 => {
                rpc_ok(id, engine.submit(&text).await)
            }
            _ => rpc_error(id, -32602, "A non-empty task of at most 64000 characters is required"),
        },
        "task.cancel" => match text_param(&params, "workerId") {
            Some(worker) if !worker.is_empty() => rpc_ok(id, engine.cancel(&worker)),
            _ => rpc_error(id, -32602, "workerId is required"),
        },
        "watchdog.query" => match text_param(&params, "question") {
            Some(question) if !question.trim().is_empty() => {
                rpc_ok(id, engine.ask_watchdog(question.trim()).await)
            }
            _ => rpc_error(id, -32602, "question is required"),
        },
        "watchdog.state" => {
            rpc_ok(id, serde_json::to_value(engine.watchdog_state()).unwrap_or(Value::Null))
        }
        "usage.list" => rpc_ok(id, Value::Array(engine.usage_view())),
        "usage.summary" => {
            let granularity = match params.get("granularity").and_then(Value::as_str) {
                Some("hour") => "hour",
                Some("week") => "week",
                _ => "day",
            };
            rpc_ok(id, engine.usage_summary(&range_param(&params), granularity))
        }
        "usage.tools" => rpc_ok(id, engine.usage_tools(&range_param(&params))),
        "usage.errors" => rpc_ok(id, engine.usage_errors(&range_param(&params))),
        "usage.export" => {
            let format = if params.get("format").and_then(Value::as_str) == Some("json") {
                "json"
            } else {
                "csv"
            };
            rpc_ok(id, engine.usage_export(&range_param(&params), format))
        }
        "usage.cleanup" => {
            let keep = params.get("keepDays").and_then(Value::as_i64).unwrap_or(90);
            rpc_ok(id, engine.cleanup_usage(keep))
        }
        "usage.prices" => rpc_ok(id, engine.price_status()),
        "model.catalog" => {
            let limit = params.get("limit").and_then(Value::as_u64).map(|v| v as usize);
            let min_context = params.get("minContext").and_then(Value::as_u64);
            rpc_ok(
                id,
                engine.catalog_search(
                    params.get("type").and_then(Value::as_str),
                    params.get("provider").and_then(Value::as_str),
                    params.get("query").and_then(Value::as_str),
                    params.get("reasoning").and_then(Value::as_bool).unwrap_or(false),
                    min_context,
                    limit,
                ),
            )
        }
        "model.capabilities" => match (
            params.get("provider").and_then(Value::as_str),
            params.get("model").and_then(Value::as_str),
        ) {
            (Some(provider), Some(model)) => rpc_ok(id, engine.model_capabilities(provider, model)),
            _ => rpc_error(id, -32602, "provider and model are required"),
        },
        "model.catalogStatus" => rpc_ok(id, engine.catalog_status()),
        "session.list" => {
            rpc_ok(id, serde_json::to_value(engine.store.sessions()).unwrap_or(Value::Null))
        }
        "session.get" => match text_param(&params, "id") {
            Some(session) => match engine.store.session_by_id(&session) {
                Some(found) => rpc_ok(id, serde_json::to_value(found).unwrap_or(Value::Null)),
                None => rpc_error(id, -32604, "session not found"),
            },
            None => rpc_error(id, -32602, "id is required"),
        },
        "memory.read" => {
            let path = params.get("path").and_then(Value::as_str).unwrap_or("");
            if path.is_empty() || path.contains('\0') {
                return rpc_error(id, -32602, "path is required");
            }
            let content = std::fs::read_to_string(path).unwrap_or_default();
            rpc_ok(id, json!({ "path": path, "content": content }))
        }
        "model.register" => {
            match params
                .get("config")
                .cloned()
                .and_then(|c| serde_json::from_value::<ProviderConfig>(c).ok())
            {
                Some(config) if !config.base_url.is_empty() && !config.models.is_empty() => {
                    match engine.register_provider(config) {
                        Ok(value) => rpc_ok(id, value),
                        Err(message) => rpc_error(id, -32602, &message),
                    }
                }
                _ => rpc_error(id, -32602, "config.baseUrl and config.models are required"),
            }
        }
        "model.probe" => {
            let healthy = engine.probe_models().await;
            rpc_ok(id, json!({ "healthy": healthy, "configured": engine.model_configured() }))
        }
        "engine.stop" => {
            engine.request_stop();
            rpc_ok(id, json!({ "stopping": true }))
        }
        _ => rpc_error(id, -32601, "Method not found"),
    }
}

pub async fn serve(
    engine: Arc<Engine>,
    data_dir: &Path,
    port: u16,
) -> std::io::Result<(std::net::SocketAddr, oneshot::Sender<()>)> {
    std::fs::create_dir_all(data_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700));
    }

    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let address = listener.local_addr()?;
    let descriptor = Connection {
        host: "127.0.0.1".to_string(),
        port: address.port(),
        token: token.clone(),
        pid: std::process::id(),
    };
    write_descriptor(data_dir, &descriptor)?;

    let shared_token = Arc::new(token);
    let engine_for_service = engine.clone();
    let make = make_service_fn(move |_| {
        let engine = engine_for_service.clone();
        let token = shared_token.clone();
        async move {
            Ok::<_, Infallible>(service_fn(move |request| {
                handle(request, engine.clone(), token.clone())
            }))
        }
    });
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server = Server::from_tcp(listener.into_std().map_err(std::io::Error::other)?)
        .map_err(std::io::Error::other)?
        .serve(make);
    let graceful = server.with_graceful_shutdown(async move {
        let _ = shutdown_rx.await;
    });
    tokio::spawn(async move {
        let _ = graceful.await;
    });
    Ok((address, shutdown_tx))
}

async fn handle(
    request: Request<Body>,
    engine: Arc<Engine>,
    token: Arc<String>,
) -> Result<Response<Body>, Infallible> {
    let unauthorized = || {
        let body = json!({ "error": "Local IPC authentication required" }).to_string();
        Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap()
    };

    if request.headers().contains_key(ORIGIN) {
        return Ok(unauthorized());
    }
    let expected = format!("Bearer {}", token);
    let provided = match request.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        Some(value) => value.to_string(),
        None => return Ok(unauthorized()),
    };
    if !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        return Ok(unauthorized());
    }

    match (request.method(), request.uri().path()) {
        (&Method::GET, "/health") => {
            let body = json!({ "status": "ready", "application": "PotatoKing" }).to_string();
            Ok(Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap())
        }
        (&Method::POST, "/rpc") => {
            let bytes = match hyper::body::to_bytes(request.into_body()).await {
                Ok(bytes) => bytes,
                Err(_) => return Ok(unauthorized()),
            };
            if bytes.len() > 256 * 1024 {
                return Ok(Response::builder()
                    .status(StatusCode::PAYLOAD_TOO_LARGE)
                    .body(Body::from("{\"error\":\"payload too large\"}"))
                    .unwrap());
            }
            let parsed: Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(_) => json!({ "id": Value::Null }),
            };
            let response = dispatch(&engine, &parsed).await;
            let body = serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_string());
            Ok(Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, "application/json")
                .header("connection", HeaderValue::from_static("close"))
                .body(Body::from(body))
                .unwrap())
        }
        _ => Ok(Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("{}"))
            .unwrap()),
    }
}
