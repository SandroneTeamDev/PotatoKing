use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Timestamp = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Router,
    Worker,
    Watchdog,
    Subagent,
}

impl AgentRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentRole::Router => "router",
            AgentRole::Worker => "worker",
            AgentRole::Watchdog => "watchdog",
            AgentRole::Subagent => "subagent",
        }
    }
}

impl std::fmt::Display for AgentRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    Full,
    Plan,
    View,
    WorkspaceWrite,
}

impl AccessLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            AccessLevel::Full => "full",
            AccessLevel::Plan => "plan",
            AccessLevel::View => "view",
            AccessLevel::WorkspaceWrite => "workspace_write",
        }
    }
}

impl std::fmt::Display for AccessLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerSource {
    LocalFs,
    LocalTerminal,
    LocalCron,
    LocalGitHook,
    GithubWebhook,
    Email,
    Calendar,
    CustomWebhook,
    UserInput,
}

impl TriggerSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            TriggerSource::LocalFs => "local_fs",
            TriggerSource::LocalTerminal => "local_terminal",
            TriggerSource::LocalCron => "local_cron",
            TriggerSource::LocalGitHook => "local_git_hook",
            TriggerSource::GithubWebhook => "github_webhook",
            TriggerSource::Email => "email",
            TriggerSource::Calendar => "calendar",
            TriggerSource::CustomWebhook => "custom_webhook",
            TriggerSource::UserInput => "user_input",
        }
    }
}

impl std::fmt::Display for TriggerSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for TriggerSource {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "local_fs" => Ok(TriggerSource::LocalFs),
            "local_terminal" => Ok(TriggerSource::LocalTerminal),
            "local_cron" => Ok(TriggerSource::LocalCron),
            "local_git_hook" => Ok(TriggerSource::LocalGitHook),
            "github_webhook" => Ok(TriggerSource::GithubWebhook),
            "email" => Ok(TriggerSource::Email),
            "calendar" => Ok(TriggerSource::Calendar),
            "custom_webhook" => Ok(TriggerSource::CustomWebhook),
            "user_input" => Ok(TriggerSource::UserInput),
            _ => Err(format!("unknown trigger source: {s}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    Network,
    RateLimit,
    ContextLimit,
    ToolFailure,
    Aborted,
    ProviderError,
    Unknown,
}

impl ErrorCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCategory::Network => "network",
            ErrorCategory::RateLimit => "rate_limit",
            ErrorCategory::ContextLimit => "context_limit",
            ErrorCategory::ToolFailure => "tool_failure",
            ErrorCategory::Aborted => "aborted",
            ErrorCategory::ProviderError => "provider_error",
            ErrorCategory::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    pub id: String,
    pub source: TriggerSource,
    pub thread_id: String,
    pub payload: serde_json::Value,
    pub timestamp: Timestamp,
    #[serde(default)]
    pub meta: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub subscribers: Vec<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSession {
    pub id: String,
    pub agent_role: AgentRole,
    pub model_id: String,
    pub access_level: AccessLevel,
    pub worktree: String,
    pub memory_path: String,
    #[serde(default)]
    pub subscribed_threads: Vec<String>,
    pub status: WorkerStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_worker_id: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl WorkerSession {
    pub fn new(
        id: String,
        agent_role: AgentRole,
        model_id: String,
        access_level: AccessLevel,
        worktree: String,
        memory_path: String,
    ) -> Self {
        let now = now_ms();
        Self {
            id,
            agent_role,
            model_id,
            access_level,
            worktree,
            memory_path,
            subscribed_threads: Vec::new(),
            status: WorkerStatus::Idle,
            task_id: None,
            parent_worker_id: None,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerStatus {
    Idle,
    Running,
    Blocked,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterSession {
    pub id: String,
    pub model_id: String,
    #[serde(default)]
    pub active_workers: Vec<String>,
    #[serde(default)]
    pub pending_triggers: Vec<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: HashMap<String, serde_json::Value>,
    pub status: ToolCallStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Pending,
    Running,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCall {
    pub id: String,
    pub provider: String,
    pub model: String,
    pub role: AgentRole,
    pub messages: Vec<serde_json::Value>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: f64,
    pub started_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assigned_worker: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Assigned,
    Running,
    Review,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub id: String,
    pub role: AgentRole,
    pub model_id: String,
    #[serde(default)]
    pub context: Vec<serde_json::Value>,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRecord>,
    #[serde(default)]
    pub subscriptions: Vec<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineRef {
    pub id: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<Vec<InlineRef>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchdogState {
    pub interval_ms: u64,
    pub last_heartbeat: Timestamp,
    #[serde(default)]
    pub alerts: Vec<String>,
    pub healthy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub id: String,
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub headers: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Openai,
    Anthropic,
    Gemini,
    Ollama,
    LlamaCpp,
    Mnn,
    Custom,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderKind::Openai => "openai",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Ollama => "ollama",
            ProviderKind::LlamaCpp => "llama_cpp",
            ProviderKind::Mnn => "mnn",
            ProviderKind::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAssignment {
    pub chat_model: String,
    pub memory_model: String,
    pub summary_model: String,
    pub ui_model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBreakdownRecord {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub total: f64,
    pub actual: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecord {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub role: AgentRole,
    pub provider: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cache_hits: u64,
    pub cache_write_tokens: u64,
    pub cost: CostBreakdownRecord,
    pub price_multiplier: f64,
    pub priced: bool,
    pub duration_ms: u64,
    pub tool_calls: u64,
    pub retries: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_category: Option<ErrorCategory>,
    pub timestamp: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUsageRecord {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    pub tool: String,
    pub ok: bool,
    pub duration_ms: u64,
    pub timestamp: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFlowNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: FlowNodeType,
    pub label: String,
    pub data: HashMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<AgentFlowNode>>,
    pub timestamp: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowNodeType {
    Trigger,
    RouterDecision,
    WorkerStart,
    ToolCall,
    WorkerDone,
    Error,
    WatchdogAlert,
    Speculative,
}

impl FlowNodeType {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlowNodeType::Trigger => "trigger",
            FlowNodeType::RouterDecision => "router_decision",
            FlowNodeType::WorkerStart => "worker_start",
            FlowNodeType::ToolCall => "tool_call",
            FlowNodeType::WorkerDone => "worker_done",
            FlowNodeType::Error => "error",
            FlowNodeType::WatchdogAlert => "watchdog_alert",
            FlowNodeType::Speculative => "speculative",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterRule {
    pub id: String,
    pub source: Option<TriggerSource>,
    pub conditions: HashMap<String, serde_json::Value>,
    pub action: FastPathResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastPathResult {
    Pass,
    Drop,
    Candidate,
}

impl FastPathResult {
    pub fn as_str(&self) -> &'static str {
        match self {
            FastPathResult::Pass => "pass",
            FastPathResult::Drop => "drop",
            FastPathResult::Candidate => "candidate",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: PluginKind,
    pub entry: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    UiPanel,
    Tool,
    Agent,
    Automation,
    McpServer,
    Skill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSnapshot {
    pub connected: bool,
    pub model_configured: bool,
    pub router: RouterSession,
    pub workers: Vec<WorkerSnapshot>,
    pub tasks: Vec<TaskRecord>,
    pub flows: Vec<AgentFlowNode>,
    pub watchdog: WatchdogState,
    pub usage: Vec<UsageRecord>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSnapshot {
    pub id: String,
    pub status: WorkerStatus,
    pub tool_calls: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    pub method: String,
    #[serde(default)]
    pub params: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

pub fn now_ms() -> Timestamp {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as Timestamp
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
