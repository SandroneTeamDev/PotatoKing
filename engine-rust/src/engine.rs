use crate::catalog::CatalogState;
use crate::filter::TwoLevelFilter;
use crate::memory::InlineSpillManager;
use crate::models::{create_provider, ModelProvider, ToolSchema};
use crate::store::Store;
use crate::tools::{builtin_tools, ToolContext, ToolRegistry};
use crate::types::{
    new_id, now_ms, AccessLevel, AgentFlowNode, AgentRole, CostBreakdownRecord, FlowNodeType,
    ProviderConfig, RouterSession, SessionState, TaskRecord, TaskStatus, ToolCall, ToolCallStatus,
    Trigger, TriggerSource, UsageRecord, WatchdogState, WorkerSession, WorkerSnapshot, WorkerStatus,
};
use crate::usage::{summarize, HolidayCalendar, PriceTable};
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const PRICING_DATA: &str = include_str!("../pricing/models-dev.json");
const HOLIDAY_DATA: &str = include_str!("../holidays/cn.json");
const CATALOG_DATA: &str = include_str!("../catalog/models-dev.json");

pub struct WorkerState {
    pub session: WorkerSession,
    pub tool_calls: Vec<ToolCall>,
}

pub struct Engine {
    pub bus: crate::event_bus::EventBus,
    pub store: Store,
    started_at: i64,
    providers: RwLock<HashMap<String, ProviderConfig>>,
    clients: RwLock<HashMap<String, Arc<dyn ModelProvider>>>,
    router: Mutex<RouterSession>,
    watchdog: Mutex<WatchdogState>,
    workers: RwLock<HashMap<String, WorkerState>>,
    pending: Mutex<Vec<Trigger>>,
    prices: RwLock<PriceTable>,
    holidays: RwLock<HolidayCalendar>,
    catalog: RwLock<CatalogState>,
    filter: RwLock<Arc<TwoLevelFilter>>,
    memory: Mutex<InlineSpillManager>,
    stopping: Arc<AtomicBool>,
    data_dir: PathBuf,
}

fn load_prices() -> PriceTable {
    if let Ok(path) = std::env::var("POTATOKING_PRICES") {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return PriceTable::from_json(&text);
        }
    }
    PriceTable::from_json(PRICING_DATA)
}

fn load_holidays() -> HolidayCalendar {
    if let Ok(path) = std::env::var("POTATOKING_HOLIDAYS") {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return HolidayCalendar::from_json(&text);
        }
    }
    HolidayCalendar::from_json(HOLIDAY_DATA)
}

fn load_catalog() -> CatalogState {
    if let Ok(path) = std::env::var("POTATOKING_CATALOG") {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return CatalogState::from_json(&text);
        }
    }
    CatalogState::from_json(CATALOG_DATA)
}

fn providers_path(dir: &Path) -> PathBuf {
    dir.join("providers.json")
}

fn read_providers(dir: &Path) -> Vec<ProviderConfig> {
    let Ok(text) = std::fs::read_to_string(providers_path(dir)) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ProviderConfig>>(&text).unwrap_or_default()
}

fn save_providers(dir: &Path, providers: &HashMap<String, ProviderConfig>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut list: Vec<&ProviderConfig> = providers
        .values()
        .filter(|provider| {
            !provider.id.is_empty() && !provider.base_url.is_empty() && !provider.models.is_empty()
        })
        .collect();
    list.sort_by(|left, right| left.id.cmp(&right.id));
    let body = serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".to_string());
    let temp = dir.join(format!("providers.{}.tmp", uuid::Uuid::new_v4().simple()));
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
    let target = providers_path(dir);
    if std::fs::rename(&temp, &target).is_err() {
        #[cfg(windows)]
        let _ = std::fs::remove_file(&target);
        if let Err(error) = std::fs::rename(&temp, &target) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
    }
    Ok(())
}

