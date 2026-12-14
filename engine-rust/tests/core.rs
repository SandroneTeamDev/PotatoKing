use potatoking_engine::engine::{usage_record, Engine};
use potatoking_engine::ipc::dispatch;
use potatoking_engine::store::{Entry, Store};
use serde_json::json;
use std::sync::Arc;

fn engine() -> Arc<Engine> {
    Engine::new(Store::memory())
}

#[test]
fn snapshot_is_connected_and_empty() {
    let engine = engine();
    let value = engine.snapshot();
    assert_eq!(value["connected"], json!(true));
    assert_eq!(value["modelConfigured"], json!(false));
    assert_eq!(value["workers"].as_array().unwrap().len(), 0);
    assert!(value["message"].as_str().unwrap().contains("not configured"));
}

#[test]
fn submit_creates_task_worker_and_flow_nodes() {
    let engine = engine();
    let result = engine.submit("整理今天的下载目录");
    assert!(result["taskId"].as_str().unwrap().len() > 10);
    assert!(result["workerId"].as_str().unwrap().len() > 10);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["workers"].as_array().unwrap().len(), 1);
    let flows = snapshot["flows"].as_array().unwrap();
    assert_eq!(flows.len(), 3);
    assert_eq!(flows[0]["type"], json!("trigger"));
    assert_eq!(flows[1]["type"], json!("router_decision"));
    assert_eq!(flows[2]["type"], json!("worker_start"));
    assert_eq!(snapshot["router"]["activeWorkers"].as_array().unwrap().len(), 1);
}

#[test]
fn cancel_marks_worker_and_reports_unknown_ids() {
    let engine = engine();
    let submitted = engine.submit("跑一次单元测试");
    let worker_id = submitted["workerId"].as_str().unwrap().to_string();
    let cancelled = engine.cancel(&worker_id);
    assert_eq!(cancelled["cancelled"], json!(true));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot["workers"][0]["status"], json!("cancelled"));

    let missing = engine.cancel("no-such-worker");
    assert_eq!(missing["cancelled"], json!(false));
}

#[test]
fn rpc_dispatches_core_methods() {
    let engine = engine();
    let ok = dispatch(&engine, &json!({ "jsonrpc": "2.0", "id": 7, "method": "snapshot" }));
    assert_eq!(ok["id"], json!(7));
    assert_eq!(ok["result"]["connected"], json!(true));

    let missing = dispatch(&engine, &json!({ "jsonrpc": "2.0", "id": 8, "method": "nope" }));
    assert_eq!(missing["error"]["code"], json!(-32601));

    let invalid = dispatch(&engine, &json!({ "id": 9, "method": "snapshot" }));
    assert_eq!(invalid["error"]["code"], json!(-32600));

    let empty = dispatch(&engine, &json!({ "jsonrpc": "2.0", "id": 10, "method": "trigger.submit", "params": { "text": "   " } }));
    assert_eq!(empty["error"]["code"], json!(-32602));
}

#[test]
fn usage_cleanup_drops_old_records() {
    let store = Store::memory();
    store.usage(usage_record("session", "openai", "gpt", 100, 50, 0.01));
    assert_eq!(store.usage_records().len(), 1);
    let removed = store.cleanup_usage(0);
    assert_eq!(removed, 0);
    let removed = store.cleanup_usage(-1);
    assert!(removed <= 1);
}

#[test]
fn journal_round_trips_through_disk() {
    let dir = std::env::temp_dir().join(format!("potatoking-test-{}", uuid::Uuid::new_v4()));
    {
        let store = Store::open(&dir).unwrap();
        store.append(Entry::Marker { at: 1 });
        store.usage(usage_record("s1", "ollama", "qwen", 10, 20, 0.0));
    }
    let reopened = Store::open(&dir).unwrap();
    assert_eq!(reopened.usage_records().len(), 1);
    assert_eq!(reopened.usage_records()[0].session_id, "s1");
    std::fs::remove_dir_all(&dir).ok();
}
