use crate::client::{self, Connection};
use crate::host;
use crate::model::{
    CatalogHit, ChatMessage, MessageAuthor, Snapshot, Tab, ToolBucket, UsageSummary,
};
use crate::text::{
    error_label, format_cost, format_count, format_duration, format_percent, format_relative_for,
    now_ms, short_id, status, tr, Language,
};
use crate::theme::{SurfaceEffect, ThemeMode};
use crate::{
    AppData, BarItem, CatalogItem, ChatItem, ChoiceItem, CompositionItem, ErrorRow, FlowItem,
    HeatItem, KeyValueItem, Labels, Logic, MainWindow, MaterialConfig, MetricItem, ModelRow,
    ProviderItem, RoleRow, SessionRow, TaskItem, ToolRow,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

pub const VERSION: &str = "v0.0.1-rc1-alpha3";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDraft {
    pub id: String,
    pub kind: String,
    pub base_url: String,
    pub api_key: String,
    pub models: String,
    pub headers: String,
    pub body: String,
}

impl Default for ProviderDraft {
    fn default() -> Self {
        Self {
            id: "openai".to_string(),
            kind: "openai".to_string(),
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            api_key: String::new(),
            models: String::new(),
            headers: "{}".to_string(),
            body: "{}".to_string(),
        }
    }
}

impl ProviderDraft {
    pub fn model_list(&self) -> Vec<String> {
        self.models
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn headers_value(&self) -> Value {
        serde_json::from_str(&self.headers).unwrap_or_else(|_| json!({}))
    }

    pub fn body_value(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| json!({}))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedState {
    pub language: Language,
    pub theme: ThemeMode,
    pub effect: SurfaceEffect,
    pub font_scale: f32,
    pub auto_refresh: bool,
    pub messages: Vec<ChatMessage>,
    pub providers: Vec<ProviderDraft>,
    pub usage_range: String,
    pub granularity: String,
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            language: Language::Chinese,
            theme: ThemeMode::System,
            effect: SurfaceEffect::Off,
            font_scale: 1.0,
            auto_refresh: true,
            messages: Vec::new(),
            providers: Vec::new(),
            usage_range: "7d".to_string(),
            granularity: "day".to_string(),
        }
    }
}

pub enum Reply {
    Connected(Result<Connection, String>),
    Snapshot(Result<Snapshot, String>),
    Submitted(Result<Value, String>),
    Cancelled(Result<Value, String>),
    Usage(
        String,
        String,
        Result<(UsageSummary, Vec<ToolBucket>), String>,
    ),
    Watchdog(Result<Value, String>),
    Register(Result<Value, String>),
    Probe(Result<Value, String>),
    Catalog(Result<Vec<CatalogHit>, String>),
    Capabilities(Result<Value, String>),
    Metadata(Result<(Value, Value), String>),
    Exported(Result<(String, String), String>),
    Cleanup(Result<Value, String>),
    Session(Result<Value, String>),
    Memory(Result<Value, String>),
}

pub struct App {
    pub data_dir: PathBuf,
    pub connection: Option<Connection>,
    pub snapshot: Snapshot,
    pub tab: Tab,
    pub saved: SavedState,
    pub messages: Vec<ChatMessage>,
    pub busy: bool,
    pub status: String,
    pub refreshing: bool,
    pub last_refresh: Instant,
    pub announced: HashSet<String>,
    pub expanded: HashSet<String>,
    pub watchdog_question: String,
    pub watchdog_answer: String,
    pub watchdog_busy: bool,
    pub provider: ProviderDraft,
    pub provider_busy: bool,
    pub provider_notice: String,
    pub usage: Option<UsageSummary>,
    pub usage_tools: Vec<ToolBucket>,
    pub usage_loading: bool,
    pub usage_error: String,
    pub session_filter: String,
    pub session_detail: Value,
    pub export_notice: String,
    pub prices: Value,
    pub catalog_status: Value,
    pub catalog_query: String,
    pub catalog_reasoning: bool,
    pub catalog_hits: Vec<CatalogHit>,
    pub catalog_busy: bool,
    pub capabilities: Value,
    pub flow_filter: String,
    pub flow_kind: String,
    pub memory_path: String,
    pub memory_content: String,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    dirty: bool,
    pub ui_dirty: bool,
    snapshot_sig: Vec<u8>,
    labels_language: Option<Language>,
    last_save: Instant,
}

impl App {
    pub fn new(data_dir: PathBuf) -> Self {
        let mut app = Self::offline(data_dir);
        app.connect();
        app
    }

    pub fn offline(data_dir: PathBuf) -> Self {
        let saved = load_saved(&data_dir);
        let messages = saved.messages.clone();
        let (sender, receiver) = channel();
        let mut app = Self {
            data_dir,
            connection: None,
            snapshot: Snapshot::default(),
            tab: Tab::Chat,
            messages,
            busy: false,
            status: "正在启动本地引擎".to_string(),
            refreshing: false,
            last_refresh: Instant::now() - Duration::from_secs(10),
            announced: HashSet::new(),
            expanded: HashSet::new(),
            watchdog_question: String::new(),
            watchdog_answer: String::new(),
            watchdog_busy: false,
            provider: ProviderDraft::default(),
            provider_busy: false,
            provider_notice: String::new(),
            usage: None,
            usage_tools: Vec::new(),
            usage_loading: false,
            usage_error: String::new(),
            session_filter: String::new(),
            session_detail: Value::Null,
            export_notice: String::new(),
            prices: Value::Null,
            catalog_status: Value::Null,
            catalog_query: String::new(),
            catalog_reasoning: false,
            catalog_hits: Vec::new(),
            catalog_busy: false,
            capabilities: Value::Null,
            flow_filter: String::new(),
            flow_kind: String::new(),
            memory_path: String::new(),
            memory_content: String::new(),
            sender,
            receiver,
            dirty: false,
            ui_dirty: true,
            snapshot_sig: Vec::new(),
            labels_language: None,
            last_save: Instant::now(),
            saved,
        };
        app.saved.font_scale = app.saved.font_scale.clamp(0.8, 1.5);
        app.announced.extend(
            app.messages
                .iter()
                .filter_map(|message| message.id.strip_prefix("task-").map(str::to_string)),
        );
        app
    }

    fn connect(&mut self) {
        let dir = self.data_dir.clone();
        let sender = self.sender.clone();
        let providers = self.saved.providers.clone();
        std::thread::spawn(move || {
            let result = host::ensure(&dir).map(|connection| {
                for provider in providers {
                    let _ = client::register_provider(
                        &connection,
                        &provider.id,
                        &provider.kind,
                        &provider.base_url,
                        &provider.api_key,
                        &provider.model_list(),
                        &provider.headers_value(),
                        &provider.body_value(),
                    );
                }
                connection
            });
            let _ = sender.send(Reply::Connected(result));
        });
    }

    fn spawn<F>(&self, action: F)
    where
        F: FnOnce(&Connection, &Sender<Reply>) + Send + 'static,
    {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        let sender = self.sender.clone();
        std::thread::spawn(move || action(&connection, &sender));
    }

    pub fn refresh(&mut self) {
        if self.connection.is_none() || self.refreshing {
            return;
        }
        self.refreshing = true;
        self.last_refresh = Instant::now();
        self.spawn(|connection, sender| {
            let _ = sender.send(Reply::Snapshot(client::snapshot(connection)));
        });
    }

    pub fn load_usage(&mut self) {
        if self.connection.is_none() || self.usage_loading {
            return;
        }
        self.usage_loading = true;
        self.usage_error.clear();
        let range = self.saved.usage_range.clone();
        let granularity = self.saved.granularity.clone();
        self.spawn(move |connection, sender| {
            let result =
                client::usage_summary(connection, &range, &granularity).and_then(|summary| {
                    client::usage_tools(connection, &range).map(|tools| (summary, tools))
                });
            let _ = sender.send(Reply::Usage(range, granularity, result));
        });
    }

    pub fn load_metadata(&mut self) {
        self.spawn(|connection, sender| {
            let result = client::price_status(connection).and_then(|prices| {
                client::catalog_status(connection).map(|catalog| (prices, catalog))
            });
            let _ = sender.send(Reply::Metadata(result));
        });
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        match tab {
            Tab::Usage => self.load_usage(),
            Tab::Settings => self.load_metadata(),
            _ => {}
        }
    }

    pub fn send(&mut self, text: String) -> bool {
        let text = text.trim().to_string();
        if text.is_empty() || self.busy || self.connection.is_none() {
            return false;
        }
        self.busy = true;
        let id = format!("user-{}", now_ms());
        self.messages.push(ChatMessage {
            id,
            author: MessageAuthor::User,
            text: text.clone(),
            status: String::new(),
            detail: String::new(),
            timestamp: now_ms(),
        });
        self.mark_dirty();
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Submitted(client::submit(connection, &text)));
        });
        true
    }

    pub fn cancel(&mut self, worker_id: String) {
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Cancelled(client::cancel(connection, &worker_id)));
        });
    }

    pub fn ask_watchdog(&mut self) {
        let question = self.watchdog_question.trim().to_string();
        if question.is_empty() || self.watchdog_busy || self.connection.is_none() {
            return;
        }
        self.watchdog_busy = true;
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Watchdog(client::ask_watchdog(connection, &question)));
        });
    }

    pub fn register(&mut self) {
        if self.provider_busy || self.connection.is_none() {
            return;
        }
        self.provider.id = self.provider.id.trim().to_string();
        self.provider.base_url = self.provider.base_url.trim().to_string();
        let valid = !self.provider.id.is_empty()
            && !self.provider.base_url.is_empty()
            && !self.provider.model_list().is_empty()
            && [&self.provider.headers, &self.provider.body]
                .iter()
                .all(|text| {
                    serde_json::from_str::<Value>(text).is_ok_and(|value| value.is_object())
                });
        if !valid {
            self.provider_notice = tr(
                self.saved.language,
                "请填写服务商、地址和模型；请求头与请求体必须是 JSON 对象。",
                "Enter a provider, URL and model. Headers and body must be JSON objects.",
            )
            .to_string();
            return;
        }
        self.provider_busy = true;
        self.provider_notice.clear();
        let provider = self.provider.clone();
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Register(client::register_provider(
                connection,
                &provider.id,
                &provider.kind,
                &provider.base_url,
                &provider.api_key,
                &provider.model_list(),
                &provider.headers_value(),
                &provider.body_value(),
            )));
        });
    }

    pub fn probe(&mut self) {
        if self.provider_busy || self.connection.is_none() {
            return;
        }
        self.provider_busy = true;
        self.spawn(|connection, sender| {
            let _ = sender.send(Reply::Probe(client::probe(connection)));
        });
    }

    pub fn search_catalog(&mut self) {
        if self.catalog_busy || self.connection.is_none() {
            return;
        }
        self.catalog_busy = true;
        let query = self.catalog_query.clone();
        let reasoning = self.catalog_reasoning;
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Catalog(client::catalog_search(
                connection, &query, None, reasoning, 100,
            )));
        });
    }

    pub fn inspect_model(&mut self, provider: String, model: String) {
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Capabilities(client::model_capabilities(
                connection, &provider, &model,
            )));
        });
    }

    pub fn export_usage(&mut self, format: String) {
        let range = self.saved.usage_range.clone();
        let dir = self.data_dir.join("exports");
        self.spawn(move |connection, sender| {
            let result = client::usage_export(connection, &range, &format).and_then(|value| {
                let content = value
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                let path = dir.join(format!("usage-{}-{}.{}", range, now_ms(), format));
                std::fs::write(&path, content).map_err(|error| error.to_string())?;
                Ok((path.to_string_lossy().to_string(), format))
            });
            let _ = sender.send(Reply::Exported(result));
        });
    }

    pub fn cleanup(&mut self, days: i64) {
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Cleanup(client::cleanup_usage(connection, days)));
        });
    }

    pub fn inspect_session(&mut self, id: String) {
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Session(client::session_get(connection, &id)));
        });
    }

    pub fn read_memory(&mut self) {
        let path = self.memory_path.trim().to_string();
        if path.is_empty() {
            return;
        }
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Memory(client::memory_read(connection, &path)));
        });
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.ui_dirty = true;
    }

    fn drain(&mut self) {
        while let Ok(reply) = self.receiver.try_recv() {
            match reply {
                Reply::Connected(Ok(connection)) => {
                    self.connection = Some(connection);
                    self.status = "本地引擎已连接".to_string();
                    self.refresh();
                    self.load_usage();
                    self.load_metadata();
                    self.ui_dirty = true;
                }
                Reply::Connected(Err(error)) => {
                    self.status = error;
                    self.connection = None;
                    self.ui_dirty = true;
                }
                Reply::Snapshot(Ok(snapshot)) => {
                    self.refreshing = false;
                    let signature = snapshot_signature(&snapshot);
                    self.snapshot = snapshot;
                    self.status = self.snapshot.message.clone();
                    self.announce_finished_tasks();
                    if signature != self.snapshot_sig {
                        self.snapshot_sig = signature;
                        self.ui_dirty = true;
                    }
                }
                Reply::Snapshot(Err(error)) => {
                    self.refreshing = false;
                    self.snapshot.connected = false;
                    self.status = error;
                    self.ui_dirty = true;
                }
                Reply::Submitted(result) => {
                    self.busy = false;
                    match result {
                        Ok(value) => {
                            let state = value
                                .get("state")
                                .and_then(Value::as_str)
                                .unwrap_or("accepted")
                                .to_string();
                            let body = if state == "pending_configuration" {
                                tr(
                                    self.saved.language,
                                    "任务已记录为触发，路由正在等待模型就绪后再分派执行体。",
                                    "Task recorded as a Trigger. The Router is waiting for a model before dispatching a worker.",
                                )
                            } else {
                                tr(
                                    self.saved.language,
                                    "触发已进入路由队列。",
                                    "Trigger queued for the Router.",
                                )
                            };
                            self.messages.push(ChatMessage {
                                id: format!("engine-{}", now_ms()),
                                author: MessageAuthor::Engine,
                                text: body.to_string(),
                                status: state,
                                detail: serde_json::to_string_pretty(&value).unwrap_or_default(),
                                timestamp: now_ms(),
                            });
                            self.mark_dirty();
                        }
                        Err(error) => {
                            self.messages.push(ChatMessage {
                                id: format!("error-{}", now_ms()),
                                author: MessageAuthor::Engine,
                                text: format!("提交失败：{error}"),
                                status: "error".to_string(),
                                detail: String::new(),
                                timestamp: now_ms(),
                            });
                        }
                    }
                    self.mark_dirty();
                    self.refresh();
                }
                Reply::Usage(range, granularity, result) => {
                    self.usage_loading = false;
                    if range != self.saved.usage_range || granularity != self.saved.granularity {
                        self.load_usage();
                        continue;
                    }
                    match result {
                        Ok((summary, tools)) => {
                            self.usage = Some(summary);
                            self.usage_tools = tools;
                            self.usage_error.clear();
                        }
                        Err(error) => self.usage_error = error,
                    }
                    self.ui_dirty = true;
                }
                Reply::Cancelled(result) => {
                    if result.is_err() {
                        self.status = "取消请求失败".to_string();
                    }
                    self.refresh();
                }
                Reply::Watchdog(result) => {
                    self.watchdog_busy = false;
                    self.watchdog_answer = match result {
                        Ok(value) => value
                            .get("answer")
                            .and_then(Value::as_str)
                            .unwrap_or("看门狗没有返回回答")
                            .to_string(),
                        Err(error) => format!("看门狗无法连接：{error}"),
                    };
                }
                Reply::Register(result) => {
                    self.provider_busy = false;
                    match result {
                        Ok(_) => {
                            self.provider_notice = format!("服务商 {} 已注册。", self.provider.id);
                            let draft = self.provider.clone();
                            if let Some(existing) = self
                                .saved
                                .providers
                                .iter_mut()
                                .find(|entry| entry.id == draft.id)
                            {
                                *existing = draft;
                            } else {
                                self.saved.providers.push(draft);
                            }
                            self.mark_dirty();
                            self.ui_dirty = true;
                            self.refresh();
                        }
                        Err(error) => self.provider_notice = format!("操作失败：{error}"),
                    }
                }
                Reply::Probe(result) => {
                    self.provider_busy = false;
                    self.provider_notice = match result {
                        Ok(value) => {
                            if value
                                .get("healthy")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                "服务商响应正常。".to_string()
                            } else {
                                "服务商未响应。".to_string()
                            }
                        }
                        Err(error) => format!("探测失败：{error}"),
                    };
                    self.refresh();
                }
                Reply::Catalog(result) => {
                    self.catalog_busy = false;
                    match result {
                        Ok(hits) => self.catalog_hits = hits,
                        Err(error) => self.provider_notice = format!("目录查询失败：{error}"),
                    }
                    self.ui_dirty = true;
                }
                Reply::Capabilities(result) => {
                    self.capabilities = result.unwrap_or(Value::Null);
                    self.ui_dirty = true;
                }
                Reply::Metadata(result) => {
                    if let Ok((prices, catalog)) = result {
                        self.prices = prices;
                        self.catalog_status = catalog;
                        self.ui_dirty = true;
                    }
                }
                Reply::Exported(result) => {
                    self.export_notice = match result {
                        Ok((path, format)) => format!("已导出 {format}：{path}"),
                        Err(error) => format!("导出失败：{error}"),
                    };
                }
                Reply::Cleanup(result) => {
                    self.export_notice = match result {
                        Ok(value) => format!(
                            "已清理 {} 条用量记录",
                            value.get("deleted").and_then(Value::as_u64).unwrap_or(0)
                        ),
                        Err(error) => format!("清理失败：{error}"),
                    };
                    self.refresh();
                    self.load_usage();
                }
                Reply::Session(result) => {
                    self.session_detail = result.unwrap_or(Value::Null);
                    self.ui_dirty = true;
                }
                Reply::Memory(result) => {
                    self.memory_content = match result {
                        Ok(value) => value
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        Err(error) => error,
                    };
                }
            }
        }
    }

    fn announce_finished_tasks(&mut self) {
        let completed: Vec<_> = self
            .snapshot
            .tasks
            .iter()
            .filter(|task| {
                (task.status == "done" || task.status == "failed")
                    && !self.announced.contains(&task.id)
            })
            .cloned()
            .collect();
        for task in completed {
            self.announced.insert(task.id.clone());
            let result = task
                .result
                .as_ref()
                .and_then(|value| {
                    value
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| Some(value.to_string()))
                })
                .unwrap_or_default();
            self.messages.push(ChatMessage {
                id: format!("task-{}", task.id),
                author: MessageAuthor::Engine,
                text: if result.is_empty() {
                    format!(
                        "{}：{}",
                        status(self.saved.language, &task.status),
                        task.title
                    )
                } else {
                    result
                },
                status: task.status.clone(),
                detail: serde_json::to_string_pretty(&task).unwrap_or_default(),
                timestamp: now_ms(),
            });
            self.mark_dirty();
            self.ui_dirty = true;
        }
        if self.messages.len() > 300 {
            let excess = self.messages.len() - 300;
            self.messages.drain(..excess);
            self.ui_dirty = true;
        }
    }

    fn persist_if_needed(&mut self) {
        if self.dirty && self.last_save.elapsed() > Duration::from_millis(500) {
            self.saved.messages = self.messages.clone();
            save_saved(&self.data_dir, &self.saved);
            self.dirty = false;
            self.last_save = Instant::now();
        }
    }

    pub fn apply_initial(&mut self, ui: &MainWindow) {
        let data = ui.global::<AppData>();
        data.set_version(VERSION.into());
        data.set_data_dir(self.data_dir.to_string_lossy().into_owned().into());
        data.set_language(language_wire(self.saved.language).into());
        data.set_theme(self.saved.theme.wire().into());
        data.set_surface(self.saved.effect.wire().into());
        data.set_auto_refresh(self.saved.auto_refresh);
        data.set_font_scale(self.saved.font_scale);
        data.set_usage_range(self.saved.usage_range.clone().into());
        data.set_usage_granularity(self.saved.granularity.clone().into());
        ui.global::<MaterialConfig>()
            .set_font_scale(self.saved.font_scale);
        let material = ui.global::<MaterialConfig>();
        material.set_dark(self.resolve_dark(ui));
        material.set_translucent(self.saved.effect == SurfaceEffect::Translucent);
    }

    fn resolve_dark(&self, ui: &MainWindow) -> bool {
        match self.saved.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ui.get_system_dark(),
        }
    }

    pub fn sync(&mut self, ui: &MainWindow) {
        self.drain();
        if self.saved.auto_refresh && self.last_refresh.elapsed() > Duration::from_secs(2) {
            self.refresh();
        }
        let dark = self.resolve_dark(ui);
        if ui.global::<MaterialConfig>().get_dark() != dark {
            ui.global::<MaterialConfig>().set_dark(dark);
        }
        let translucent = self.saved.effect == SurfaceEffect::Translucent;
        if ui.global::<MaterialConfig>().get_translucent() != translucent {
            ui.global::<MaterialConfig>().set_translucent(translucent);
        }
        if (ui.global::<MaterialConfig>().get_font_scale() - self.saved.font_scale).abs() > 1e-4 {
            ui.global::<MaterialConfig>()
                .set_font_scale(self.saved.font_scale);
        }

        let data = ui.global::<AppData>();
        if self.labels_language != Some(self.saved.language) {
            data.set_labels(labels(self.saved.language));
            self.labels_language = Some(self.saved.language);
            self.ui_dirty = true;
        }
        data.set_current_tab(self.tab.index() as i32);
        data.set_connected(self.snapshot.connected);
        data.set_model_configured(self.snapshot.model_configured);
        data.set_worker_count(self.snapshot.workers.len() as i32);
        data.set_event_count(self.snapshot.flows.len() as i32);
        data.set_status_text(self.status.clone().into());
        data.set_uptime_text(format_duration(self.snapshot.uptime_ms).into());
        data.set_watchdog_healthy(self.snapshot.watchdog.healthy);
        data.set_watchdog_heartbeat(
            format_relative_for(
                self.saved.language,
                self.snapshot.watchdog.last_heartbeat,
                now_ms(),
            )
            .into(),
        );
        data.set_watchdog_answer(self.watchdog_answer.clone().into());
        data.set_watchdog_busy(self.watchdog_busy);
        data.set_busy(self.busy);
        data.set_provider_busy(self.provider_busy);
        data.set_provider_notice(self.provider_notice.clone().into());
        data.set_catalog_busy(self.catalog_busy);
        data.set_capabilities_text(pretty_or_empty(&self.capabilities).into());
        data.set_catalog_status_text(compact_or_empty(&self.catalog_status).into());
        data.set_prices_text(pretty_or_empty(&self.prices).into());
        data.set_usage_range(self.saved.usage_range.clone().into());
        data.set_usage_granularity(self.saved.granularity.clone().into());
        data.set_usage_loading(self.usage_loading);
        data.set_usage_loaded(self.usage.is_some());
        data.set_usage_empty(
            self.usage
                .as_ref()
                .map(UsageSummary::is_empty)
                .unwrap_or(true),
        );
        data.set_usage_error(self.usage_error.clone().into());
        data.set_export_notice(self.export_notice.clone().into());
        data.set_language(language_wire(self.saved.language).into());
        data.set_theme(self.saved.theme.wire().into());
        data.set_surface(self.saved.effect.wire().into());
        data.set_auto_refresh(self.saved.auto_refresh);
        if (data.get_font_scale() - self.saved.font_scale).abs() > 1e-4 {
            data.set_font_scale(self.saved.font_scale);
        }
        data.set_memory_content(self.memory_content.clone().into());

        if self.ui_dirty {
            self.rebuild(ui);
            self.ui_dirty = false;
        }
        self.persist_if_needed();
    }

    fn rebuild(&mut self, ui: &MainWindow) {
        let language = self.saved.language;
        let now = now_ms();
        let data = ui.global::<AppData>();

        let messages: Vec<ChatItem> = self
            .messages
            .iter()
            .map(|message| {
                let is_user = matches!(message.author, MessageAuthor::User);
                ChatItem {
                    id: message.id.clone().into(),
                    author: if is_user {
                        tr(language, "你", "You")
                    } else {
                        "PotatoKing"
                    }
                    .into(),
                    body: message.text.clone().into(),
                    status: if message.status.is_empty() {
                        SharedString::default()
                    } else {
                        status(language, &message.status).into()
                    },
                    detail: message.detail.clone().into(),
                    time: format_relative_for(language, message.timestamp, now).into(),
                    expanded: self.expanded.contains(&message.id),
                    is_user,
                }
            })
            .collect();
        data.set_messages(vec_model(messages));

        let mut kinds: Vec<String> = self
            .snapshot
            .flows
            .iter()
            .map(|flow| flow.kind.clone())
            .collect();
        kinds.sort();
        kinds.dedup();
        let mut kind_options = vec![ChoiceItem {
            value: SharedString::default(),
            label: tr(language, "全部类型", "All types").into(),
        }];
        kind_options.extend(kinds.iter().map(|kind| ChoiceItem {
            value: kind.as_str().into(),
            label: status(language, kind).into(),
        }));
        data.set_flow_kinds(vec_model(kind_options));

        let needle = self.flow_filter.to_lowercase();
        let flows: Vec<FlowItem> = self
            .snapshot
            .flows
            .iter()
            .rev()
            .filter(|flow| self.flow_kind.is_empty() || flow.kind == self.flow_kind)
            .filter(|flow| {
                needle.is_empty()
                    || flow.label.to_lowercase().contains(&needle)
                    || flow.data.to_string().to_lowercase().contains(&needle)
            })
            .map(|flow| FlowItem {
                id: flow.id.clone().into(),
                kind_label: status(language, &flow.kind).into(),
                label: flow.label.clone().into(),
                time: format_relative_for(language, flow.timestamp, now).into(),
                detail: format!(
                    "id: {}\ntimestamp: {}\n{}",
                    flow.id,
                    flow.timestamp,
                    pretty(&flow.data)
                )
                .into(),
                expanded: self.expanded.contains(&flow.id),
                tone: flow_tone(&flow.kind),
            })
            .collect();
        if !flows
            .iter()
            .any(|flow| flow.id == data.get_selected_flow_id())
        {
            data.set_selected_flow_id(SharedString::default());
        }
        data.set_flows(vec_model(flows));

        if let Some(summary) = self.usage.clone() {
            data.set_metrics(vec_model(usage_metrics(&summary, language)));
            let (bars, start, end) = usage_bars(&summary);
            let peak = summary
                .by_point
                .iter()
                .map(|point| {
                    point.bucket.tokens_in
                        + point.bucket.tokens_out
                        + point.bucket.cache_hits
                        + point.bucket.cache_write_tokens
                })
                .max()
                .unwrap_or(0);
            data.set_chart_peak(format_count(peak).into());
            data.set_chart_middle(format_count(peak / 2).into());
            data.set_bars(vec_model(bars));
            data.set_chart_start(start.into());
            data.set_chart_end(end.into());
            data.set_heat(vec_model(usage_heat(&summary, language)));
            data.set_composition(vec_model(usage_composition(&summary, language)));
            data.set_cost_rows(vec_model(usage_cost_rows(&summary, language)));
            data.set_model_rows(vec_model(usage_model_rows(&summary)));
            data.set_role_rows(vec_model(usage_role_rows(&summary, language)));
            data.set_error_rows(vec_model(usage_error_rows(&summary, language)));
            data.set_session_rows(vec_model(usage_session_rows(
                &summary,
                language,
                &self.session_filter,
                now,
            )));
        } else {
            data.set_metrics(vec_model(Vec::new()));
            data.set_bars(vec_model(Vec::new()));
            data.set_chart_peak(SharedString::default());
            data.set_chart_middle(SharedString::default());
            data.set_chart_start(SharedString::default());
            data.set_chart_end(SharedString::default());
            data.set_heat(vec_model(Vec::new()));
            data.set_composition(vec_model(Vec::new()));
            data.set_cost_rows(vec_model(Vec::new()));
            data.set_model_rows(vec_model(Vec::new()));
            data.set_role_rows(vec_model(Vec::new()));
            data.set_error_rows(vec_model(Vec::new()));
            data.set_session_rows(vec_model(Vec::new()));
        }
        data.set_tool_rows(vec_model(
            self.usage_tools
                .iter()
                .map(|tool| ToolRow {
                    tool: tool.tool.clone().into(),
                    calls: tool.calls.to_string().into(),
                    failures: tool.failures.to_string().into(),
                    avg: format!("{}ms", tool.avg_duration_ms).into(),
                })
                .collect(),
        ));

        data.set_providers(vec_model(
            self.snapshot
                .providers
                .iter()
                .map(|provider| ProviderItem {
                    id: provider.id.clone().into(),
                    kind: provider.kind.clone().into(),
                    base_url: provider.base_url.clone().into(),
                    model_count: format!(
                        "{} {}",
                        provider.models.len(),
                        tr(language, "个模型", "models")
                    )
                    .into(),
                    models: join_strings(&provider.models, ", ").into(),
                })
                .collect(),
        ));

        data.set_tasks(vec_model(
            self.snapshot
                .tasks
                .iter()
                .map(|task| TaskItem {
                    id: task.id.clone().into(),
                    short_id: short_id(&task.id, 16).into(),
                    title: task.title.clone().into(),
                    status: status(language, &task.status).into(),
                    result: task
                        .result
                        .as_ref()
                        .map(|value| pretty(value))
                        .unwrap_or_default()
                        .into(),
                    cancelable: task.status == "running" || task.status == "assigned",
                    worker: task
                        .assigned_worker
                        .clone()
                        .unwrap_or_else(|| task.id.clone())
                        .into(),
                })
                .collect(),
        ));

        data.set_alerts(vec_model(
            self.snapshot
                .watchdog
                .alerts
                .iter()
                .map(|alert| SharedString::from(alert.as_str()))
                .collect(),
        ));

        data.set_catalog(vec_model(
            self.catalog_hits
                .iter()
                .map(|hit| CatalogItem {
                    provider: hit.provider.clone().into(),
                    provider_name: hit.provider_name.clone().into(),
                    model: hit.model.id.clone().into(),
                    context: hit
                        .model
                        .context
                        .map(|context| format!("{} ctx", format_count(context)))
                        .unwrap_or_default()
                        .into(),
                    reasoning: hit.model.reasoning.unwrap_or(false),
                })
                .collect(),
        ));

        data.set_session_detail_text(if self.session_detail.is_null() {
            SharedString::default()
        } else {
            pretty(&self.session_detail).into()
        });
    }
}