impl Engine {
    pub fn new(store: Store, data_dir: PathBuf) -> Arc<Self> {
        let now = now_ms();
        let stored_providers = read_providers(&data_dir);
        let engine = Arc::new(Self {
            bus: crate::event_bus::EventBus::new(),
            store,
            started_at: now,
            providers: RwLock::new(HashMap::new()),
            clients: RwLock::new(HashMap::new()),
            router: Mutex::new(RouterSession {
                id: new_id(),
                model_id: String::new(),
                active_workers: Vec::new(),
                pending_triggers: Vec::new(),
                created_at: now,
                updated_at: now,
            }),
            watchdog: Mutex::new(WatchdogState {
                interval_ms: 5000,
                last_heartbeat: now,
                alerts: Vec::new(),
                healthy: true,
            }),
            workers: RwLock::new(HashMap::new()),
            pending: Mutex::new(Vec::new()),
            prices: RwLock::new(load_prices()),
            holidays: RwLock::new(load_holidays()),
            catalog: RwLock::new(load_catalog()),
            filter: RwLock::new(Arc::new(TwoLevelFilter::new())),
            memory: Mutex::new(InlineSpillManager::default()),
            stopping: Arc::new(AtomicBool::new(false)),
            data_dir,
        });
        let default = ProviderConfig {
            id: "openai".to_string(),
            kind: crate::types::ProviderKind::Openai,
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            api_key: None,
            models: Vec::new(),
            headers: HashMap::new(),
            body: None,
        };
        engine.providers.write().insert(default.id.clone(), default.clone());
        engine.clients.write().insert(default.id.clone(), create_provider(&default));
        for config in stored_providers {
            let _ = engine.install_provider(config);
        }
        engine.memory.lock().inline("router", "router session", &[]);
        engine
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub fn model_configured(&self) -> bool {
        self.providers.read().values().any(|p| !p.models.is_empty())
    }

    pub fn uptime_ms(&self) -> i64 {
        now_ms() - self.started_at
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    pub fn request_stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
    }

    pub fn restart_counter(&self) -> Arc<AtomicBool> {
        self.stopping.clone()
    }

    pub fn heartbeat(&self) {
        let mut watchdog = self.watchdog.lock();
        watchdog.last_heartbeat = now_ms();
        let stalled: Vec<String> = self
            .workers
            .read()
            .values()
            .filter(|w| w.session.status == WorkerStatus::Running)
            .map(|w| w.session.id.clone())
            .collect();
        watchdog.alerts = stalled
            .into_iter()
            .map(|id| format!("worker {id} has not reported progress"))
            .collect();
        watchdog.healthy = watchdog.alerts.is_empty();
    }

    pub fn watchdog_state(&self) -> WatchdogState {
        let mut state = self.watchdog.lock().clone();
        state.last_heartbeat = now_ms();
        state.healthy = state.alerts.is_empty();
        state
    }

    fn record_usage(
        &self,
        session_id: &str,
        role: AgentRole,
        provider: &str,
        model: &str,
        tokens_in: u64,
        tokens_out: u64,
        cache_hits: u64,
        duration_ms: u64,
        tool_calls: u64,
    ) {
        let at = now_ms();
        let budget = self.prices.read();
        let calendar = self.holidays.read();
        let breakdown = budget.estimate(
            provider,
            model,
            tokens_in.saturating_sub(cache_hits),
            tokens_out,
            cache_hits,
            0,
            at,
            &calendar,
        );
        drop(calendar);
        drop(budget);
        self.store.usage(UsageRecord {
            id: None,
            request_id: None,
            session_id: session_id.to_string(),
            worker_id: None,
            task_id: None,
            role,
            provider: provider.to_string(),
            model: model.to_string(),
            requested_model: None,
            reasoning_effort: None,
            stream: false,
            stop_reason: None,
            endpoint: None,
            tokens_in,
            tokens_out,
            cache_hits,
            cache_write_tokens: 0,
            cost: CostBreakdownRecord {
                input: breakdown.input,
                output: breakdown.output,
                cache_read: breakdown.cache_read,
                cache_write: breakdown.cache_write,
                total: breakdown.total,
                actual: breakdown.actual,
            },
            price_multiplier: breakdown.multiplier,
            priced: breakdown.priced,
            duration_ms,
            tool_calls,
            retries: 0,
            error_category: None,
            timestamp: at,
        });
    }

    pub fn register_provider(&self, config: ProviderConfig) -> Result<Value, String> {
        let value = self.install_provider(config)?;
        let snapshot = self.providers.read().clone();
        save_providers(&self.data_dir, &snapshot)
            .map_err(|error| format!("cannot persist providers: {error}"))?;
        Ok(value)
    }

    fn install_provider(&self, config: ProviderConfig) -> Result<Value, String> {
        if config.id.is_empty() || config.base_url.is_empty() {
            return Err("id and baseUrl are required".to_string());
        }
        let mut config = config;
        if config.models.is_empty() {
            let catalog = self.catalog.read();
            if let Some(known) = catalog.catalog.providers.get(&config.id) {
                config.models = known.models.keys().cloned().collect();
            }
        }
        self.providers.write().insert(config.id.clone(), config.clone());
        self.clients.write().insert(config.id.clone(), create_provider(&config));
        let mut router = self.router.lock();
        if router.model_id.is_empty() {
            if let Some(first) = config.models.first() {
                router.model_id = first.clone();
            }
        }
        drop(router);
        Ok(json!({ "registered": true, "models": config.models }))
    }

    pub async fn probe_models(&self) -> bool {
        let mut healthy = false;
        let clients: Vec<(String, Arc<dyn ModelProvider>)> = self
            .clients
            .read()
            .iter()
            .map(|(id, client)| (id.clone(), client.clone()))
            .collect();
        for (id, client) in clients {
            if !self.providers.read().get(&id).map(|p| !p.models.is_empty()).unwrap_or(false) {
                continue;
            }
            if client.health_check().await {
                healthy = true;
            }
        }
        healthy
    }

    fn provider_for(&self, model: &str) -> Option<(String, Arc<dyn ModelProvider>)> {
        let providers = self.providers.read();
        for (id, config) in providers.iter() {
            if config.models.iter().any(|m| m == model) {
                if let Some(client) = self.clients.read().get(id) {
                    return Some((id.clone(), client.clone()));
                }
            }
        }
        drop(providers);
        if let Some((id, config)) = self.providers.read().iter().find(|(_, c)| !c.models.is_empty()) {
            if let Some(client) = self.clients.read().get(id) {
                return Some((id.clone(), client.clone()));
            }
            let _ = config;
        }
        if let Some((id, client)) = self.clients.read().iter().next() {
            return Some((id.clone(), client.clone()));
        }
        None
    }

    pub async fn submit(self: &Arc<Self>, text: &str) -> Value {
        let now = now_ms();
        let trigger = Trigger {
            id: new_id(),
            source: TriggerSource::CustomWebhook,
            thread_id: new_id(),
            payload: Value::String(text.trim().to_string()),
            timestamp: now,
            meta: HashMap::new(),
        };
        let filter = self.filter.read().clone();
        let verdict = filter.filter(&trigger).await;
        if !verdict.1 {
            self.store.flow(AgentFlowNode {
                id: new_id(),
                node_type: FlowNodeType::Trigger,
                label: "Trigger filtered out before routing".to_string(),
                data: HashMap::from([
                    ("triggerId".to_string(), json!(trigger.id)),
                    ("text".to_string(), json!(text.trim())),
                    ("action".to_string(), json!(verdict.0)),
                    ("state".to_string(), json!("filtered")),
                ]),
                children: None,
                timestamp: now,
            });
            return json!({ "triggerId": trigger.id, "state": "pending_configuration" });
        }

        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::Trigger,
            label: "User task received".to_string(),
            data: HashMap::from([
                ("text".to_string(), json!(text.trim())),
                ("source".to_string(), json!("custom_webhook")),
                ("triggerId".to_string(), json!(trigger.id)),
                ("action".to_string(), json!(verdict.0)),
            ]),
            children: None,
            timestamp: now,
        });

