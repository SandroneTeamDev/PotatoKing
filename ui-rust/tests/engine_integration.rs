use potatoking_ui::{client, host};
use serde_json::json;

#[test]
fn embedded_engine_answers_snapshots_and_usage() {
    let dir = std::env::temp_dir().join(format!("potatoking-ui-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let connection = host::ensure(&dir).unwrap();
    let snapshot = client::snapshot(&connection).unwrap();
    assert!(snapshot.connected);
    assert!(!snapshot.model_configured);
    let result = client::submit(&connection, "contract smoke").unwrap();
    assert_eq!(result["state"], json!("pending_configuration"));
    let summary = client::usage_summary(&connection, "7d", "day").unwrap();
    assert_eq!(summary.heatmap.len(), 84);
    assert_eq!(summary.totals.bucket.requests, 0);
    let catalog = client::catalog_status(&connection).unwrap();
    assert!(catalog["providers"].as_u64().unwrap_or(0) > 0);
    let _ = client::engine_stop(&connection);
    let _ = std::fs::remove_dir_all(dir);
}