fn vec_model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn language_wire(language: Language) -> &'static str {
    match language {
        Language::Chinese => "zh",
        Language::English => "en",
    }
}

fn flow_tone(kind: &str) -> i32 {
    match kind {
        "error" | "watchdog_alert" => 1,
        "tool_call" => 2,
        "worker_done" => 3,
        "router_decision" => 4,
        "worker_start" => 5,
        _ => 0,
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn pretty_or_empty(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        pretty(value)
    }
}

fn compact_or_empty(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
    }
}

fn snapshot_signature(snapshot: &Snapshot) -> Vec<u8> {
    serde_json::to_vec(&(
        snapshot.connected,
        snapshot.model_configured,
        &snapshot.flows,
        &snapshot.workers,
        &snapshot.tasks,
        &snapshot.providers,
        snapshot.watchdog.healthy,
        &snapshot.watchdog.alerts,
    ))
    .unwrap_or_default()
}

fn usage_metrics(summary: &UsageSummary, language: Language) -> Vec<MetricItem> {
    let bucket = &summary.totals.bucket;
    vec![
        MetricItem {
            title: tr(language, "Token", "Tokens").into(),
            value: format_count(bucket.tokens).into(),
            detail: format!(
                "{} {} / {} {}",
                format_count(bucket.tokens_in),
                tr(language, "输入", "in"),
                format_count(bucket.tokens_out),
                tr(language, "输出", "out")
            )
            .into(),
        },
        MetricItem {
            title: tr(language, "费用", "Cost").into(),
            value: format_cost(bucket.actual_cost).into(),
            detail: if summary.totals.priced {
                tr(language, "实收估算", "Billed estimate")
            } else {
                tr(language, "含未定价模型", "Includes unpriced models")
            }
            .into(),
        },
        MetricItem {
            title: tr(language, "调用", "Calls").into(),
            value: bucket.requests.to_string().into(),
            detail: tr(language, "模型调用", "Model calls").into(),
        },
        MetricItem {
            title: tr(language, "会话", "Sessions").into(),
            value: summary.sessions().to_string().into(),
            detail: tr(language, "有活动", "With activity").into(),
        },
        MetricItem {
            title: tr(language, "缓存命中率", "Cache hit rate").into(),
            value: format_percent(summary.cache_rate()).into(),
            detail: format!(
                "{} {}",
                format_count(summary.composition.cache_read),
                tr(language, "缓存 Token", "cached tokens")
            )
            .into(),
        },
        MetricItem {
            title: tr(language, "成功率", "Success rate").into(),
            value: format_percent(summary.success_rate()).into(),
            detail: format!("{} {}", bucket.failures, tr(language, "次失败", "failures")).into(),
        },
        MetricItem {
            title: tr(language, "平均延迟", "Average latency").into(),
            value: format!("{:.0}ms", summary.average_latency()).into(),
            detail: tr(language, "按调用加权", "Call weighted").into(),
        },
        MetricItem {
            title: tr(language, "单次 Token", "Tokens per call").into(),
            value: format!("{:.0}", summary.tokens_per_call()).into(),
            detail: tr(language, "每次调用", "Per call").into(),
        },
    ]
}

