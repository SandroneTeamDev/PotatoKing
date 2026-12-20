use crate::types::{now_ms, AgentFlowNode, CostBreakdownRecord, SessionState, TaskRecord, UsageRecord};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Entry {
    Flow(AgentFlowNode),
    Task(TaskRecord),
    Usage(UsageRecord),
    Cost(CostBreakdownRecord),
    Session(SessionState),
    Tool { session_id: String, tool: String, ok: bool, duration_ms: u64, at: i64 },
    Marker { at: i64 },
}

struct Inner {
    flows: Vec<AgentFlowNode>,
    tasks: Vec<TaskRecord>,
    usage: Vec<UsageRecord>,
    costs: Vec<CostBreakdownRecord>,
    sessions: HashMap<String, SessionState>,
    tools: Vec<(String, bool, u64, i64)>,
    sequence: u64,
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<RwLock<Inner>>,
    path: Option<PathBuf>,
}

impl Store {
    fn empty() -> Inner {
        Inner {
            flows: Vec::new(),
            tasks: Vec::new(),
            usage: Vec::new(),
            costs: Vec::new(),
            sessions: HashMap::new(),
            tools: Vec::new(),
            sequence: 0,
        }
    }

    pub fn memory() -> Self {
        Self { inner: Arc::new(RwLock::new(Self::empty())), path: None }
    }

    pub fn open(dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("journal.jsonl");
        let store = Self {
            inner: Arc::new(RwLock::new(Self::empty())),
            path: Some(path.clone()),
        };
        if path.exists() {
            let file = fs::File::open(&path)?;
            for line in BufReader::new(file).lines() {
                let line = match line {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(entry) = serde_json::from_str::<Entry>(&line) {
                    store.apply(entry);
                }
            }
        }
        Ok(store)
    }

    fn apply(&self, entry: Entry) {
        let mut inner = self.inner.write();
        inner.sequence += 1;
        match entry {
            Entry::Flow(node) => inner.flows.push(node),
            Entry::Task(task) => {
                if let Some(existing) = inner.tasks.iter_mut().find(|t| t.id == task.id) {
                    *existing = task;
                } else {
                    inner.tasks.push(task);
                }
            }
            Entry::Usage(record) => inner.usage.push(record),
            Entry::Cost(record) => inner.costs.push(record),
            Entry::Session(session) => {
                inner.sessions.insert(session.id.clone(), session);
            }
            Entry::Tool { session_id: _, tool, ok, duration_ms, at } => {
                inner.tools.push((tool, ok, duration_ms, at));
            }
            Entry::Marker { at } => {
                inner.usage.retain(|record| record.timestamp >= at);
                inner.tools.retain(|entry| entry.3 >= at);
            }
        }
    }

    fn persist(&self, entry: &Entry) {
        let Some(path) = &self.path else { return };
        let Ok(line) = serde_json::to_string(entry) else { return };
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(line.as_bytes());
            let _ = file.write_all(b"\n");
            let _ = file.flush();
        }
    }

    pub fn append(&self, entry: Entry) {
        self.persist(&entry);
        self.apply(entry);
    }

    pub fn flow(&self, node: AgentFlowNode) {
        self.append(Entry::Flow(node));
    }

    pub fn task(&self, task: TaskRecord) {
        self.append(Entry::Task(task));
    }

    pub fn usage(&self, record: UsageRecord) {
        self.append(Entry::Usage(record));
    }

    pub fn session(&self, state: SessionState) {
        self.append(Entry::Session(state));
    }

    pub fn tool_usage(&self, session_id: &str, tool: &str, ok: bool, duration_ms: u64) {
        self.append(Entry::Tool {
            session_id: session_id.to_string(),
            tool: tool.to_string(),
            ok,
            duration_ms,
            at: now_ms(),
        });
    }

    pub fn tool_usage_entries(&self) -> Vec<(String, bool, u64, i64)> {
        self.inner.read().tools.clone()
    }

    pub fn flows(&self) -> Vec<AgentFlowNode> {
        self.inner.read().flows.clone()
    }

    pub fn tasks(&self) -> Vec<TaskRecord> {
        let mut tasks = self.inner.read().tasks.clone();
        tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        tasks
    }

    pub fn usage_records(&self) -> Vec<UsageRecord> {
        self.inner.read().usage.clone()
    }

    pub fn sessions(&self) -> Vec<SessionState> {
        let mut list: Vec<_> = self.inner.read().sessions.values().cloned().collect();
        list.sort_by_key(|s| s.updated_at);
        list.reverse();
        list
    }

    pub fn session_by_id(&self, id: &str) -> Option<SessionState> {
        self.inner.read().sessions.get(id).cloned()
    }

    pub fn update_task<F>(&self, task_id: &str, f: F)
    where
        F: FnOnce(&mut TaskRecord),
    {
        let snapshot = {
            let mut inner = self.inner.write();
            if let Some(task) = inner.tasks.iter_mut().find(|t| t.id == task_id) {
                f(task);
                Some(task.clone())
            } else {
                None
            }
        };
        if let Some(task) = snapshot {
            self.persist(&Entry::Task(task));
        }
    }

    pub fn cleanup_usage(&self, keep_days: i64) -> usize {
        let cutoff = now_ms() - keep_days.max(0) * 86_400_000;
        let before = self.inner.read().usage.len();
        self.append(Entry::Marker { at: cutoff });
        before - self.inner.read().usage.len()
    }

    pub fn sequence(&self) -> u64 {
        self.inner.read().sequence
    }
}
