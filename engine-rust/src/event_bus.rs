use crate::types::{now_ms, new_id, Trigger, Thread, WorkerSession};
use futures::future::BoxFuture;
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type TriggerHandler = Arc<dyn Fn(Trigger) -> BoxFuture<'static, ()> + Send + Sync>;

#[derive(Clone)]
pub struct EventBus {
    handlers: Arc<RwLock<HashMap<String, Vec<TriggerHandler>>>>,
    threads: Arc<RwLock<HashMap<String, Thread>>>,
    workers: Arc<RwLock<HashMap<String, WorkerSession>>>,
    global_handler: Arc<RwLock<Option<TriggerHandler>>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            handlers: Arc::new(RwLock::new(HashMap::new())),
            threads: Arc::new(RwLock::new(HashMap::new())),
            workers: Arc::new(RwLock::new(HashMap::new())),
            global_handler: Arc::new(RwLock::new(None)),
        }
    }

    pub fn on(&self, worker_id: &str, handler: TriggerHandler) {
        self.handlers
            .write()
            .entry(worker_id.to_string())
            .or_default()
            .push(handler);
    }

    pub fn off(&self, worker_id: &str) {
        self.handlers.write().remove(worker_id);
    }

    pub fn on_global(&self, handler: TriggerHandler) {
        *self.global_handler.write() = Some(handler);
    }

    pub fn off_global(&self) {
        *self.global_handler.write() = None;
    }

    pub fn create_thread(&self, label: &str) -> Thread {
        let thread = Thread {
            id: new_id(),
            label: label.to_string(),
            triggers: Vec::new(),
            subscribers: Vec::new(),
            active: true,
        };
        self.threads.write().insert(thread.id.clone(), thread.clone());
        thread
    }

    pub fn subscribe(&self, thread_id: &str, worker_id: &str) {
        if let Some(thread) = self.threads.write().get_mut(thread_id) {
            if !thread.subscribers.iter().any(|s| s == worker_id) {
                thread.subscribers.push(worker_id.to_string());
            }
        }
    }

    pub fn unsubscribe(&self, thread_id: &str, worker_id: &str) {
        if let Some(thread) = self.threads.write().get_mut(thread_id) {
            thread.subscribers.retain(|s| s != worker_id);
        }
    }

    pub fn register_worker(&self, session: WorkerSession) {
        self.workers.write().insert(session.id.clone(), session);
    }

    pub fn unregister_worker(&self, worker_id: &str) {
        self.workers.write().remove(worker_id);
    }

    pub async fn emit(&self, trigger: Trigger) {
        if let Some(thread) = self.threads.write().get_mut(&trigger.thread_id) {
            thread.triggers.push(trigger.clone());
        }

        let thread = self.threads.read().get(&trigger.thread_id).cloned();
        let worker_ids = self.workers.read().keys().cloned().collect::<HashSet<_>>();

        let mut subscriber_set = Vec::new();
        if let Some(thread) = thread {
            for sub in thread.subscribers {
                if worker_ids.contains(&sub) {
                    subscriber_set.push(sub);
                }
            }
        }

        if !subscriber_set.is_empty() {
            let mut handles = Vec::new();
            for wid in subscriber_set {
                let handlers = self.handlers.read().get(&wid).cloned().unwrap_or_default();
                for handler in handlers {
                    let trigger = trigger.clone();
                    handles.push(tokio::spawn(async move {
                        handler(trigger).await;
                    }));
                }
            }
            for handle in handles {
                let _ = handle.await;
            }
            return;
        }

        let global = self.global_handler.read().clone();
        if let Some(handler) = global {
            handler(trigger).await;
        }
    }

    pub fn get_thread(&self, thread_id: &str) -> Option<Thread> {
        self.threads.read().get(thread_id).cloned()
    }

    pub fn list_threads(&self) -> Vec<Thread> {
        self.threads.read().values().cloned().collect()
    }

    pub fn get_worker(&self, worker_id: &str) -> Option<WorkerSession> {
        self.workers.read().get(worker_id).cloned()
    }

    pub fn list_workers(&self) -> Vec<WorkerSession> {
        self.workers.read().values().cloned().collect()
    }

    pub fn update_worker<F>(&self, worker_id: &str, f: F)
    where
        F: FnOnce(&mut WorkerSession),
    {
        if let Some(mut session) = self.workers.write().get_mut(worker_id) {
            f(&mut session);
            session.updated_at = now_ms();
        }
    }
}