fn usage_bars(summary: &UsageSummary) -> (Vec<BarItem>, String, String) {
    let peak = summary
        .by_point
        .iter()
        .map(|point| {
            point.bucket.tokens_in
                + point.bucket.tokens_out
                + point.bucket.cache_hits
                + point.bucket.cache_write_tokens
        })
        .max()
        .unwrap_or(0)
        .max(1);
    let bars = summary
        .by_point
        .iter()
        .map(|point| BarItem {
            label: point.label.clone().into(),
            input: (point.bucket.tokens_in as f64 / peak as f64) as f32,
            output: (point.bucket.tokens_out as f64 / peak as f64) as f32,
            cache: ((point.bucket.cache_hits + point.bucket.cache_write_tokens) as f64
                / peak as f64) as f32,
        })
        .collect();
    let start = summary
        .by_point
        .first()
        .map(|point| point.label.clone())
        .unwrap_or_default();
    let end = summary
        .by_point
        .last()
        .map(|point| point.label.clone())
        .unwrap_or_default();
    (bars, start, end)
}

fn usage_heat(summary: &UsageSummary, _language: Language) -> Vec<HeatItem> {
    let peak = summary
        .heatmap
        .iter()
        .map(|cell| cell.requests)
        .max()
        .unwrap_or(0)
        .max(1);
    summary
        .heatmap
        .iter()
        .map(|cell| {
            let level = if cell.requests == 0 {
                0
            } else {
                1 + ((cell.requests as f64 / peak as f64) * 3.999) as i32
            };
            HeatItem {
                level,
                tip: format!(
                    "{} · {} · {}",
                    cell.date,
                    format_count(cell.requests),
                    format_cost(cell.cost)
                )
                .into(),
            }
        })
        .collect()
}