        if !self.model_configured() {
            return json!({ "triggerId": trigger.id, "state": "pending_configuration" });
        }

        self.pending.lock().push(trigger.clone());
        self.router.lock().pending_triggers.push(trigger.id.clone());

        let engine = self.clone();
        let dispatch_trigger = trigger.clone();
        tokio::spawn(async move {
            engine.route_and_dispatch(dispatch_trigger).await;
        });

        json!({ "triggerId": trigger.id, "state": "queued" })
    }

    async fn route_and_dispatch(self: &Arc<Self>, trigger: Trigger) {
        let router_model = self.router.lock().model_id.clone();
        let (provider_id, provider) = match self.provider_for(&router_model) {
            Some(found) => found,
            None => return,
        };
        let started = now_ms();
        let messages = vec![
            json!({
                "role": "system",
                "content": "You are the router layer of a multi-agent system. Decide which triggers require action and how to group them into tasks. Return JSON: {\"tasks\": [{\"threadId\": \"...\", \"title\": \"...\", \"description\": \"...\"}]} or {\"tasks\": []} if no action needed."
            }),
            json!({
                "role": "user",
                "content": format!("[custom_webhook] {}", trigger.payload)
            }),
        ];

        let mut tasks: Vec<(String, String)> = Vec::new();
        if let Ok(response) = provider.invoke(&router_model, messages, None).await {
            self.record_usage(
                &self.router.lock().id.clone(),
                AgentRole::Router,
                &provider_id,
                &router_model,
                response.tokens_in,
                response.tokens_out,
                response.cache_read_tokens.unwrap_or(0),
                (now_ms() - started) as u64,
                0,
            );
            if let Ok(parsed) = serde_json::from_str::<Value>(response.text.trim()) {
                if let Some(list) = parsed["tasks"].as_array() {
                    for task in list {
                        let title = task["title"].as_str().unwrap_or("").to_string();
                        let thread_id = task["threadId"].as_str().unwrap_or(&trigger.thread_id).to_string();
                        if !title.is_empty() {
                            tasks.push((thread_id, title));
                        }
                    }
                }
            }
        }

        if tasks.is_empty() {
            let title = trigger
                .payload
                .as_str()
                .unwrap_or("task")
                .lines()
                .next()
                .unwrap_or("task")
                .chars()
                .take(120)
                .collect::<String>();
            tasks.push((trigger.thread_id.clone(), title));
        }

        for (thread_id, title) in tasks {
            let worker = self.spawn_worker(&thread_id, &title);
            let engine = self.clone();
            let trigger_clone = trigger.clone();
            tokio::spawn(async move {
                engine.run_worker(worker, trigger_clone).await;
            });
        }

        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::RouterDecision,
            label: "router dispatched work".to_string(),
            data: HashMap::from([("triggerId".to_string(), json!(trigger.id))]),
            children: None,
            timestamp: now_ms(),
        });
    }

    fn spawn_worker(&self, thread_id: &str, title: &str) -> String {
        let worker_id = new_id();
        let model_id = self
            .providers
            .read()
            .values()
            .flat_map(|p| p.models.iter().cloned())
            .last()
            .unwrap_or_default();
        let worktree = self.data_dir.join("workers").join(&worker_id);
        let memory_path = self.data_dir.join("memory").join(format!("{worker_id}.md"));
        let _ = std::fs::create_dir_all(&worktree);
        if let Some(parent) = memory_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let session = WorkerSession::new(
            worker_id.clone(),
            AgentRole::Worker,
            model_id,
            AccessLevel::WorkspaceWrite,
            worktree.to_string_lossy().to_string(),
            memory_path.to_string_lossy().to_string(),
        );
        let mut session = session;
        session.subscribed_threads = vec![thread_id.to_string()];
        session.task_id = Some(title.to_string());
        session.status = WorkerStatus::Idle;
        self.bus.register_worker(session.clone());
        self.bus.subscribe(thread_id, &worker_id);
        self.workers.write().insert(
            worker_id.clone(),
            WorkerState { session, tool_calls: Vec::new() },
        );
        {
            let mut router = self.router.lock();
            router.active_workers.push(worker_id.clone());
            router.updated_at = now_ms();
        }
        let task = TaskRecord {
            id: worker_id.clone(),
            title: title.to_string(),
            status: TaskStatus::Assigned,
            assigned_worker: Some(worker_id.clone()),
            created_at: now_ms(),
            updated_at: now_ms(),
            result: None,
        };
        self.store.task(task.clone());
        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::WorkerStart,
            label: title.to_string(),
            data: HashMap::from([
                ("workerId".to_string(), json!(worker_id)),
                ("threadId".to_string(), json!(thread_id)),
            ]),
            children: None,
            timestamp: now_ms(),
        });
        self.store.session(SessionState {
            id: worker_id.clone(),
            role: AgentRole::Worker,
            model_id: String::new(),
            context: Vec::new(),
            tool_calls: Vec::new(),
            task: Some(task),
            subscriptions: vec![thread_id.to_string()],
            created_at: now_ms(),
            updated_at: now_ms(),
        });
        worker_id
    }

    async fn run_worker(self: &Arc<Self>, worker_id: String, trigger: Trigger) {
        let (model_id, worktree) = {
            let workers = self.workers.read();
            let Some(state) = workers.get(&worker_id) else { return };
            (state.session.model_id.clone(), state.session.worktree.clone())
        };
        let Some((provider_id, provider)) = self.provider_for(&model_id) else { return };

        if let Some(state) = self.workers.write().get_mut(&worker_id) {
            state.session.status = WorkerStatus::Running;
            state.session.updated_at = now_ms();
        }

        let registry = build_registry(AccessLevel::WorkspaceWrite);
        let ctx = ToolContext { worktree: worktree.clone() };
        let tools: Vec<ToolSchema> = registry.schemas();

        let mut messages: Vec<Value> = vec![
            json!({
                "role": "system",
                "content": format!(
                    "You are a worker agent with \"workspace_write\" access level.\nAvailable tools: {}.\nWorking directory: {worktree}.\nYou report results to the router, not directly to the user.",
                    registry.names().join(", ")
                )
            }),
            json!({
                "role": "user",
                "content": json!({
                    "task": trigger.payload,
                    "source": "custom_webhook",
                    "thread": trigger.thread_id,
                }).to_string()
            }),
        ];

        let mut final_text = String::from("max steps reached");
        let max_steps = 12;
        for _ in 0..max_steps {
            if self.stopping() {
                break;
            }
            let started = now_ms();
            let response = match provider.invoke(&model_id, messages.clone(), Some(tools.clone())).await {
                Ok(response) => response,
                Err(error) => {
                    self.store.flow(AgentFlowNode {
                        id: new_id(),
                        node_type: FlowNodeType::Error,
                        label: error.clone(),
                        data: HashMap::from([("workerId".to_string(), json!(worker_id))]),
                        children: None,
                        timestamp: now_ms(),
                    });
                    break;
                }
            };

            self.record_usage(
                &worker_id,
                AgentRole::Worker,
                &provider_id,
                &model_id,
                response.tokens_in,
                response.tokens_out,
                response.cache_read_tokens.unwrap_or(0),
                (now_ms() - started) as u64,
                response.tool_calls.as_ref().map(|c| c.len() as u64).unwrap_or(0),
            );

            let Some(calls) = response.tool_calls.clone() else {
                final_text = response.text.clone();
                break;
            };
            if calls.is_empty() {
                final_text = response.text.clone();
                break;
            }

            let assistant_calls: Vec<Value> = calls
                .iter()
                .map(|call| {
                    json!({
                        "id": call.id,
                        "type": "function",
                        "function": { "name": call.name, "arguments": json_text(&call.args) }
                    })
                })
                .collect();
            messages.push(json!({
                "role": "assistant",
                "content": response.text,
                "tool_calls": assistant_calls,
            }));

            for call in calls {
                let args_value = Value::Object(call.args.clone().into_iter().collect());
                let started_at = now_ms();
                self.store.flow(AgentFlowNode {
                    id: new_id(),
                    node_type: FlowNodeType::ToolCall,
                    label: format!("{}({})", call.name, truncate_label(&args_value.to_string())),
                    data: HashMap::from([("toolCallId".to_string(), json!(call.id))]),
                    children: None,
                    timestamp: started_at,
                });
                let outcome = registry.execute(&call.name, &args_value, &ctx);
                let (ok, value) = match outcome {
                    Ok(value) => (true, value),
                    Err(error) => (false, json!(error)),
                };
                self.store.tool_usage(&worker_id, &call.name, ok, (now_ms() - started_at) as u64);
                {
                    let mut workers = self.workers.write();
                    if let Some(state) = workers.get_mut(&worker_id) {
                        state.tool_calls.push(ToolCall {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            args: call.args.clone(),
                            status: if ok { ToolCallStatus::Done } else { ToolCallStatus::Error },
                            result: if ok { Some(value.clone()) } else { None },
                            error: if ok { None } else { value.as_str().map(|s| s.to_string()) },
                            started_at,
                            finished_at: Some(now_ms()),
                        });
                    }
                }
                self.store.flow(AgentFlowNode {
                    id: new_id(),
                    node_type: if ok { FlowNodeType::WorkerStart } else { FlowNodeType::Error },
                    label: if ok { format!("{} ok", call.name) } else { format!("{} failed", call.name) },
                    data: HashMap::from([
                        ("toolCallId".to_string(), json!(call.id)),
                        ("duration".to_string(), json!(now_ms() - started_at)),
                    ]),
                    children: None,
                    timestamp: now_ms(),
                });
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call.id,
                    "content": if ok { value.to_string() } else { format!("Error: {value}") },
                }));
            }
        }

        if let Some(state) = self.workers.write().get_mut(&worker_id) {
            state.session.status = WorkerStatus::Done;
            state.session.updated_at = now_ms();
        }
        {
            let mut router = self.router.lock();
            router.active_workers.retain(|id| id != &worker_id);
            router.updated_at = now_ms();
        }
        self.store.update_task(&worker_id, |task| {
            task.status = TaskStatus::Done;
            task.updated_at = now_ms();
            task.result = Some(json!(final_text));
        });
        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::WorkerDone,
            label: "Worker finished".to_string(),
            data: HashMap::from([("workerId".to_string(), json!(worker_id))]),
            children: None,
            timestamp: now_ms(),
        });
    }

    pub fn cancel(&self, worker_id: &str) -> Value {
        let mut workers = self.workers.write();
        match workers.get_mut(worker_id) {
            Some(state) => {
                state.session.status = WorkerStatus::Cancelled;
                state.session.updated_at = now_ms();
                self.store.flow(AgentFlowNode {
                    id: new_id(),
                    node_type: FlowNodeType::Error,
                    label: "cancelled by user".to_string(),
                    data: HashMap::from([("workerId".to_string(), json!(worker_id))]),
                    children: None,
                    timestamp: now_ms(),
                });
                json!({ "cancelled": true })
            }
            None => json!({ "cancelled": false }),
        }
    }

    pub async fn ask_watchdog(&self, question: &str) -> Value {
        let state = self.watchdog_state();
        let heuristic = format!(
            "Watchdog has been running for {}s. Heartbeat at {}, healthy={}. Alerts: {}. Question acknowledged: {question}",
            (now_ms() - self.started_at) / 1000,
            state.last_heartbeat,
            state.healthy,
            if state.alerts.is_empty() { "none".to_string() } else { state.alerts.join("; ") }
        );
        let model_id = {
            let router = self.router.lock();
            if router.model_id.is_empty() { String::new() } else { router.model_id.clone() }
        };
        if model_id.is_empty() {
            return json!({ "question": question, "healthy": state.healthy, "alerts": state.alerts, "answer": heuristic, "source": "heuristic", "checkedAt": now_ms() });
        }
        let Some((provider_id, provider)) = self.provider_for(&model_id) else {
            return json!({ "question": question, "healthy": state.healthy, "alerts": state.alerts, "answer": heuristic, "source": "heuristic", "checkedAt": now_ms() });
        };
        let workers: Vec<Value> = self
            .workers
            .read()
            .values()
            .map(|w| json!({ "id": w.session.id, "status": w.session.status, "toolCalls": w.tool_calls.len() }))
            .collect();
        let payload = json!({
            "question": question,
            "healthy": state.healthy,
            "alerts": state.alerts,
            "workers": workers,
        });
        let messages = vec![
            json!({ "role": "system", "content": "You are the watchdog control loop of a local multi-agent runtime. Judge whether running workers still make real progress and answer the operator. Be concrete and short. Never invent worker ids or numbers that are not in the context." }),
            json!({ "role": "user", "content": payload.to_string() }),
        ];
        let started = now_ms();
        match provider.invoke(&model_id, messages, None).await {
            Ok(response) => {
                self.record_usage(
                    "watchdog",
                    AgentRole::Watchdog,
                    &provider_id,
                    &model_id,
                    response.tokens_in,
                    response.tokens_out,
                    response.cache_read_tokens.unwrap_or(0),
                    (now_ms() - started) as u64,
                    0,
                );
                let answer = response.text.trim().to_string();
                if answer.is_empty() {
                    json!({ "question": question, "healthy": state.healthy, "alerts": state.alerts, "answer": heuristic, "source": "heuristic", "checkedAt": now_ms() })
                } else {
                    json!({ "question": question, "healthy": state.healthy, "alerts": state.alerts, "answer": answer, "source": "model", "checkedAt": now_ms() })
                }
            }
            Err(error) => json!({
                "question": question,
                "healthy": state.healthy,
                "alerts": state.alerts,
                "answer": format!("{heuristic} (model judgement unavailable: {error})"),
                "source": "heuristic",
                "checkedAt": now_ms(),
            }),
        }
    }

    pub fn snapshot(&self) -> Value {
        let workers: Vec<Value> = self
            .workers
            .read()
            .values()
            .map(|w| json!({ "id": w.session.id, "status": w.session.status }))
            .collect();
        let router = self.router.lock().clone();
        json!({
            "connected": true,
            "modelConfigured": self.model_configured(),
            "router": router,
            "workers": workers,
            "tasks": self.store.tasks(),
            "flows": self.store.flows(),
            "watchdog": self.watchdog_state(),
            "usage": self.usage_view(),
            "providers": self.provider_list(),
            "uptimeMs": self.uptime_ms(),
            "message": if self.model_configured() {
                "Local engine online · model configured"
            } else {
                "Local engine online · model not configured"
            },
        })
    }

    pub fn provider_list(&self) -> Vec<Value> {
        self.providers
            .read()
            .values()
            .map(|p| json!({ "id": p.id, "kind": p.kind.as_str(), "baseUrl": p.base_url, "models": p.models }))
            .collect()
    }

    pub fn usage_view(&self) -> Vec<Value> {
        self.store
            .usage_records()
            .iter()
            .map(|record| {
                json!({
                    "sessionId": record.session_id,
                    "model": record.model,
                    "provider": record.provider,
                    "tokensIn": record.tokens_in,
                    "tokensOut": record.tokens_out,
                    "cost": record.cost.total,
                    "timestamp": record.timestamp,
                })
            })
            .collect()
    }

    pub fn usage_summary(&self, range: &str, granularity: &str) -> Value {
        let now = now_ms();
        let records = self.store.usage_records();
        let summary = summarize(&records, range, granularity, now);
        serde_json::to_value(summary).unwrap_or(Value::Null)
    }

    pub fn usage_errors(&self, range: &str) -> Value {
        let now = now_ms();
        let from = crate::usage::range_window(range, now);
        let records = self.store.usage_records();
        serde_json::to_value(crate::usage::error_breakdown(&records, from, now)).unwrap_or(Value::Null)
    }

    pub fn usage_export(&self, range: &str, format: &str) -> Value {
        let now = now_ms();
        let from = crate::usage::range_window(range, now);
        let records: Vec<UsageRecord> = self
            .store
            .usage_records()
            .into_iter()
            .filter(|r| r.timestamp >= from && r.timestamp <= now)
            .collect();
        if format == "json" {
            json!({
                "format": "json",
                "rows": records.len(),
                "content": serde_json::to_string_pretty(&records).unwrap_or_default(),
            })
        } else {
            let (rows, content) = crate::usage::export_csv(&records);
            json!({ "format": "csv", "rows": rows, "content": content })
        }
    }

    pub fn usage_tools(&self, range: &str) -> Value {
        let now = now_ms();
        let from = crate::usage::range_window(range, now);
        let entries = self.store.tool_usage_entries();
        serde_json::to_value(crate::usage::tool_stats(&entries, from, now)).unwrap_or(Value::Null)
    }

    pub fn cleanup_usage(&self, keep_days: i64) -> Value {
        let days = keep_days.clamp(1, 3650);
        let cutoff = now_ms() - days * 86_400_000;
        let deleted = self.store.cleanup_usage(days);
        json!({ "deleted": deleted, "cutoff": cutoff })
    }

    pub fn price_status(&self) -> Value {
        let prices = self.prices.read();
        json!({
            "source": if prices.source.is_empty() { "empty" } else { &prices.source },
            "models": prices.model_count(),
            "loadedAt": prices.loaded_at,
            "error": prices.error,
        })
    }

    pub fn catalog_search(
        &self,
        model_type: Option<&str>,
        provider: Option<&str>,
        query: Option<&str>,
        reasoning: bool,
        min_context: Option<u64>,
        limit: Option<usize>,
    ) -> Value {
        let catalog = self.catalog.read();
        serde_json::to_value(catalog.search(model_type, provider, query, reasoning, min_context, limit))
            .unwrap_or(Value::Null)
    }

    pub fn catalog_status(&self) -> Value {
        self.catalog.read().status()
    }

    pub fn model_capabilities(&self, provider: &str, model: &str) -> Value {
        self.catalog.read().capabilities(provider, model)
    }
}

