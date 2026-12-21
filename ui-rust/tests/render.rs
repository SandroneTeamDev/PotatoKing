use i_slint_backend_testing::init_no_event_loop;
use potatoking_ui::app::App;
use potatoking_ui::model::{ChatMessage, MessageAuthor, Tab, UsageSummary};
use potatoking_ui::text::Language;
use potatoking_ui::theme::{SurfaceEffect, ThemeMode};
use potatoking_ui::{AppData, MainWindow, MaterialConfig};
use slint::{ComponentHandle, Model};
use std::path::PathBuf;
use std::time::Instant;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("potatoking-slint-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn build(tag: &str) -> (MainWindow, App, PathBuf) {
    init_no_event_loop();
    let ui = MainWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1280.0, 840.0));
    let dir = temp_dir(tag);
    let mut app = App::offline(dir.clone());
    app.apply_initial(&ui);
    app.sync(&ui);
    (ui, app, dir)
}

fn message(id: &str, author: MessageAuthor, text: &str) -> ChatMessage {
    ChatMessage {
        id: id.to_string(),
        author,
        text: text.to_string(),
        status: String::new(),
        detail: String::new(),
        timestamp: 1_700_000_000_000,
    }
}

#[test]
fn messages_and_tabs_sync_into_the_window() {
    let (ui, mut app, dir) = build("chat");
    let data = ui.global::<AppData>();
    assert_eq!(data.get_labels().chat, "对话");

    app.messages
        .push(message("user-1", MessageAuthor::User, "检查当前工作区"));
    app.messages.push(message(
        "engine-1",
        MessageAuthor::Engine,
        "触发已进入路由队列。",
    ));
    app.set_tab(Tab::Flows);
    app.ui_dirty = true;
    app.sync(&ui);

    assert_eq!(data.get_current_tab(), 1);
    let messages = data.get_messages();
    assert_eq!(messages.row_count(), 2);
    let first = messages.row_data(0).unwrap();
    assert!(first.is_user);
    assert_eq!(first.author, "你");
    assert_eq!(first.body, "检查当前工作区");
    let second = messages.row_data(1).unwrap();
    assert!(!second.is_user);
    assert_eq!(second.author, "PotatoKing");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn theme_language_and_font_scale_reach_the_slint_layer() {
    let (ui, mut app, dir) = build("theme");
    let data = ui.global::<AppData>();

    app.saved.theme = ThemeMode::Dark;
    app.sync(&ui);
    assert!(ui.global::<MaterialConfig>().get_dark());
    app.saved.theme = ThemeMode::Light;
    app.sync(&ui);
    assert!(!ui.global::<MaterialConfig>().get_dark());

    app.saved.effect = SurfaceEffect::Translucent;
    app.sync(&ui);
    assert!(ui.global::<MaterialConfig>().get_translucent());

    app.saved.font_scale = 1.25;
    app.sync(&ui);
    assert!((ui.global::<MaterialConfig>().get_font_scale() - 1.25).abs() < 0.001);
    assert!((data.get_font_scale() - 1.25).abs() < 0.001);

    app.saved.language = Language::English;
    app.sync(&ui);
    assert_eq!(data.get_labels().chat, "Chat");
    assert_eq!(data.get_language(), "en");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn usage_models_populate_only_when_usage_exists() {
    let (ui, mut app, dir) = build("usage");
    let data = ui.global::<AppData>();

    app.usage = Some(UsageSummary::default());
    app.ui_dirty = true;
    app.sync(&ui);
    assert!(data.get_usage_loaded());
    assert_eq!(data.get_metrics().row_count(), 8);
    assert_eq!(data.get_composition().row_count(), 4);

    app.usage = None;
    app.ui_dirty = true;
    app.sync(&ui);
    assert!(!data.get_usage_loaded());
    assert_eq!(data.get_metrics().row_count(), 0);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn compact_and_desktop_breakpoints_follow_window_size() {
    let (ui, _app, dir) = build("layout");
    ui.show().unwrap();
    for (width, height, compact) in [(390.0, 844.0, true), (1440.0, 900.0, false)] {
        ui.window().set_size(slint::LogicalSize::new(width, height));
        assert_eq!(ui.get_compact(), compact);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sync_does_not_block_on_engine_connection() {
    let started = Instant::now();
    let (ui, mut app, dir) = build("offline");
    app.sync(&ui);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn callbacks_preserve_unsent_input_and_update_filters() {
    use potatoking_ui::app::bind;
    use potatoking_ui::Logic;
    use std::cell::RefCell;
    use std::rc::Rc;

    let (ui, app, dir) = build("callbacks");
    let app = Rc::new(RefCell::new(app));
    bind(&ui, &app);
    let data = ui.global::<AppData>();
    let logic = ui.global::<Logic>();
    data.set_input_text("还没发送的任务".into());
    data.set_provider_api_key("unsaved-key".into());
    data.set_provider_base_url("http://127.0.0.1:3435/v1".into());
    logic.invoke_send_task(data.get_input_text());
    assert_eq!(data.get_input_text(), "还没发送的任务");
    assert!(app.borrow().messages.is_empty());
    logic.invoke_set_language("en".into());
    logic.invoke_set_theme("dark".into());
    logic.invoke_tick();
    assert_eq!(data.get_input_text(), "还没发送的任务");
    assert_eq!(data.get_provider_api_key(), "unsaved-key");
    assert_eq!(data.get_provider_base_url(), "http://127.0.0.1:3435/v1");
    assert_eq!(data.get_labels().chat, "Chat");
    logic.invoke_set_flow_kind("tool_call".into());
    assert_eq!(data.get_flow_kind(), "tool_call");
    logic.invoke_set_font_scale(9.0);
    assert!((data.get_font_scale() - 1.5).abs() < 0.001);
    assert!(ui.global::<MaterialConfig>().get_dark());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn all_pages_switch_at_phone_tablet_and_desktop_sizes() {
    let (ui, mut app, dir) = build("pages");
    ui.show().unwrap();
    for (width, height) in [(360.0, 780.0), (800.0, 1280.0), (1440.0, 900.0)] {
        ui.window().set_size(slint::LogicalSize::new(width, height));
        for tab in Tab::ALL {
            app.set_tab(tab);
            app.sync(&ui);
            assert_eq!(ui.global::<AppData>().get_current_tab(), tab.index() as i32);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn populated_pages_render_with_embedded_fonts_at_multiple_sizes() {
    use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
    use serde_json::json;
    use std::io::Write;

    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    })))
    .unwrap();
    let ui = MainWindow::new().unwrap();
    let dir = temp_dir("pixels");
    let mut app = App::offline(dir.clone());
    app.snapshot = serde_json::from_value(json!({
        "connected": true,
        "modelConfigured": true,
        "flows": [{"id":"f1","type":"tool_call","label":"读取工作区","timestamp":1,"data":{"path":"notes.md"}}],
        "workers": [{"id":"w1","status":"running"}],
        "tasks": [{"id":"t1","title":"检查工作区","status":"running","assignedWorker":"w1"}],
        "providers": [{"id":"routerx","kind":"openai","baseUrl":"http://127.0.0.1:3435/v1","models":["local-model"]}]
    })).unwrap();
    app.messages
        .push(message("user-1", MessageAuthor::User, "检查当前工作区"));
    app.messages.push(message(
        "engine-1",
        MessageAuthor::Engine,
        "正在检查文件和执行状态。",
    ));
    app.usage = Some(serde_json::from_value(json!({
        "range":"7d","granularity":"day",
        "totals":{"tokens":1000,"tokensIn":600,"tokensOut":300,"cacheHits":100,"requests":4,"actualCost":0.01,"cost":0.02,"priced":true},
        "composition":{"input":600,"output":300,"cacheRead":100,"cacheWrite":0},
        "byPoint":[{"label":"12-20","tokensIn":400,"tokensOut":150,"cacheHits":60},{"label":"12-21","tokensIn":200,"tokensOut":150,"cacheHits":40}],
        "byModel":[{"model":"local-model","provider":"routerx","tokens":1000,"requests":4}],
        "byRole":[{"label":"worker","tokens":1000,"requests":4}],
        "bySession":[{"sessionId":"session-1","role":"worker","tokens":1000,"requests":4,"models":["local-model"]}],
        "heatmap":[{"date":"2026-12-20","requests":2},{"date":"2026-12-21","requests":2}]
    })).unwrap());
    app.apply_initial(&ui);
    ui.show().unwrap();
    for (width, height) in [(390, 844), (1280, 840)] {
        ui.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            app.saved.theme = mode;
            for tab in Tab::ALL {
                app.set_tab(tab);
                app.ui_dirty = true;
                app.sync(&ui);
                let frame = ui.window().take_snapshot().unwrap();
                assert_eq!(frame.width(), width);
                assert_eq!(frame.height(), height);
                let colors: std::collections::HashSet<_> = frame
                    .as_bytes()
                    .chunks_exact(4)
                    .map(|pixel| [pixel[0], pixel[1], pixel[2]])
                    .collect();
                assert!(colors.len() > 20, "{tab:?} did not render its content");
                if let Some(path) = std::env::var_os("POTATOKING_SCREENSHOT_DIR") {
                    let path = std::path::Path::new(&path);
                    std::fs::create_dir_all(path).unwrap();
                    let mut output = std::fs::File::create(path.join(format!(
                        "{width}-{}-{}.ppm",
                        mode.wire(),
                        tab.index()
                    )))
                    .unwrap();
                    write!(output, "P6\n{} {}\n255\n", frame.width(), frame.height()).unwrap();
                    let rgb: Vec<_> = frame
                        .as_bytes()
                        .chunks_exact(4)
                        .flat_map(|pixel| pixel[..3].iter().copied())
                        .collect();
                    output.write_all(&rgb).unwrap();
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn empty_workspace_renders_at_mobile_tablet_and_desktop_sizes() {
    use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
    use std::io::Write;

    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    })))
    .unwrap();
    let ui = MainWindow::new().unwrap();
    let dir = temp_dir("landing");
    let mut app = App::offline(dir.clone());
    app.snapshot.connected = true;
    app.saved.auto_refresh = false;
    app.apply_initial(&ui);
    app.sync(&ui);
    ui.show().unwrap();
    for (width, height) in [
        (360, 780),
        (390, 844),
        (800, 1280),
        (1280, 840),
        (1440, 900),
    ] {
        ui.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for language in [Language::Chinese, Language::English] {
            app.saved.language = language;
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.saved.theme = mode;
                app.sync(&ui);
                assert_eq!(ui.global::<AppData>().get_messages().row_count(), 0);
                let frame = ui.window().take_snapshot().unwrap();
                assert_eq!((frame.width(), frame.height()), (width, height));
                if let Some(path) = std::env::var_os("POTATOKING_SCREENSHOT_DIR") {
                    let path = std::path::Path::new(&path);
                    std::fs::create_dir_all(path).unwrap();
                    let language = match language {
                        Language::Chinese => "zh",
                        Language::English => "en",
                    };
                    let mut output = std::fs::File::create(
                        path.join(format!("landing-{width}-{language}-{}.ppm", mode.wire())),
                    )
                    .unwrap();
                    write!(output, "P6\n{} {}\n255\n", frame.width(), frame.height()).unwrap();
                    let rgb: Vec<_> = frame
                        .as_bytes()
                        .chunks_exact(4)
                        .flat_map(|pixel| pixel[..3].iter().copied())
                        .collect();
                    output.write_all(&rgb).unwrap();
                }
            }
        }
    }
    app.saved.font_scale = 1.5;
    app.saved.language = Language::Chinese;
    app.saved.theme = ThemeMode::Light;
    ui.window().set_size(slint::LogicalSize::new(360.0, 780.0));
    app.sync(&ui);
    let frame = ui.window().take_snapshot().unwrap();
    assert_eq!((frame.width(), frame.height()), (360, 780));
    let _ = std::fs::remove_dir_all(dir);
}