fn usage_composition(summary: &UsageSummary, language: Language) -> Vec<CompositionItem> {
    let parts = [
        (tr(language, "输入", "Input"), summary.composition.input, 0),
        (
            tr(language, "输出", "Output"),
            summary.composition.output,
            1,
        ),
        (
            tr(language, "缓存读", "Cache read"),
            summary.composition.cache_read,
            2,
        ),
        (
            tr(language, "缓存写", "Cache write"),
            summary.composition.cache_write,
            3,
        ),
    ];
    let total = parts.iter().map(|part| part.1).sum::<u64>().max(1);
    let mut offset = 0.0f32;
    parts
        .iter()
        .map(|(label, value, tone)| {
            let share = (*value as f64 / total as f64) as f32;
            let item = CompositionItem {
                label: (*label).into(),
                share,
                offset,
                amount: format_count(*value).into(),
                share_text: format_percent(share as f64).into(),
                tone: *tone,
            };
            offset += share;
            item
        })
        .collect()
}

fn usage_cost_rows(summary: &UsageSummary, language: Language) -> Vec<KeyValueItem> {
    let row = |key: &str, value: String| KeyValueItem {
        key: key.into(),
        value: value.into(),
    };
    vec![
        row(
            tr(language, "提示", "Prompt"),
            format_cost(summary.cost_breakdown.input),
        ),
        row(
            tr(language, "补全", "Completion"),
            format_cost(summary.cost_breakdown.output),
        ),
        row(
            tr(language, "缓存读", "Cache read"),
            format_cost(summary.cost_breakdown.cache_read),
        ),
        row(
            tr(language, "缓存写", "Cache write"),
            format_cost(summary.cost_breakdown.cache_write),
        ),
        row(
            tr(language, "标准价", "Standard"),
            format_cost(summary.totals.bucket.cost),
        ),
        row(
            tr(language, "实收", "Billed"),
            format_cost(summary.totals.bucket.actual_cost),
        ),
    ]
}

