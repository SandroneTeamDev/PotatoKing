use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub timestamp: i64,
    pub data: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerEntry {
    pub id: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskEntry {
    pub id: String,
    pub title: String,
    pub status: String,
    pub assigned_worker: Option<String>,
    pub result: Option<Value>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsageEntry {
    pub session_id: String,
    pub model: String,
    pub provider: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: Value,
    pub timestamp: i64,
}

impl UsageEntry {
    pub fn cost_value(&self) -> f64 {
        match &self.cost {
            Value::Number(value) => value.as_f64().unwrap_or(0.0),
            Value::Object(map) => map
                .get("actual")
                .or_else(|| map.get("total"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProviderEntry {
    pub id: String,
    pub kind: String,
    pub base_url: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WatchdogInfo {
    pub healthy: bool,
    pub alerts: Vec<String>,
    pub last_heartbeat: i64,
}

impl Default for WatchdogInfo {
    fn default() -> Self {
        Self {
            healthy: true,
            alerts: Vec::new(),
            last_heartbeat: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Snapshot {
    pub connected: bool,
    pub model_configured: bool,
    pub flows: Vec<FlowEntry>,
    pub workers: Vec<WorkerEntry>,
    pub tasks: Vec<TaskEntry>,
    pub usage: Vec<UsageEntry>,
    pub providers: Vec<ProviderEntry>,
    pub watchdog: WatchdogInfo,
    pub uptime_ms: i64,
    pub message: String,
    pub router: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bucket {
    pub tokens: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cache_hits: u64,
    pub cache_write_tokens: u64,
    pub cost: f64,
    pub actual_cost: f64,
    pub requests: u64,
    pub failures: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Totals {
    #[serde(flatten)]
    pub bucket: Bucket,
    pub priced: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsagePoint {
    pub key: String,
    pub label: String,
    #[serde(flatten)]
    pub bucket: Bucket,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionBucket {
    pub session_id: String,
    pub worker_id: Option<String>,
    pub role: String,
    pub models: Vec<String>,
    pub last_activity: i64,
    pub avg_duration_ms: u64,
    pub tool_calls: u64,
    #[serde(flatten)]
    pub bucket: Bucket,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModelBucket {
    pub model: String,
    pub provider: String,
    pub priced: bool,
    #[serde(flatten)]
    pub bucket: Bucket,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Composition {
    pub input: u64,
    pub output: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CostParts {
    pub input: f64,
    pub output: f64,
    #[serde(rename = "cacheRead")]
    pub cache_read: f64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ErrorBucket {
    pub category: String,
    pub requests: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HeatCell {
    pub date: String,
    pub requests: u64,
    pub tokens: u64,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsageSummary {
    pub range: String,
    pub granularity: String,
    pub from: i64,
    pub to: i64,
    pub totals: Totals,
    pub composition: Composition,
    pub cost_breakdown: CostParts,
    pub by_point: Vec<UsagePoint>,
    pub by_session: Vec<SessionBucket>,
    pub by_model: Vec<ModelBucket>,
    pub by_role: Vec<UsagePoint>,
    pub by_error: Vec<ErrorBucket>,
    pub heatmap: Vec<HeatCell>,
    pub stats_updated_at: i64,
}

impl UsageSummary {
    pub fn sessions(&self) -> usize {
        self.by_session.len()
    }

    pub fn cache_rate(&self) -> f64 {
        let total = self.composition.input + self.composition.cache_read;
        if total == 0 {
            0.0
        } else {
            self.composition.cache_read as f64 / total as f64
        }
    }

    pub fn success_rate(&self) -> f64 {
        if self.totals.bucket.requests == 0 {
            1.0
        } else {
            1.0 - self.totals.bucket.failures as f64 / self.totals.bucket.requests as f64
        }
    }

    pub fn average_latency(&self) -> f64 {
        if self.by_session.is_empty() {
            return 0.0;
        }
        let calls: u64 = self
            .by_session
            .iter()
            .map(|entry| entry.bucket.requests)
            .sum();
        if calls == 0 {
            return 0.0;
        }
        let weighted: f64 = self
            .by_session
            .iter()
            .map(|entry| entry.avg_duration_ms as f64 * entry.bucket.requests as f64)
            .sum();
        weighted / calls as f64
    }

    pub fn tokens_per_call(&self) -> f64 {
        if self.totals.bucket.requests == 0 {
            0.0
        } else {
            self.totals.bucket.tokens as f64 / self.totals.bucket.requests as f64
        }
    }

    pub fn is_empty(&self) -> bool {
        self.totals.bucket.requests == 0
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolBucket {
    pub tool: String,
    pub calls: u64,
    pub failures: u64,
    pub avg_duration_ms: u64,
    pub total_duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub context: Option<u64>,
    pub max_output: Option<u64>,
    pub reasoning: Option<bool>,
    pub tools: Option<bool>,
    pub cost: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogHit {
    pub provider: String,
    pub provider_name: String,
    pub model: CatalogModel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageAuthor {
    User,
    Engine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub author: MessageAuthor,
    pub text: String,
    pub status: String,
    pub detail: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Chat,
    Flows,
    Usage,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Chat, Tab::Flows, Tab::Usage, Tab::Settings];

    pub fn index(self) -> usize {
        match self {
            Tab::Chat => 0,
            Tab::Flows => 1,
            Tab::Usage => 2,
            Tab::Settings => 3,
        }
    }

    pub fn from_index(value: usize) -> Self {
        match value {
            1 => Tab::Flows,
            2 => Tab::Usage,
            3 => Tab::Settings,
            _ => Tab::Chat,
        }
    }
}
