use potatoking_engine::engine::Engine;
use potatoking_engine::ipc::dispatch;
use potatoking_engine::store::Store;
use serde_json::json;
use std::sync::Arc;

fn engine() -> Arc<Engine> {
    let dir = std::env::temp_dir().join(format!("potatoking-core-{}", uuid::Uuid::new_v4()));
    Engine::new(Store::memory(), dir)
}

#[tokio::test]
async fn snapshot_is_connected_and_empty() {
    let engine = engine();
    let value = engine.snapshot();
    assert_eq!(value["connected"], json!(true));
    assert_eq!(value["modelConfigured"], json!(false));
    assert_eq!(value["workers"].as_array().unwrap().len(), 0);
    assert!(value["message"].as_str().unwrap().contains("not configured"));
}

#[tokio::test]
async fn submit_without_model_is_pending_configuration() {
    let engine = engine();
    let result = engine.submit("整理今天的下载目录").await;
    assert_eq!(result["state"], json!("pending_configuration"));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot["flows"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["flows"][0]["type"], json!("trigger"));
}

#[tokio::test]
async fn submit_with_model_queues_and_spawns_worker() {
    let engine = engine();
    engine
        .register_provider(potatoking_engine::types::ProviderConfig {
            id: "mock".to_string(),
            kind: potatoking_engine::types::ProviderKind::Custom,
            base_url: "http://127.0.0.1:9/v1".to_string(),
            api_key: None,
            models: vec!["mock-model".to_string()],
            headers: Default::default(),
            body: None,
        })
        .unwrap();
    assert!(engine.model_configured());
    let result = engine.submit("跑一次单元测试").await;
    assert_eq!(result["state"], json!("queued"));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot["router"]["pendingTriggers"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn rpc_dispatches_core_methods() {
    let engine = engine();
    let ok = dispatch(&engine, &json!({ "jsonrpc": "2.0", "id": 7, "method": "snapshot" })).await;
    assert_eq!(ok["id"], json!(7));
    assert_eq!(ok["result"]["connected"], json!(true));

    let missing = dispatch(&engine, &json!({ "jsonrpc": "2.0", "id": 8, "method": "nope" })).await;
    assert_eq!(missing["error"]["code"], json!(-32601));

    let invalid = dispatch(&engine, &json!({ "id": 9, "method": "snapshot" })).await;
    assert_eq!(invalid["error"]["code"], json!(-32600));

    let empty = dispatch(
        &engine,
        &json!({ "jsonrpc": "2.0", "id": 10, "method": "trigger.submit", "params": { "text": "   " } }),
    )
    .await;
    assert_eq!(empty["error"]["code"], json!(-32602));

    let summary = dispatch(
        &engine,
        &json!({ "jsonrpc": "2.0", "id": 11, "method": "usage.summary", "params": { "range": "7d" } }),
    )
    .await;
    assert_eq!(summary["result"]["range"], json!("7d"));
    assert_eq!(summary["result"]["heatmap"].as_array().unwrap().len(), 84);
}

#[test]
fn journal_round_trips_through_disk() {
    let dir = std::env::temp_dir().join(format!("potatoking-test-{}", uuid::Uuid::new_v4()));
    {
        let store = Store::open(&dir).unwrap();
        store.tool_usage("s1", "read_file", true, 12);
        store.usage(potatoking_engine::engine::usage_record("s1", "ollama", "qwen", 10, 20, 0.0));
    }
    let reopened = Store::open(&dir).unwrap();
    assert_eq!(reopened.usage_records().len(), 1);
    assert_eq!(reopened.tool_usage_entries().len(), 1);
    assert_eq!(reopened.usage_records()[0].session_id, "s1");
    std::fs::remove_dir_all(&dir).ok();
}