fn usage_model_rows(summary: &UsageSummary) -> Vec<ModelRow> {
    let total = summary.totals.bucket.tokens.max(1);
    summary
        .by_model
        .iter()
        .map(|entry| ModelRow {
            model: entry.model.clone().into(),
            provider: entry.provider.clone().into(),
            calls: entry.bucket.requests.to_string().into(),
            tokens: format_count(entry.bucket.tokens).into(),
            share: (entry.bucket.tokens as f64 / total as f64) as f32,
            cost: format_cost(entry.bucket.actual_cost).into(),
        })
        .collect()
}

fn usage_role_rows(summary: &UsageSummary, language: Language) -> Vec<RoleRow> {
    let total = summary.totals.bucket.tokens.max(1);
    summary
        .by_role
        .iter()
        .map(|entry| RoleRow {
            role: status(language, &entry.label).into(),
            tokens: format_count(entry.bucket.tokens).into(),
            share: (entry.bucket.tokens as f64 / total as f64) as f32,
            cost: format_cost(entry.bucket.actual_cost).into(),
        })
        .collect()
}

fn usage_error_rows(summary: &UsageSummary, language: Language) -> Vec<ErrorRow> {
    summary
        .by_error
        .iter()
        .map(|entry| ErrorRow {
            category: error_label(language, &entry.category).into(),
            requests: entry.requests.to_string().into(),
        })
        .collect()
}

fn join_strings(values: &[String], separator: &str) -> String {
    let mut joined = String::new();
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            joined.push_str(separator);
        }
        joined.push_str(value);
    }
    joined
}

fn usage_session_rows(
    summary: &UsageSummary,
    language: Language,
    filter: &str,
    now: i64,
) -> Vec<SessionRow> {
    let needle = filter.to_lowercase();
    summary
        .by_session
        .iter()
        .filter(|entry| {
            needle.is_empty()
                || entry.session_id.to_lowercase().contains(&needle)
                || entry.role.to_lowercase().contains(&needle)
                || join_strings(&entry.models, " ")
                    .to_lowercase()
                    .contains(&needle)
        })
        .map(|entry| SessionRow {
            id: entry.session_id.clone().into(),
            title: short_id(&entry.session_id, 24).into(),
            support: format!(
                "{} · {} {} · {} Token · {} · {}",
                status(language, &entry.role),
                entry.bucket.requests,
                tr(language, "次调用", "calls"),
                format_count(entry.bucket.tokens),
                format_cost(entry.bucket.actual_cost),
                format_relative_for(language, entry.last_activity, now)
            )
            .into(),
        })
        .collect()
}

