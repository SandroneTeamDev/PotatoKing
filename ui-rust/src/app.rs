use crate::client::{self, Connection};
use crate::host;
use crate::model::{CatalogHit, ChatMessage, MessageAuthor, Snapshot, Tab, ToolBucket, UsageSummary};
use crate::screens;
use crate::text::{now_ms, status, tr, Language};
use crate::theme::{self, Palette, SurfaceEffect, ThemeMode};
use crate::widgets;
use eframe::egui::{self, Align, ColorImage, FontData, FontDefinitions, FontFamily, Layout, TextureHandle, TextureOptions, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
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
#[serde(rename_all = "camelCase")]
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
    Usage(Result<(UsageSummary, Vec<ToolBucket>), String>),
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
    pub input: String,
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
    pub cleanup_days: String,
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
    pub palette: Palette,
    pub logo: Option<TextureHandle>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    dirty: bool,
    last_save: Instant,
}

impl App {
    pub fn new(ctx: &egui::Context, data_dir: PathBuf) -> Self {
        let saved = load_saved(&data_dir);
        let messages = saved.messages.clone();
        let (sender, receiver) = channel();
        let logo = load_logo(ctx);
        let palette = theme::apply(ctx, saved.theme, saved.font_scale);
        let mut app = Self {
            data_dir,
            connection: None,
            snapshot: Snapshot::default(),
            tab: Tab::Chat,
            messages,
            input: String::new(),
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
            cleanup_days: "90".to_string(),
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
            palette,
            logo,
            sender,
            receiver,
            dirty: false,
            last_save: Instant::now(),
            saved,
        };
        app.connect();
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
        let Some(connection) = self.connection.clone() else { return };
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
            let result = client::usage_summary(connection, &range, &granularity)
                .and_then(|summary| client::usage_tools(connection, &range).map(|tools| (summary, tools)));
            let _ = sender.send(Reply::Usage(result));
        });
    }

    pub fn load_metadata(&mut self) {
        self.spawn(|connection, sender| {
            let result = client::price_status(connection)
                .and_then(|prices| client::catalog_status(connection).map(|catalog| (prices, catalog)));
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

    pub fn send(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.busy || self.connection.is_none() {
            return;
        }
        self.input.clear();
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
    }

    pub fn cancel(&mut self, worker_id: String) {
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Cancelled(client::cancel(connection, &worker_id)));
        });
    }

    pub fn ask_watchdog(&mut self) {
        let question = self.watchdog_question.trim().to_string();
        if question.is_empty() || self.watchdog_busy {
            return;
        }
        self.watchdog_busy = true;
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Watchdog(client::ask_watchdog(connection, &question)));
        });
    }

    pub fn register(&mut self) {
        if self.provider_busy {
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
        if self.provider_busy {
            return;
        }
        self.provider_busy = true;
        self.spawn(|connection, sender| {
            let _ = sender.send(Reply::Probe(client::probe(connection)));
        });
    }

    pub fn search_catalog(&mut self) {
        if self.catalog_busy {
            return;
        }
        self.catalog_busy = true;
        let query = self.catalog_query.clone();
        let reasoning = self.catalog_reasoning;
        self.spawn(move |connection, sender| {
            let _ = sender.send(Reply::Catalog(client::catalog_search(
                connection,
                &query,
                None,
                reasoning,
                100,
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

    pub fn cleanup(&mut self) {
        let days = self.cleanup_days.parse::<i64>().unwrap_or(90).clamp(1, 3650);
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
                }
                Reply::Connected(Err(error)) => {
                    self.status = error;
                    self.connection = None;
                }
                Reply::Snapshot(Ok(snapshot)) => {
                    self.refreshing = false;
                    self.snapshot = snapshot;
                    self.status = self.snapshot.message.clone();
                    self.announce_finished_tasks();
                }
                Reply::Snapshot(Err(error)) => {
                    self.refreshing = false;
                    self.snapshot.connected = false;
                    self.status = error;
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
                                tr(self.saved.language, "触发已进入路由队列。", "Trigger queued for the Router.")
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
                    self.refresh();
                }
                Reply::Usage(Ok((summary, tools))) => {
                    self.usage = Some(summary);
                    self.usage_tools = tools;
                    self.usage_loading = false;
                    self.usage_error.clear();
                }
                Reply::Usage(Err(error)) => {
                    self.usage_loading = false;
                    self.usage_error = error;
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
                            self.refresh();
                        }
                        Err(error) => self.provider_notice = format!("操作失败：{error}"),
                    }
                }
                Reply::Probe(result) => {
                    self.provider_busy = false;
                    self.provider_notice = match result {
                        Ok(value) => {
                            if value.get("healthy").and_then(Value::as_bool).unwrap_or(false) {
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
                }
                Reply::Capabilities(result) => {
                    self.capabilities = result.unwrap_or(Value::Null);
                }
                Reply::Metadata(result) => {
                    if let Ok((prices, catalog)) = result {
                        self.prices = prices;
                        self.catalog_status = catalog;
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
                        Ok(value) => format!("已清理 {} 条用量记录", value.get("deleted").and_then(Value::as_u64).unwrap_or(0)),
                        Err(error) => format!("清理失败：{error}"),
                    };
                    self.refresh();
                    self.load_usage();
                }
                Reply::Session(result) => {
                    self.session_detail = result.unwrap_or(Value::Null);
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
                (task.status == "done" || task.status == "failed") && !self.announced.contains(&task.id)
            })
            .cloned()
            .collect();
        for task in completed {
            self.announced.insert(task.id.clone());
            let result = task
                .result
                .as_ref()
                .and_then(|value| value.as_str().map(str::to_string).or_else(|| Some(value.to_string())))
                .unwrap_or_default();
            self.messages.push(ChatMessage {
                id: format!("task-{}", task.id),
                author: MessageAuthor::Engine,
                text: if result.is_empty() {
                    format!("{}：{}", status(self.saved.language, &task.status), task.title)
                } else {
                    result
                },
                status: task.status.clone(),
                detail: serde_json::to_string_pretty(&task).unwrap_or_default(),
                timestamp: now_ms(),
            });
            self.mark_dirty();
        }
        if self.messages.len() > 300 {
            let excess = self.messages.len() - 300;
            self.messages.drain(..excess);
        }
    }

    fn navigation(&mut self, ctx: &egui::Context, compact: bool) {
        if compact {
            egui::TopBottomPanel::top("mobile_header").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.add(egui::Image::new((logo.id(), Vec2::splat(36.0))).rounding(9.0));
                    }
                    ui.vertical(|ui| {
                        ui.heading("PotatoKing");
                        ui.label(egui::RichText::new(&self.status).small().color(self.palette.faint));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::secondary_button(ui, "↻", &self.palette).clicked() {
                            self.refresh();
                        }
                    });
                });
            });
            egui::TopBottomPanel::bottom("mobile_nav").show(ctx, |ui| {
                ui.columns(4, |columns| {
                    for (index, tab) in Tab::ALL.into_iter().enumerate() {
                        let label = match tab {
                            Tab::Chat => tr(self.saved.language, "对话", "Chat"),
                            Tab::Flows => tr(self.saved.language, "事件", "Flows"),
                            Tab::Usage => tr(self.saved.language, "用量", "Usage"),
                            Tab::Settings => tr(self.saved.language, "设置", "Settings"),
                        };
                        if widgets::selectable_tab(&mut columns[index], label, self.tab == tab, &self.palette).clicked() {
                            self.set_tab(tab);
                        }
                    }
                });
            });
        } else {
            egui::SidePanel::left("sidebar")
                .resizable(false)
                .exact_width(214.0)
                .show(ctx, |ui| {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if let Some(logo) = &self.logo {
                            ui.add(egui::Image::new((logo.id(), Vec2::splat(42.0))).rounding(11.0));
                        }
                        ui.vertical(|ui| {
                            ui.heading("PotatoKing");
                            widgets::mono(ui, VERSION, &self.palette);
                        });
                    });
                    ui.add_space(22.0);
                    for tab in Tab::ALL {
                        let label = match tab {
                            Tab::Chat => tr(self.saved.language, "对话", "Conversation"),
                            Tab::Flows => tr(self.saved.language, "事件时间线", "Event timeline"),
                            Tab::Usage => tr(self.saved.language, "用量账本", "Usage ledger"),
                            Tab::Settings => tr(self.saved.language, "工作区设置", "Workspace settings"),
                        };
                        let selected = self.tab == tab;
                        if widgets::selectable_tab(ui, label, selected, &self.palette).clicked() {
                            self.set_tab(tab);
                        }
                        ui.add_space(3.0);
                    }
                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        widgets::card(ui, &self.palette, |ui| {
                            ui.horizontal(|ui| {
                                widgets::status_dot(ui, self.snapshot.connected, &self.palette);
                                ui.label(tr(self.saved.language, "本地引擎", "Local engine"));
                                ui.label(if self.snapshot.connected { "online" } else { "offline" });
                            });
                            widgets::caption(ui, &self.status, &self.palette);
                            widgets::key_value(
                                ui,
                                tr(self.saved.language, "运行时长", "uptime"),
                                &crate::text::format_duration(self.snapshot.uptime_ms),
                                &self.palette,
                            );
                        });
                    });
                });
            egui::TopBottomPanel::top("desktop_header").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(match self.tab {
                        Tab::Chat => tr(self.saved.language, "对话", "Conversation"),
                        Tab::Flows => tr(self.saved.language, "事件时间线", "Event timeline"),
                        Tab::Usage => tr(self.saved.language, "用量账本", "Usage ledger"),
                        Tab::Settings => tr(self.saved.language, "工作区设置", "Workspace settings"),
                    });
                    ui.separator();
                    widgets::pill(
                        ui,
                        if self.snapshot.model_configured {
                            tr(self.saved.language, "模型就绪", "model ready")
                        } else {
                            tr(self.saved.language, "模型未配置", "model off")
                        },
                        self.palette.primary_container,
                        self.palette.text,
                    );
                    widgets::pill(
                        ui,
                        &format!("{} workers", self.snapshot.workers.len()),
                        self.palette.card_high,
                        self.palette.text,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::secondary_button(ui, tr(self.saved.language, "刷新", "Refresh"), &self.palette).clicked() {
                            self.refresh();
                        }
                    });
                });
            });
            egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    widgets::status_dot(ui, self.snapshot.connected, &self.palette);
                    ui.label(if self.snapshot.connected { "online" } else { "offline" });
                    ui.separator();
                    ui.label(format!("{} events", self.snapshot.flows.len()));
                    ui.separator();
                    ui.label(format!("{} workers", self.snapshot.workers.len()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::mono(ui, VERSION, &self.palette);
                    });
                });
            });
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
}