fn build_registry(access: AccessLevel) -> ToolRegistry {
    let mut registry = ToolRegistry::new(access);
    for tool in builtin_tools() {
        registry.register(tool);
    }
    registry
}

fn json_text(args: &HashMap<String, Value>) -> String {
    serde_json::to_string(args).unwrap_or_else(|_| "{}".to_string())
}

fn truncate_label(value: &str) -> String {
    value.chars().take(80).collect()
}

#[allow(dead_code)]
fn unused(_: &WorkerSession, _: WorkerSnapshot) {}

pub fn usage_record(
    session_id: &str,
    provider: &str,
    model: &str,
    tokens_in: u64,
    tokens_out: u64,
    cost: f64,
) -> UsageRecord {
    UsageRecord {
        id: None,
        request_id: None,
        session_id: session_id.to_string(),
        worker_id: None,
        task_id: None,
        role: AgentRole::Worker,
        provider: provider.to_string(),
        model: model.to_string(),
        requested_model: None,
        reasoning_effort: None,
        stream: false,
        stop_reason: None,
        endpoint: None,
        tokens_in,
        tokens_out,
        cache_hits: 0,
        cache_write_tokens: 0,
        cost: CostBreakdownRecord {
            input: 0.0,
            output: 0.0,
            cache_read: 0.0,
            cache_write: 0.0,
            total: cost,
            actual: cost,
        },
        price_multiplier: 1.0,
        priced: true,
        duration_ms: 0,
        tool_calls: 0,
        retries: 0,
        error_category: None,
        timestamp: now_ms(),
    }
}