fn labels(language: Language) -> Labels {
    let text = |chinese: &'static str, english: &'static str| -> SharedString {
        tr(language, chinese, english).into()
    };
    let fixed = |value: &str| -> SharedString { value.into() };
    Labels {
        clear_filter: text("清除筛选", "Clear filter"),
        flows_intro: text("从任务到结果，每一步都有记录。", "Follow every step from a task to its result."),
        flow_details: text("事件详情", "Event details"),
        flow_details_hint: text("选择一个事件查看参数与结果。", "Select an event to inspect its arguments and result."),
        flow_filtered: text("筛选结果", "Matching events"),
        flow_raw: text("原始记录", "Raw event"),
        overview: text("概览", "Overview"),
        breakdown: text("分类统计", "Breakdown"),
        usage_intro: text("查看模型调用、Token 消耗与费用。", "Keep track of model calls, tokens and costs."),
        no_failures: text("没有失败记录", "No failures recorded"),
        no_tools: text("暂无工具调用", "No tool calls recorded"),
        no_models: text("暂无模型记录", "No model activity recorded"),
        no_sessions: text("没有匹配的会话", "No matching sessions"),
        usage_idle: text("还没有读取用量", "Usage has not been loaded"),
        usage_idle_detail: text("连接本地引擎后刷新，即可查看账本。", "Connect to the local engine and refresh to read the ledger."),
        usage_export: text("导出", "Export"),
        usage_quality: text("调用质量", "Call quality"),
        usage_less: text("少", "Less"),
        usage_more: text("多", "More"),
        usage_today_activity: text("执行活动", "Execution activity"),
        settings_intro: text("让工作区按你的习惯运行。", "Make the workspace work the way you do."),
        settings_runtime: text("运行状态", "Runtime"),
        settings_data: text("数据与记忆", "Data and memory"),
        about: text("关于", "About"),
        appearance_theme: text("主题", "Theme"),
        appearance_theme_detail: text("选择工作区的明暗外观。", "Choose how the workspace looks."),
        appearance_type_detail: text("调整文字大小，修改会立即生效。", "Resize text. Changes apply immediately."),
        appearance_language_detail: text("界面语言会保存在这台设备。", "The interface language is saved on this device."),
        appearance_surface_detail: text("半透明不包含背景模糊。", "Translucency does not blur the background."),
        auto_refresh_detail: text("定期读取引擎状态与执行记录。", "Periodically read engine state and execution history."),
        connected_providers: text("已接入的服务", "Connected services"),
        connected_providers_sub: text("已保存的服务与可用模型。", "Saved services and their available models."),
        no_providers: text("还没有模型服务", "No model service yet"),
        no_providers_detail: text("添加一个兼容服务，或连接本机 RouterX-Zero 网关。", "Add a compatible service or connect your local RouterX-Zero gateway."),
        add_provider: text("添加模型服务", "Add a model service"),
        provider_connection: text("连接信息", "Connection"),
        provider_model_hint: text("填写服务支持的模型 ID，多个模型用逗号分隔。", "Enter model IDs supported by the service, separated by commas."),
        provider_privacy: text("密钥保存在本机，不会显示在服务列表中。", "Keys stay on this device and are not shown in the service list."),
        provider_gateway: text("RouterX-Zero 可作为 OpenAI 兼容服务接入，默认端口 3435。", "Connect RouterX-Zero as an OpenAI-compatible service on port 3435."),
        advanced: text("高级请求选项", "Advanced request options"),
        advanced_detail: text("仅在服务需要时填写；内容必须是 JSON 对象。", "Only needed for custom services. Each value must be a JSON object."),
        save_provider: text("保存服务", "Save service"),
        probe_service: text("测试连接", "Test connection"),
        catalog_empty: text("查找一个模型", "Find a model"),
        catalog_empty_detail: text("按名称搜索模型，查看上下文、推理与工具能力。", "Search by name to inspect context, reasoning and tool support."),
        catalog_results: text("搜索结果", "Search results"),
        catalog_details: text("模型能力", "Model capabilities"),
        catalog_source: text("能力与价格来自 models.dev，本地执行记录不受影响。", "Capabilities and pricing come from models.dev; execution history remains local."),
        runtime_engine: text("引擎状态", "Engine status"),
        runtime_uptime: text("运行时间", "Uptime"),
        runtime_workers: text("执行体", "Workers"),
        runtime_events: text("事件记录", "Events"),
        runtime_health: text("健康检查", "Health check"),
        runtime_no_alerts: text("暂无告警，控制循环正常。", "No alerts. The control loop is healthy."),
        runtime_waiting: text("等待本地引擎连接后获取状态。", "Waiting for the local engine to connect."),
        runtime_tasks: text("任务队列", "Task queue"),
        runtime_result: text("执行结果", "Execution result"),
        memory_intro: text("查看执行体保存在本机的 Markdown 记忆。", "Read Markdown memory saved by workers on this device."),
        memory_empty: text("选择一份记忆文件", "Choose a memory file"),
        memory_empty_detail: text("输入文件的绝对路径，内容会在这里显示。", "Enter an absolute file path to read its content here."),
        ledger_maintenance: text("账本维护", "Ledger maintenance"),
        cleanup_detail: text("按保留天数清理旧用量，不会删除任务与记忆。", "Remove usage older than the retention period without deleting tasks or memory."),
        cleanup_confirm: text("确认清理旧用量？", "Remove old usage records?"),
        cleanup_confirm_detail: text("超出保留天数的账本记录将被删除，此操作不能撤销。", "Usage records older than the retention period will be deleted. This cannot be undone."),
        confirm_cleanup: text("确认清理", "Remove records"),
        data_location: text("存储位置", "Storage location"),
        diagnostics: text("诊断信息", "Diagnostics"),
        about_intro: text("在自己的设备上，完成自己的事。", "Your tasks, on your own devices."),
        about_stack: text("原生实现", "Native implementation"),
        about_storage: text("本地存储", "Local storage"),
        about_storage_detail: text("任务、记忆、事件与偏好保存在当前设备。模型请求由你配置的服务处理。", "Tasks, memory, events and preferences stay on this device. Model requests go to the service you configure."),
        about_gateway: text("模型网关", "Model gateway"),
        about_gateway_detail: text("使用 RouterX-Zero 接入模型服务，网关生命周期尚未集成。", "Connect model services through RouterX-Zero. Gateway lifecycle integration is not available yet."),
        about_license: text("开源许可", "Open-source licenses"),
        about_font: text("内嵌字体", "Embedded font"),
        session_details: text("会话详情", "Session details"),
        session_hint: text("选择一段会话查看完整记录。", "Select a session to inspect its full record."),
        chat: text("对话", "Chat"),
        flows: text("事件", "Flows"),
        usage: text("用量", "Usage"),
        settings: text("设置", "Settings"),
        title_chat: text("对话", "Conversation"),
        title_flows: text("事件时间线", "Event timeline"),
        title_usage: text("用量账本", "Usage ledger"),
        title_settings: text("工作区设置", "Workspace settings"),
        refresh: text("刷新", "Refresh"),
        engine_online: text("引擎在线", "Engine online"),
        engine_offline: text("引擎离线", "Engine offline"),
        model_configured: text("模型已配置", "Model configured"),
        model_missing: text("请先配置模型", "Configure a model first"),
        workers_unit: text("执行体", "workers"),
        events_unit: text("事件", "events"),
        watchdog_alert: text("看门狗告警", "Watchdog alert"),
        empty_chat_title: text("今天，想完成什么？", "What shall we get done?"),
        workspace: text("个人工作区", "Personal workspace"),
        local_agent: text("本地智能体", "Local agent"),
        local_records: text("记忆与执行记录保存在本机", "Memory and execution history stay on this device"),
        select_model: text("选择模型", "Select a model"),
        send_shortcut: text("Ctrl + Enter 发送", "Ctrl + Enter to send"),
        suggest_1_title: text("熟悉工作区", "Explore the workspace"),
        suggest_1_detail: text("看看当前文件与项目", "Inspect files and projects"),
        suggest_2_title: text("回顾执行", "Review recent work"),
        suggest_2_detail: text("整理任务进度与结果", "Summarize progress and results"),
        suggest_3_title: text("创建文件", "Create a file"),
        suggest_3_detail: text("写入内容，再验证结果", "Write something and verify it"),
        empty_chat_detail: text(
            "描述你的目标，PotatoKing 会拆解任务、调用工具，并记录每一步。",
            "Describe your goal. PotatoKing breaks it down, uses tools and keeps track of every step.",
        ),
        suggest_1: text("检查当前工作区", "Inspect the current workspace"),
        suggest_2: text("总结最近的执行状态", "Summarize recent execution state"),
        suggest_3: text("创建并验证一个文件", "Create and verify a file"),
        new_task: text("新任务", "New task"),
        submitting: text("正在提交", "Submitting"),
        input_hint: text("描述任务，或者从下面的建议开始…", "Describe a task, or start with a suggestion below…"),
        followup_hint: text("继续描述任务，或补充新的要求…", "Continue the task, or add another instruction…"),
        characters: text("字符", "characters"),
        send: text("发送", "Send"),
        you: text("你", "You"),
        show_details: text("工具参数与结果", "Arguments and result"),
        hide_details: text("收起详情", "Hide details"),
        filter: text("筛选", "Filter"),
        flow_search_hint: text("搜索事件或参数", "Search events or arguments"),
        all_types: text("全部类型", "All types"),
        export_timeline: text("导出时间线", "Export timeline"),
        arguments_result: text("参数与结果", "Arguments and result"),
        no_matching_events: text("没有匹配的事件", "No matching events"),
        no_matching_events_detail: text(
            "新 Trigger、Router 决策和工具调用会出现在这里。",
            "New Triggers, Router decisions and tool calls will appear here.",
        ),
        range_today: text("今天", "Today"),
        range_7d: text("7 天", "7 days"),
        range_30d: text("30 天", "30 days"),
        range_all: text("全部", "All time"),
        granularity_hour: text("按小时", "Hourly"),
        granularity_day: text("按天", "Daily"),
        granularity_week: text("按周", "Weekly"),
        usage_loading: text("正在收集用量", "Collecting usage"),
        usage_loading_detail: text("首次打开会读取本地账本。", "The first view reads the local ledger."),
        usage_empty_title: text("暂无用量记录", "No usage recorded"),
        usage_empty_detail: text(
            "注册模型并提交任务后，这里会显示真实 token 与成本。",
            "Register a model and submit a task to see real tokens and costs.",
        ),
        usage_unavailable: text("用量不可用", "Usage unavailable"),
        retry: text("重试", "Retry"),
        trend: text("趋势", "Trend"),
        trend_sub: text("输入、输出与缓存 Token", "Input, output and cached tokens"),
        legend_input: text("输入", "Input"),
        legend_output: text("输出", "Output"),
        legend_cache: text("缓存", "Cache"),
        no_chart_data: text("暂无趋势数据", "No trend data"),
        composition: text("上下文构成", "Context composition"),
        composition_sub: text("提示、补全、缓存读、缓存写", "Prompt, completion, cache read and write"),
        cost_breakdown: text("费用明细", "Cost breakdown"),
        cost_breakdown_sub: text("标准价与实收估算", "Standard and billed estimate"),
        activity: text("活动", "Activity"),
        activity_sub: text("每日请求数，最近 12 周", "Requests per day, last 12 weeks"),
        by_model: text("按模型", "By model"),
        by_model_sub: text("占已记录 Token 的比例", "Share of recorded tokens"),
        by_role: text("按角色", "By role"),
        by_role_sub: text("路由、执行体、看门狗与子代理", "Router, worker, watchdog and subagent"),
        tool_usage: text("工具用量", "Tool usage"),
        failures: text("失败分类", "Failures"),
        table_model: text("模型", "Model"),
        table_provider: text("服务商", "Provider"),
        table_calls: text("调用", "Calls"),
        table_tokens: text("Token", "Tokens"),
        table_share: text("占比", "Share"),
        table_cost: text("费用", "Cost"),
        table_tool: text("工具", "Tool"),
        table_failed: text("失败", "Failed"),
        table_avg: text("平均", "Average"),
        sessions: text("会话", "Sessions"),
        sessions_sub: text("点击会话查看本地持久化记录", "Select a session to inspect its local record"),
        session_filter_hint: text("筛选会话、角色或模型", "Filter session, role or model"),
        local_runtime: text("本地运行时", "Local runtime"),
        local_runtime_sub: text("状态与计算都保留在这台设备", "State and computation remain on this device"),
        online: text("在线", "online"),
        offline: text("离线", "offline"),
        appearance: text("外观", "Appearance"),
        appearance_sub: text("主题、语言与阅读偏好", "Theme, language and reading preferences"),
        language: text("语言", "Language"),
        theme_system: text("跟随系统", "System"),
        theme_light: text("浅色", "Light"),
        theme_dark: text("深色", "Dark"),
        font_scale_label: text("字体缩放", "Font scale"),
        auto_refresh: text("自动刷新引擎快照", "Refresh engine snapshots automatically"),
        surface: text("表面", "Surface"),
        surface_opaque: text("不透明", "Opaque"),
        surface_translucent: text("半透明", "Translucent"),
        blur_note: text(
            "半透明仅调整面板透明度，不包含背景模糊。",
            "This renderer has no live backdrop blur. Translucency changes panel opacity only and is not presented as blur.",
        ),
        models: text("模型", "Models"),
        models_sub: text("服务商与密钥仅保存在本机", "Providers and keys are stored only on this device"),
        provider_id: text("服务商 ID", "Provider id"),
        protocol: text("协议", "Protocol"),
        models_comma: text("模型，逗号分隔", "Models, comma separated"),
        custom_headers_body: text("自定义请求头与请求体", "Custom headers and request body"),
        headers_json: fixed("Headers JSON"),
        body_json: fixed("Body JSON"),
        register: text("注册", "Register"),
        probe: text("探测", "Probe"),
        catalog: text("模型目录", "Model catalog"),
        catalog_sub: text("models.dev 能力与本机价目", "models.dev capabilities and local pricing"),
        catalog_search_hint: text("搜索模型或服务商", "Search models or providers"),
        reasoning_only: text("仅推理模型", "Reasoning only"),
        search: text("搜索", "Search"),
        context_suffix: text("上下文", "ctx"),
        reasoning_label: text("推理", "reasoning"),
        watchdog: text("看门狗", "Watchdog"),
        watchdog_sub: text("独立控制循环", "Independent control loop"),
        watchdog_quiet: text("循环平稳", "Loop is quiet"),
        watchdog_alerts: text("存在告警", "Alerts active"),
        watchdog_ask_hint: text("为什么上一个执行体停止了？", "Why did the last worker stop?"),
        ask: text("提问", "Ask"),
        workers_tasks: text("执行体与任务", "Workers and tasks"),
        workers_tasks_sub: text("取消会停止执行体并记录事件", "Cancelling stops the worker and records an event"),
        no_tasks: text("尚未分派任务", "No tasks dispatched"),
        cancel: text("取消", "Cancel"),
        data_diag: text("数据与诊断", "Data and diagnostics"),
        data_diag_sub: text("会话、记忆与账本维护", "Sessions, memory and ledger maintenance"),
        days_to_keep: text("保留天数", "Days to keep"),
        clean_usage: text("清理旧用量", "Clean old usage"),
        refresh_catalog: text("刷新目录状态", "Refresh catalog status"),
        memory_label: text("读取 Worker Markdown 记忆", "Read Worker Markdown memory"),
        memory_path_hint: fixed("/absolute/path/memory.md"),
        read: text("读取", "Read"),
        interface_label: text("界面", "Interface"),
        engine_label: text("引擎", "Engine"),
        data_label: text("数据", "Data"),
        license: text("AGPL-3.0 · Slint GPL-3.0 · Material 组件 MIT", "AGPL-3.0 · Slint GPL-3.0 · Material components MIT"),
    }
}

