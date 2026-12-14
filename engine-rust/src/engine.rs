use crate::event_bus::EventBus;
use crate::store::Store;
use crate::types::{
    new_id, now_ms, AccessLevel, AgentFlowNode, AgentRole, CostBreakdownRecord, ErrorCategory,
    FlowNodeType, ProviderConfig, RouterSession, SessionState, TaskRecord, TaskStatus, Trigger,
    TriggerSource, UsageRecord, WatchdogState, WorkerSession, WorkerSnapshot, WorkerStatus,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Engine {
    pub bus: EventBus,
    pub store: Store,
    started_at: i64,
    providers: Mutex<HashMap<String, ProviderConfig>>,
    router: Mutex<RouterSession>,
    watchdog: Mutex<WatchdogState>,
    workers: Mutex<HashMap<String, WorkerSession>>,
    stopping: Mutex<bool>,
}

impl Engine {
    pub fn new(store: Store) -> Arc<Self> {
        let now = now_ms();
        Arc::new(Self {
            bus: EventBus::new(),
            store,
            started_at: now,
            providers: Mutex::new(HashMap::new()),
            router: Mutex::new(RouterSession {
                id: new_id(),
                model_id: String::new(),
                active_workers: Vec::new(),
                pending_triggers: Vec::new(),
                created_at: now,
                updated_at: now,
            }),
            watchdog: Mutex::new(WatchdogState {
                interval_ms: 30_000,
                last_heartbeat: now,
                alerts: Vec::new(),
                healthy: true,
            }),
            workers: Mutex::new(HashMap::new()),
            stopping: Mutex::new(false),
        })
    }

    pub fn model_configured(&self) -> bool {
        !self.providers.lock().is_empty()
    }

    pub fn uptime_ms(&self) -> i64 {
        now_ms() - self.started_at
    }

    pub fn stopping(&self) -> bool {
        *self.stopping.lock()
    }

    pub fn request_stop(&self) {
        *self.stopping.lock() = true;
    }

    pub fn heartbeat(&self) {
        let mut watchdog = self.watchdog.lock();
        watchdog.last_heartbeat = now_ms();
        let stalled = self
            .workers
            .lock()
            .values()
            .filter(|w| w.status == WorkerStatus::Running)
            .map(|w| w.id.clone())
            .collect::<Vec<_>>();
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

    pub fn submit(&self, text: &str) -> Value {
        let now = now_ms();
        let task = TaskRecord {
            id: new_id(),
            title: text.lines().next().unwrap_or(text).chars().take(120).collect(),
            status: TaskStatus::Assigned,
            assigned_worker: None,
            created_at: now,
            updated_at: now,
            result: None,
        };
        self.store.task(task.clone());

        let thread = self.bus.create_thread(&task.title);
        let thread_id = thread.id.clone();
        let worker = WorkerSession::new(
            new_id(),
            AgentRole::Worker,
            String::new(),
            AccessLevel::WorkspaceWrite,
            format!("./worktrees/{}", task.id),
            format!("./memory/{}.md", task.id),
        );
        let worker_id = worker.id.clone();
        self.bus.register_worker(worker.clone());
        self.bus.subscribe(&thread_id, &worker_id);
        self.workers.lock().insert(worker_id.clone(), worker);

        {
            let mut router = self.router.lock();
            router.active_workers.push(worker_id.clone());
            router.pending_triggers.retain(|id| id != &task.id);
            router.updated_at = now;
        }

        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::Trigger,
            label: task.title.clone(),
            data: HashMap::from([("source".to_string(), json!("user"))]),
            children: None,
            timestamp: now,
        });
        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::RouterDecision,
            label: format!("dispatch -> {worker_id}"),
            data: HashMap::from([("thread".to_string(), json!(thread_id))]),
            children: None,
            timestamp: now,
        });
        self.store.flow(AgentFlowNode {
            id: new_id(),
            node_type: FlowNodeType::WorkerStart,
            label: worker_id.clone(),
            data: HashMap::new(),
            children: None,
            timestamp: now,
        });

        self.store.session(SessionState {
            id: worker_id.clone(),
            role: AgentRole::Worker,
            model_id: String::new(),
            context: vec![json!({ "role": "user", "content": text })],
            tool_calls: Vec::new(),
            task: Some(task.clone()),
            subscriptions: vec![thread_id.clone()],
            created_at: now,
            updated_at: now,
        });

        let trigger = Trigger {
            id: new_id(),
            source: TriggerSource::UserInput,
            thread_id: thread_id.clone(),
            payload: json!({ "text": text }),
            timestamp: now,
            meta: HashMap::new(),
        };
        let bus = self.bus.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    bus.emit(trigger).await;
                });
            }
            Err(_) => {
                futures::executor::block_on(bus.emit(trigger));
            }
        }

        json!({ "taskId": task.id, "workerId": worker_id, "threadId": thread_id })
    }

    pub fn cancel(&self, worker_id: &str) -> Value {
        let mut workers = self.workers.lock();
        match workers.get_mut(worker_id) {
            Some(worker) => {
                worker.status = WorkerStatus::Cancelled;
                worker.updated_at = now_ms();
                self.bus.update_worker(worker_id, |session| {
                    session.status = WorkerStatus::Cancelled;
                });
                self.store.flow(AgentFlowNode {
                    id: new_id(),
                    node_type: FlowNodeType::Error,
                    label: format!("cancelled {worker_id}"),
                    data: HashMap::new(),
                    children: None,
                    timestamp: now_ms(),
                });
                json!({ "cancelled": true, "workerId": worker_id })
            }
            None => json!({ "cancelled": false, "workerId": worker_id }),
        }
    }

    pub fn ask_watchdog(&self, question: &str) -> Value {
        let state = self.watchdog_state();
        let stuck: Vec<String> = self
            .workers
            .lock()
            .values()
            .filter(|w| w.status == WorkerStatus::Running)
            .map(|w| w.id.clone())
            .collect();
        let answer = if stuck.is_empty() {
            format!("没有发现停滞的 Worker。问题：{question}")
        } else {
            format!("{} 个 Worker 仍在运行：{}", stuck.len(), stuck.join(", "))
        };
        json!({ "answer": answer, "healthy": state.healthy, "alerts": state.alerts })
    }

    pub fn provider_list(&self) -> Vec<Value> {
        self.providers
            .lock()
            .values()
            .map(|p| {
                json!({
                    "id": p.id,
                    "kind": p.kind.as_str(),
                    "baseUrl": p.base_url,
                    "models": p.models,
                })
            })
            .collect()
    }

    pub fn register_provider(&self, config: ProviderConfig) -> Value {
        let id = config.id.clone();
        let models = config.models.clone();
        self.providers.lock().insert(id.clone(), config);
        json!({ "registered": true, "id": id, "models": models })
    }

    pub fn probe_models(&self) -> Value {
        json!({ "healthy": self.model_configured(), "configured": self.model_configured() })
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

    pub fn snapshot(&self) -> Value {
        let workers: Vec<WorkerSnapshot> = self
            .workers
            .lock()
            .values()
            .map(|w| WorkerSnapshot {
                id: w.id.clone(),
                status: w.status,
                tool_calls: 0,
            })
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
}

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
        error_category: None::<ErrorCategory>,
        timestamp: now_ms(),
    }
}
