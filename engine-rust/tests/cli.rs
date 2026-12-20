use potatoking_engine::engine::usage_record;
use potatoking_engine::store::{Entry, Store};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_potatoking")
}

fn cli(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(binary())
        .arg("--data-dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("cli should launch")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn wait_for<F: FnMut() -> bool>(mut condition: F, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    false
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("potatoking-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Server {
    child: Child,
}

impl Server {
    fn start(dir: PathBuf) -> Self {
        let child = Command::new(binary())
            .arg("--data-dir")
            .arg(&dir)
            .arg("serve")
            .spawn()
            .expect("serve should start");
        let ready = wait_for(
            || {
                Command::new(binary())
                    .arg("--data-dir")
                    .arg(&dir)
                    .arg("status")
                    .output()
                    .map(|output| output.status.success())
                    .unwrap_or(false)
            },
            Duration::from_secs(10),
        );
        assert!(ready, "engine did not become ready");
        Self { child }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn cli_end_to_end_flow() {
    let dir = temp_dir("e2e");
    let server = Server::start(dir.clone());
    let dir = &dir;

    let status = cli(dir, &["status"]);
    assert!(status.status.success(), "{}", stderr(&status));
    let text = stdout(&status);
    assert!(text.contains("engine"));
    assert!(text.contains("not configured"));

    let status_json = cli(dir, &["--json", "status"]);
    let parsed: Value = serde_json::from_str(&stdout(&status_json)).unwrap();
    assert_eq!(parsed["connected"], Value::Bool(true));

    let bad = cli(dir, &["send"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(stderr(&bad).contains("send requires text"));

    let unknown = cli(dir, &["nonsense"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("unknown command"));

    let bad_option = cli(dir, &["status", "--wat"]);
    assert_eq!(bad_option.status.code(), Some(2));
    assert!(stderr(&bad_option).contains("unknown option"));

    let bad_range = cli(dir, &["usage", "--range", "1y"]);
    assert_eq!(bad_range.status.code(), Some(2));

    let bad_limit = cli(dir, &["flows", "--limit", "many"]);
    assert_eq!(bad_limit.status.code(), Some(2));

    let bad_days = cli(dir, &["usage-cleanup", "--days", "0"]);
    assert_eq!(bad_days.status.code(), Some(2));

    let sent = cli(dir, &["send", "hello", "cli"]);
    assert!(sent.status.success(), "{}", stderr(&sent));
    assert!(stdout(&sent).contains("pending_configuration"));

    let sent_json = cli(dir, &["--json", "send", "json path"]);
    let submitted: Value = serde_json::from_str(&stdout(&sent_json)).unwrap();
    assert_eq!(submitted["state"], "pending_configuration");

    let flows = cli(dir, &["flows"]);
    assert!(flows.status.success());
    assert!(stdout(&flows).contains("User task received"));

    let flows_json = cli(dir, &["--json", "flows", "--kind", "trigger"]);
    let list: Value = serde_json::from_str(&stdout(&flows_json)).unwrap();
    assert!(list.as_array().unwrap().len() >= 2);

    let tasks = cli(dir, &["tasks"]);
    assert!(tasks.status.success());
    assert!(stdout(&tasks).contains("no tasks"));

    let bad_kind = cli(dir, &["model-add", "bad", "--kind", "nope", "--base-url", "http://127.0.0.1:9/v1", "--models", "m"]);
    assert_eq!(bad_kind.status.code(), Some(2));
    assert!(stderr(&bad_kind).contains("unknown provider kind"));

    let added = cli(
        dir,
        &[
            "model-add",
            "mock",
            "--kind",
            "openai",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--models",
            "m1,m2",
        ],
    );
    assert!(added.status.success(), "{}", stderr(&added));
    assert!(stdout(&added).contains("registered mock"));

    let models = cli(dir, &["models"]);
    assert!(stdout(&models).contains("mock"));
    assert!(stdout(&models).contains("m1, m2"));

    let models_json = cli(dir, &["--json", "models"]);
    let providers: Value = serde_json::from_str(&stdout(&models_json)).unwrap();
    assert!(providers.as_array().unwrap().iter().any(|entry| entry["id"] == "mock"));

    let probe = cli(dir, &["model-probe"]);
    assert_eq!(probe.status.code(), Some(1));
    assert!(stdout(&probe).contains("configured=true"));

    let queue = cli(dir, &["send", "with a provider"]);
    assert!(queue.status.success());
    assert!(stdout(&queue).contains("queued"));

    let found = wait_for(
        || {
            let output = cli(dir, &["--json", "tasks"]);
            let value: Value = serde_json::from_str(&stdout(&output)).unwrap_or(Value::Null);
            value.as_array().map(|list| !list.is_empty()).unwrap_or(false)
        },
        Duration::from_secs(10),
    );
    assert!(found, "worker task should appear");

    let tasks_json = cli(dir, &["--json", "tasks"]);
    let tasks: Value = serde_json::from_str(&stdout(&tasks_json)).unwrap();
    let task_id = tasks[0]["id"].as_str().unwrap().to_string();
    let task = cli(dir, &["task", &task_id[..8]]);
    assert!(task.status.success(), "{}", stderr(&task));
    assert!(stdout(&task).contains(&task_id[..8]));

    let missing_task = cli(dir, &["task", "missing-id"]);
    assert_eq!(missing_task.status.code(), Some(1));

    let cancel = cli(dir, &["--json", "cancel", &task_id[..8]]);
    assert!(cancel.status.success(), "{}", stderr(&cancel));
    let cancelled: Value = serde_json::from_str(&stdout(&cancel)).unwrap();
    assert_eq!(cancelled["cancelled"], Value::Bool(true));
    let cancel_missing = cli(dir, &["cancel", "missing-worker"]);
    assert_eq!(cancel_missing.status.code(), Some(1));

    let usage = cli(dir, &["usage", "--range", "7d"]);
    assert!(usage.status.success(), "{}", stderr(&usage));
    assert!(stdout(&usage).contains("requests"));

    let usage_json = cli(dir, &["--json", "usage", "--range", "all", "--granularity", "day"]);
    let summary: Value = serde_json::from_str(&stdout(&usage_json)).unwrap();
    assert_eq!(summary["heatmap"].as_array().unwrap().len(), 84);

    let tools = cli(dir, &["usage-tools"]);
    assert!(tools.status.success());
    let errors = cli(dir, &["usage-errors"]);
    assert!(errors.status.success());

    let export_path = dir.join("out.csv");
    let exported = cli(
        dir,
        &["usage-export", "--format", "csv", "--out", export_path.to_str().unwrap()],
    );
    assert!(exported.status.success(), "{}", stderr(&exported));
    assert!(export_path.is_file());

    let exported_json = cli(dir, &["usage-export", "--format", "json"]);
    assert!(exported_json.status.success());
    assert!(stdout(&exported_json).starts_with("["));

    let exported_out_json = cli(
        dir,
        &["--json", "usage-export", "--format", "json", "--out", export_path.to_str().unwrap()],
    );
    assert!(exported_out_json.status.success());
    let export_meta: Value = serde_json::from_str(&stdout(&exported_out_json)).unwrap();
    assert!(export_meta["out"].as_str().unwrap().ends_with("out.csv"));

    let prices = cli(dir, &["prices"]);
    assert!(prices.status.success());
    assert!(stdout(&prices).contains("models"));

    let catalog = cli(dir, &["catalog", "deepseek", "--limit", "3"]);
    assert!(catalog.status.success());
    assert!(!stdout(&catalog).trim().is_empty());

    let caps = cli(dir, &["capabilities", "missing-provider", "missing-model"]);
    assert!(caps.status.success());
    assert!(stdout(&caps).contains("unknown model"));

    let watchdog = cli(dir, &["watchdog"]);
    assert!(watchdog.status.success());
    assert!(stdout(&watchdog).contains("healthy"));

    let ask = cli(dir, &["ask", "is", "everything", "fine"]);
    assert!(ask.status.success());
    assert!(!stdout(&ask).trim().is_empty());

    let sessions = cli(dir, &["sessions"]);
    assert!(sessions.status.success());
    let sessions_json = cli(dir, &["--json", "sessions"]);
    let session_list: Value = serde_json::from_str(&stdout(&sessions_json)).unwrap();
    let session_id = session_list[0]["id"].as_str().unwrap().to_string();
    let session = cli(dir, &["session", &session_id[..8]]);
    assert!(session.status.success(), "{}", stderr(&session));
    assert!(stdout(&session).contains(&session_id[..8]));
    let missing_session = cli(dir, &["session", "missing-session"]);
    assert_eq!(missing_session.status.code(), Some(1));

    let memory = cli(dir, &["memory", "/nonexistent/memory.md"]);
    assert!(memory.status.success());
    assert_eq!(stdout(&memory), "");
    let memory_file = dir.join("note.md");
    std::fs::write(&memory_file, "remember the milk").unwrap();
    let memory = cli(dir, &["memory", memory_file.to_str().unwrap()]);
    assert!(memory.status.success());
    assert_eq!(stdout(&memory), "remember the milk\n");

    let cleanup = cli(dir, &["usage-cleanup", "--days", "30"]);
    assert!(cleanup.status.success());
    assert!(stdout(&cleanup).contains("deleted"));

    let help = cli(dir, &["help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("Commands:"));

    let version = cli(dir, &["version"]);
    assert!(version.status.success());

    let stop = cli(dir, &["stop"]);
    assert!(stop.status.success(), "{}", stderr(&stop));
    assert!(wait_for(
        || !dir.join("connection.json").exists(),
        Duration::from_secs(5)
    ));
    let gone = cli(dir, &["status"]);
    assert_eq!(gone.status.code(), Some(1));
    let stop_again = cli(dir, &["stop"]);
    assert_eq!(stop_again.status.code(), Some(1));

    let restarted = Server::start(dir.clone());
    let restarted_status = cli(dir, &["--json", "status"]);
    let parsed: Value = serde_json::from_str(&stdout(&restarted_status)).unwrap();
    assert_eq!(parsed["modelConfigured"], Value::Bool(true));
    let restarted_models = cli(dir, &["models"]);
    assert!(restarted_models.status.success());
    assert!(stdout(&restarted_models).contains("mock"));
    let stop = cli(dir, &["stop"]);
    assert!(stop.status.success());
    let _ = restarted;
    let _ = server;
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn serve_rejects_second_instance() {
    let dir = temp_dir("second");
    let _server = Server::start(dir.clone());
    let second = Command::new(binary())
        .arg("--data-dir")
        .arg(&dir)
        .arg("serve")
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_renders_seeded_journal() {
    let dir = temp_dir("seeded");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    {
        let store = Store::open(&dir).unwrap();
        store.append(Entry::Flow(
            serde_json::from_value(json!({
                "id": "flow-1",
                "type": "trigger",
                "label": "Seeded trigger",
                "data": {},
                "timestamp": now
            }))
            .unwrap(),
        ));
        store.append(Entry::Task(
            serde_json::from_value(json!({
                "id": "task-abcdef12",
                "title": "Seeded task",
                "status": "running",
                "assignedWorker": "worker-1",
                "createdAt": now,
                "updatedAt": now
            }))
            .unwrap(),
        ));
        store.session(
            serde_json::from_value(json!({
                "id": "session-abcdef12",
                "role": "worker",
                "modelId": "mock-model",
                "context": [],
                "toolCalls": [
                    {
                        "id": "tc-1",
                        "name": "read_file",
                        "args": {},
                        "status": "done",
                        "startedAt": now
                    }
                ],
                "subscriptions": ["thread-1"],
                "createdAt": now,
                "updatedAt": now
            }))
            .unwrap(),
        );
        store.usage(usage_record("session-abcdef12", "mock", "mock-model", 120, 30, 0.002));
        store.tool_usage("session-abcdef12", "read_file", true, 42);
        store.tool_usage("session-abcdef12", "read_file", false, 8);
        let mut old = usage_record("session-abcdef12", "mock", "mock-model", 200, 50, 0.01);
        old.timestamp = now - 10 * 86_400_000;
        store.usage(old);
        store.append(Entry::Tool {
            session_id: "session-abcdef12".to_string(),
            tool: "shell".to_string(),
            ok: true,
            duration_ms: 100,
            at: now - 10 * 86_400_000,
        });
    }

    let server = Server::start(dir.clone());
    let dir = &dir;

    let flows = cli(dir, &["flows"]);
    assert!(flows.status.success());
    assert!(stdout(&flows).contains("Seeded trigger"));

    let tasks = cli(dir, &["tasks"]);
    assert!(tasks.status.success());
    assert!(stdout(&tasks).contains("Seeded task"));
    assert!(stdout(&tasks).contains("running"));

    let task = cli(dir, &["task", "task-abc"]);
    assert!(task.status.success(), "{}", stderr(&task));
    assert!(stdout(&task).contains("Seeded task"));
    assert!(stdout(&task).contains("worker-1"));

    let usage = cli(dir, &["usage", "--range", "today"]);
    assert!(usage.status.success(), "{}", stderr(&usage));
    let text = stdout(&usage);
    assert!(text.contains("requests   1"));
    assert!(text.contains("150"));
    assert!(text.contains("$0.0020"));
    assert!(text.contains("mock/mock-model"));

    let usage_json = cli(dir, &["--json", "usage", "--range", "today", "--granularity", "hour"]);
    let summary: Value = serde_json::from_str(&stdout(&usage_json)).unwrap();
    assert_eq!(summary["totals"]["requests"], 1);
    assert_eq!(summary["totals"]["tokens"], 150);
    assert_eq!(summary["byModel"][0]["model"], "mock-model");

    let tools = cli(dir, &["usage-tools"]);
    assert!(tools.status.success());
    let text = stdout(&tools);
    assert!(text.contains("read_file"));
    assert!(text.contains("25ms"));

    let errors = cli(dir, &["usage-errors"]);
    assert!(errors.status.success());
    assert!(stdout(&errors).contains("none"));

    let all_usage = cli(dir, &["--json", "usage", "--range", "all"]);
    let all_summary: Value = serde_json::from_str(&stdout(&all_usage)).unwrap();
    assert_eq!(all_summary["totals"]["requests"], 2);
    let all_tools = cli(dir, &["usage-tools", "--range", "all"]);
    assert!(all_tools.status.success());
    assert!(stdout(&all_tools).contains("shell"));

    let sessions = cli(dir, &["sessions"]);
    assert!(sessions.status.success());
    let text = stdout(&sessions);
    assert!(text.contains("worker"));
    assert!(text.contains("mock-model"));

    let session = cli(dir, &["session", "session-abc"]);
    assert!(session.status.success(), "{}", stderr(&session));
    let text = stdout(&session);
    assert!(text.contains("session-abcdef12"));
    assert!(text.contains("read_file"));
    assert!(text.contains("tc-1"));

    let export = cli(dir, &["usage-export", "--format", "csv"]);
    assert!(export.status.success());
    assert!(stdout(&export).contains("mock-model"));

    let cleanup = cli(dir, &["usage-cleanup", "--days", "1"]);
    assert!(cleanup.status.success());
    assert!(stdout(&cleanup).contains("deleted 1"));

    let stop = cli(dir, &["stop"]);
    assert!(stop.status.success(), "{}", stderr(&stop));
    assert!(wait_for(
        || !dir.join("connection.json").exists(),
        Duration::from_secs(5)
    ));
    drop(server);

    let _server = Server::start(dir.clone());
    let after_usage = cli(dir, &["--json", "usage", "--range", "all"]);
    let after_summary: Value = serde_json::from_str(&stdout(&after_usage)).unwrap();
    assert_eq!(after_summary["totals"]["requests"], 1);
    let after_tools = cli(dir, &["usage-tools", "--range", "all"]);
    assert!(after_tools.status.success());
    assert!(!stdout(&after_tools).contains("shell"));

    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn serve_cleans_descriptor_on_terminate() {
    let dir = temp_dir("term");
    let mut server = Server::start(dir.clone());
    let pid = server.child.id().to_string();
    let sent = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
    assert!(sent.success());
    let exited = wait_for(
        || matches!(server.child.try_wait(), Ok(Some(_))),
        Duration::from_secs(5),
    );
    assert!(exited, "engine should exit on SIGTERM");
    assert!(!dir.join("connection.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