fn with(
    weak: &Weak<MainWindow>,
    app: &Rc<RefCell<App>>,
    action: impl FnOnce(&mut App, &MainWindow),
) {
    let Some(ui) = weak.upgrade() else { return };
    let mut state = app.borrow_mut();
    action(&mut state, &ui);
}

pub fn bind(ui: &MainWindow, app: &Rc<RefCell<App>>) {
    let weak = ui.as_weak();
    let logic = ui.global::<Logic>();

    let handle = app.clone();
    let link = weak.clone();
    logic.on_tick(move || with(&link, &handle, |app, ui| app.sync(ui)));

    let handle = app.clone();
    let link = weak.clone();
    logic.on_select_tab(move |index| {
        with(&link, &handle, |app, ui| {
            app.set_tab(Tab::from_index(index.max(0) as usize));
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_select_settings(move |index| {
        with(&link, &handle, |app, ui| {
            app.set_tab(Tab::Settings);
            ui.global::<AppData>()
                .set_settings_section(index.clamp(0, 5));
            app.sync(ui);
        })
    });

    let link = weak.clone();
    logic.on_select_usage_section(move |index| {
        if let Some(ui) = link.upgrade() {
            ui.global::<AppData>().set_usage_section(index.clamp(0, 2));
        }
    });

    let link = weak.clone();
    logic.on_select_flow(move |id| {
        if let Some(ui) = link.upgrade() {
            ui.global::<AppData>().set_selected_flow_id(id);
        }
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_refresh(move || {
        with(&link, &handle, |app, ui| {
            app.refresh();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_send_task(move |text| {
        with(&link, &handle, |app, ui| {
            if app.send(text.to_string()) {
                ui.global::<AppData>()
                    .set_input_text(SharedString::default());
            }
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_toggle_message(move |id| {
        with(&link, &handle, |app, ui| {
            let id = id.to_string();
            if !app.expanded.remove(&id) {
                app.expanded.insert(id);
            }
            app.ui_dirty = true;
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_toggle_flow(move |id| {
        with(&link, &handle, |app, ui| {
            let id = id.to_string();
            if !app.expanded.remove(&id) {
                app.expanded.insert(id);
            }
            app.ui_dirty = true;
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_flow_filter(move |text| {
        with(&link, &handle, |app, ui| {
            app.flow_filter = text.to_string();
            app.ui_dirty = true;
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_flow_kind(move |kind| {
        with(&link, &handle, |app, ui| {
            app.flow_kind = kind.to_string();
            ui.global::<AppData>().set_flow_kind(kind);
            app.ui_dirty = true;
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_export_flows(move || {
        with(&link, &handle, |app, ui| {
            let path = app
                .data_dir
                .join("exports")
                .join(format!("flows-{}.json", now_ms()));
            let result = path
                .parent()
                .ok_or_else(|| "missing export directory".to_string())
                .and_then(|dir| std::fs::create_dir_all(dir).map_err(|error| error.to_string()))
                .and_then(|_| {
                    serde_json::to_string_pretty(&app.snapshot.flows)
                        .map_err(|error| error.to_string())
                })
                .and_then(|text| std::fs::write(&path, text).map_err(|error| error.to_string()));
            app.export_notice = match result {
                Ok(_) => format!(
                    "{} {}",
                    tr(app.saved.language, "已导出", "Exported"),
                    path.display()
                ),
                Err(error) => error,
            };
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_usage_range(move |range| {
        with(&link, &handle, |app, ui| {
            app.saved.usage_range = range.to_string();
            app.mark_dirty();
            app.load_usage();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_granularity(move |granularity| {
        with(&link, &handle, |app, ui| {
            app.saved.granularity = granularity.to_string();
            app.mark_dirty();
            app.load_usage();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_refresh_usage(move || {
        with(&link, &handle, |app, ui| {
            app.load_usage();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_export_usage(move |format| {
        with(&link, &handle, |app, _ui| {
            app.export_usage(format.to_string());
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_session_filter(move |text| {
        with(&link, &handle, |app, ui| {
            app.session_filter = text.to_string();
            app.ui_dirty = true;
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_inspect_session(move |id| {
        with(&link, &handle, |app, _ui| {
            app.inspect_session(id.to_string());
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_language(move |value| {
        with(&link, &handle, |app, ui| {
            app.saved.language = if value.as_str() == "en" {
                Language::English
            } else {
                Language::Chinese
            };
            app.labels_language = None;
            app.ui_dirty = true;
            app.mark_dirty();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_theme(move |value| {
        with(&link, &handle, |app, ui| {
            if let Some(mode) = ThemeMode::parse(value.as_str()) {
                app.saved.theme = mode;
                app.mark_dirty();
                app.sync(ui);
            }
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_font_scale(move |value| {
        with(&link, &handle, |app, ui| {
            app.saved.font_scale = value.clamp(0.8, 1.5);
            app.mark_dirty();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_auto_refresh(move |value| {
        with(&link, &handle, |app, ui| {
            app.saved.auto_refresh = value;
            app.mark_dirty();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_effect(move |value| {
        with(&link, &handle, |app, ui| {
            if let Some(effect) = SurfaceEffect::parse(value.as_str()) {
                app.saved.effect = effect;
                app.mark_dirty();
                app.sync(ui);
            }
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_set_provider_kind(move |kind| {
        with(&link, &handle, |_app, ui| {
            ui.global::<AppData>().set_provider_kind(kind);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_register_provider(move || {
        with(&link, &handle, |app, ui| {
            let data = ui.global::<AppData>();
            app.provider = ProviderDraft {
                id: data.get_provider_id().to_string(),
                kind: data.get_provider_kind().to_string(),
                base_url: data.get_provider_base_url().to_string(),
                api_key: data.get_provider_api_key().to_string(),
                models: data.get_provider_models().to_string(),
                headers: data.get_provider_headers().to_string(),
                body: data.get_provider_body().to_string(),
            };
            app.register();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_probe_provider(move || {
        with(&link, &handle, |app, ui| {
            app.probe();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_search_catalog(move |query, reasoning| {
        with(&link, &handle, |app, ui| {
            app.catalog_query = query.to_string();
            app.catalog_reasoning = reasoning;
            app.search_catalog();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_inspect_model(move |provider, model| {
        with(&link, &handle, |app, _ui| {
            app.inspect_model(provider.to_string(), model.to_string());
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_ask_watchdog(move |question| {
        with(&link, &handle, |app, ui| {
            app.watchdog_question = question.to_string();
            app.ask_watchdog();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_cancel_worker(move |worker| {
        with(&link, &handle, |app, _ui| {
            app.cancel(worker.to_string());
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_cleanup_usage(move |days| {
        with(&link, &handle, |app, ui| {
            let days = days.trim().parse::<i64>().unwrap_or(90).clamp(1, 3650);
            app.cleanup(days);
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_read_memory(move |path| {
        with(&link, &handle, |app, ui| {
            app.memory_path = path.to_string();
            app.read_memory();
            app.sync(ui);
        })
    });

    let handle = app.clone();
    let link = weak.clone();
    logic.on_refresh_metadata(move || {
        with(&link, &handle, |app, _ui| {
            app.load_metadata();
        })
    });
}

fn load_saved(data_dir: &Path) -> SavedState {
    std::fs::read_to_string(data_dir.join("ui-state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_saved(data_dir: &Path, saved: &SavedState) {
    let _ = std::fs::create_dir_all(data_dir);
    let Ok(text) = serde_json::to_string_pretty(saved) else {
        return;
    };
    let path = data_dir.join("ui-state.json");
    let temp = data_dir.join("ui-state.tmp");
    if std::fs::write(&temp, text).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(temp, path);
    }
}

pub fn run(data_dir: PathBuf) -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    #[cfg(not(target_os = "android"))]
    ui.window().set_size(slint::LogicalSize::new(1280.0, 840.0));
    let app = Rc::new(RefCell::new(App::new(data_dir)));
    bind(&ui, &app);
    {
        let mut state = app.borrow_mut();
        state.apply_initial(&ui);
        state.sync(&ui);
    }
    let result = ui.run();
    let mut state = app.borrow_mut();
    let messages = state.messages.clone();
    state.saved.messages = messages;
    save_saved(&state.data_dir, &state.saved);
    result
}

pub fn selftest(data_dir: &Path) -> i32 {
    match host::ensure(data_dir) {
        Ok(connection) => match client::snapshot(&connection) {
            Ok(snapshot) => {
                println!("connected: {}", snapshot.connected);
                println!("modelConfigured: {}", snapshot.model_configured);
                println!("flows: {}", snapshot.flows.len());
                println!("tasks: {}", snapshot.tasks.len());
                println!("workers: {}", snapshot.workers.len());
                println!("usage: {}", snapshot.usage.len());
                0
            }
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> App {
        App::offline(std::env::temp_dir().join(format!("potatoking-ui-unit-{}", now_ms())))
    }

    #[test]
    fn offline_actions_do_not_latch_busy_flags() {
        let mut app = state();
        assert!(!app.send("inspect the workspace".into()));
        app.watchdog_question = "what happened?".into();
        app.ask_watchdog();
        app.register();
        app.probe();
        app.search_catalog();
        assert!(!app.busy);
        assert!(!app.watchdog_busy);
        assert!(!app.provider_busy);
        assert!(!app.catalog_busy);
        assert!(app.messages.is_empty());
    }

    #[test]
    fn snapshot_changes_include_existing_event_payloads_and_task_results() {
        let mut snapshot = Snapshot::default();
        snapshot.flows.push(crate::model::FlowEntry {
            id: "f1".into(),
            data: json!({"result": "before"}),
            ..Default::default()
        });
        snapshot.tasks.push(crate::model::TaskEntry {
            id: "t1".into(),
            result: Some(json!("before")),
            ..Default::default()
        });
        let first = snapshot_signature(&snapshot);
        snapshot.uptime_ms = 120_000;
        snapshot.watchdog.last_heartbeat = now_ms();
        assert_eq!(first, snapshot_signature(&snapshot));
        snapshot.flows[0].data = json!({"result": "after"});
        let second = snapshot_signature(&snapshot);
        assert_ne!(first, second);
        snapshot.tasks[0].result = Some(json!("after"));
        assert_ne!(second, snapshot_signature(&snapshot));
    }

    #[test]
    fn stale_usage_replies_do_not_replace_the_selected_range() {
        let mut app = state();
        app.saved.usage_range = "30d".into();
        app.usage_loading = true;
        app.sender
            .send(Reply::Usage(
                "7d".into(),
                "day".into(),
                Ok((UsageSummary::default(), Vec::new())),
            ))
            .unwrap();
        app.drain();
        assert!(app.usage.is_none());
        assert!(!app.usage_loading);
        app.sender
            .send(Reply::Usage(
                "30d".into(),
                "day".into(),
                Ok((UsageSummary::default(), Vec::new())),
            ))
            .unwrap();
        app.drain();
        assert!(app.usage.is_some());
    }

    #[test]
    fn saved_messages_prevent_duplicate_completion_announcements() {
        let mut app = state();
        app.snapshot.tasks.push(crate::model::TaskEntry {
            id: "completed".into(),
            title: "done".into(),
            status: "done".into(),
            ..Default::default()
        });
        app.announce_finished_tasks();
        app.announce_finished_tasks();
        assert_eq!(app.messages.len(), 1);
        assert_eq!(app.messages[0].id, "task-completed");
    }

    #[test]
    fn malformed_provider_json_is_reported_without_registration() {
        let mut app = state();
        app.connection = Some(Connection {
            port: 1,
            token: "unused".into(),
        });
        app.provider.models = "model".into();
        app.provider.headers = "[]".into();
        app.register();
        assert!(!app.provider_busy);
        assert!(!app.provider_notice.is_empty());
    }

    #[test]
    fn marking_state_dirty_also_invalidates_view_models() {
        let mut app = state();
        app.ui_dirty = false;
        app.mark_dirty();
        assert!(app.dirty);
        assert!(app.ui_dirty);
    }
}