impl App {
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        self.drain();
        self.palette = theme::apply(ctx, self.saved.theme, self.saved.font_scale);
        if self.saved.auto_refresh && self.last_refresh.elapsed() > Duration::from_secs(2) {
            self.refresh();
        }
        let size = ctx.screen_rect().size();
        let compact = size.x < 840.0 || size.y < 560.0;
        self.navigation(ctx, compact);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(self.palette.background).inner_margin(egui::Margin::same(14.0)))
            .show(ctx, |ui| match self.tab {
                Tab::Chat => screens::chat(ui, self, compact),
                Tab::Flows => screens::flows(ui, self, compact),
                Tab::Usage => screens::usage(ui, self, compact),
                Tab::Settings => screens::settings(ui, self, compact),
            });
        self.persist_if_needed();
        ctx.request_repaint_after(Duration::from_millis(400));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.saved.messages = self.messages.clone();
        save_saved(&self.data_dir, &self.saved);
    }
}

fn load_saved(data_dir: &Path) -> SavedState {
    std::fs::read_to_string(data_dir.join("ui-state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_saved(data_dir: &Path, saved: &SavedState) {
    let _ = std::fs::create_dir_all(data_dir);
    let Ok(text) = serde_json::to_string_pretty(saved) else { return };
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

fn load_logo(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/logo.png");
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = image.into_raw();
    let color = ColorImage::from_rgba_unmultiplied(size, &pixels);
    Some(ctx.load_texture("potatoking-logo", color, TextureOptions::LINEAR))
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "potatoking-cjk".to_string(),
        FontData::from_static(include_bytes!("../assets/ui-cjk.otf")),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .push("potatoking-cjk".to_string());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("potatoking-cjk".to_string());
    ctx.set_fonts(fonts);
}

pub fn run(options: eframe::NativeOptions, data_dir: PathBuf) -> eframe::Result<()> {
    eframe::run_native(
        "PotatoKing",
        options,
        Box::new(move |context| {
            install_fonts(&context.egui_ctx);
            Ok(Box::new(App::new(&context.egui_ctx, data_dir)))
        }),
    )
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
