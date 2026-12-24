use potatoking_ui::app::{ProviderDraft, SavedState};
use potatoking_ui::model::{Snapshot, UsageSummary};
use potatoking_ui::text::{
    format_cost, format_count, format_duration, format_relative, format_relative_for, Language,
};
use serde_json::json;

#[test]
fn snapshot_contract_reads_the_engine_shape() {
    let value = json!({
        "connected": true,
        "modelConfigured": true,
        "flows": [{"id":"f1","type":"tool_call","label":"read_file({})","timestamp":1,"data":{"toolCallId":"t1"}}],
        "workers": [{"id":"w1","status":"running"}],
        "tasks": [{"id":"t1","title":"inspect","status":"running","createdAt":1,"updatedAt":2}],
        "usage": [{"sessionId":"s1","model":"deepseek","provider":"openai","tokensIn":20,"tokensOut":5,"cost":{"actual":0.02,"total":0.01},"timestamp":1}],
        "providers": [{"id":"openai","kind":"openai","baseUrl":"http://127.0.0.1:11434/v1","models":["m1"]}],
        "watchdog": {"healthy":true,"alerts":[],"lastHeartbeat":1},
        "uptimeMs": 42,
        "message": "ready"
    });
    let snapshot: Snapshot = serde_json::from_value(value).unwrap();
    assert!(snapshot.connected);
    assert!(snapshot.model_configured);
    assert_eq!(snapshot.flows[0].kind, "tool_call");
    assert_eq!(snapshot.flows[0].data["toolCallId"], "t1");
    assert_eq!(snapshot.usage[0].cost_value(), 0.02);
    assert_eq!(snapshot.providers[0].models, vec!["m1"]);
}

#[test]
fn usage_contract_reads_totals_points_and_heatmap() {
    let value = json!({
        "range":"7d",
        "granularity":"day",
        "from":1,
        "to":2,
        "totals":{"tokens":100,"tokensIn":60,"tokensOut":30,"cacheHits":10,"cacheWriteTokens":0,"cost":0.1,"actualCost":0.2,"requests":2,"failures":0,"priced":true},
        "composition":{"input":60,"output":30,"cacheRead":10,"cacheWrite":0},
        "costBreakdown":{"input":0.02,"output":0.03,"cacheRead":0.04,"cacheWrite":0.01},
        "byPoint":[{"key":"2026-12-18","label":"2026-12-18","tokens":100,"tokensIn":60,"tokensOut":30,"cacheHits":10,"cost":0.1,"actualCost":0.2,"requests":2,"failures":0}],
        "bySession":[{"sessionId":"s1","role":"worker","models":["m1"],"lastActivity":2,"avgDurationMs":30,"toolCalls":1,"tokens":100,"requests":2}],
        "byModel":[{"model":"m1","provider":"p","priced":true,"tokens":100,"requests":2}],
        "byRole":[{"key":"worker","label":"worker","tokens":100,"requests":2}],
        "byError":[{"category":"none","requests":2}],
        "heatmap":[{"date":"2026-12-18","requests":2,"tokens":100,"cost":0.2}],
        "statsUpdatedAt":2
    });
    let summary: UsageSummary = serde_json::from_value(value).unwrap();
    assert_eq!(summary.totals.bucket.tokens, 100);
    assert_eq!(summary.by_session.len(), 1);
    assert_eq!(summary.by_session[0].avg_duration_ms, 30);
    assert!((summary.cache_rate() - 10.0 / 70.0).abs() < 0.0001);
    assert_eq!(summary.success_rate(), 1.0);
    assert_eq!(summary.tokens_per_call(), 50.0);
}

#[test]
fn saved_state_round_trip_keeps_provider_fields() {
    let mut saved = SavedState::default();
    saved.language = Language::English;
    let provider = ProviderDraft {
        id: "local".to_string(),
        base_url: "http://127.0.0.1:8080/v1".to_string(),
        models: "alpha, beta".to_string(),
        ..Default::default()
    };
    saved.providers.push(provider);
    let text = serde_json::to_string(&saved).unwrap();
    let parsed: SavedState = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed.language, Language::English);
    assert_eq!(parsed.providers[0].model_list(), vec!["alpha", "beta"]);
    assert_eq!(parsed.providers[0].base_url, "http://127.0.0.1:8080/v1");
}

#[test]
fn formatters_stay_stable() {
    assert_eq!(format_count(999), "999");
    assert_eq!(format_count(1000), "1.00K");
    assert_eq!(format_count(1_200_000), "1.20M");
    assert_eq!(format_cost(0.0), "$0.00");
    assert_eq!(format_duration(65_000), "1m 5s");
    assert_eq!(format_duration(3_600_000), "1h 0m");
    assert_eq!(format_relative(9_999_000, 10_000_000), "1s ago");
    assert_eq!(
        format_relative_for(Language::Chinese, 9_999_000, 10_000_000),
        "1秒前"
    );
}
