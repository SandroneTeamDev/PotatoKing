use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
use potatoking_ui::app::{bind, App};
use potatoking_ui::model::Tab;
use potatoking_ui::text::{now_ms, Language};
use potatoking_ui::theme::ThemeMode;
use potatoking_ui::{AppData, Logic, MainWindow};
use serde_json::json;
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Once;

static BACKEND: Once = Once::new();

fn init_backend() {
    BACKEND.call_once(|| {
        slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        })))
        .unwrap();
    });
}

fn build(tag: &str, populated: bool) -> (MainWindow, App, PathBuf) {
    let ui = MainWindow::new().unwrap();
    let dir = std::env::temp_dir().join(format!("pk-sections-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = App::offline(dir.clone());
    app.saved.auto_refresh = false;
    if populated {
        let now = now_ms();
        app.status = "本地引擎已连接".into();
        app.snapshot = serde_json::from_value(json!({
            "connected": true,
            "modelConfigured": true,
            "uptimeMs": 7_320_000,
            "watchdog": {"healthy":true,"lastHeartbeat":now - 12_000},
            "flows": [
                {"id":"event-1","type":"trigger","label":"检查当前工作区","timestamp":now - 240_000,"data":{"source":"chat","taskId":"task-1"}},
                {"id":"event-2","type":"router_decision","label":"将任务交给文件执行体","timestamp":now - 220_000,"data":{"worker":"worker-files","reason":"读取文件并整理目录"}},
                {"id":"event-3","type":"worker_start","label":"开始整理项目目录","timestamp":now - 200_000,"data":{"worker":"worker-files"}},
                {"id":"event-4","type":"tool_call","label":"读取工作区文件","timestamp":now - 180_000,"data":{"tool":"read_file","arguments":{"path":"notes/project.md"},"result":{"bytes":1842,"status":"ok"}}},
                {"id":"event-5","type":"worker_done","label":"目录检查完成","timestamp":now - 160_000,"data":{"files":12,"result":"已整理当前目录和待办事项"}}
            ],
            "workers": [{"id":"worker-files","status":"idle"}],
            "tasks": [{"id":"task-1","title":"检查当前工作区","status":"done","assignedWorker":"worker-files","result":{"files":12,"status":"done"}}],
            "providers": [{"id":"routerx","kind":"openai","baseUrl":"http://127.0.0.1:3435/v1","models":["local-model","reasoning-model"]}]
        })).unwrap();
        app.usage = Some(serde_json::from_value(json!({
            "range":"7d","granularity":"day",
            "totals":{"tokens":28460,"tokensIn":16200,"tokensOut":8260,"cacheHits":4000,"requests":24,"actualCost":0.042,"cost":0.056,"priced":true},
            "composition":{"input":16200,"output":8260,"cacheRead":4000,"cacheWrite":0},
            "costBreakdown":{"input":0.016,"output":0.024,"cacheRead":0.002,"cacheWrite":0},
            "byPoint":[
                {"label":"12-16","tokensIn":1200,"tokensOut":600,"cacheHits":200},
                {"label":"12-17","tokensIn":2400,"tokensOut":1200,"cacheHits":400},
                {"label":"12-18","tokensIn":1800,"tokensOut":900,"cacheHits":300},
                {"label":"12-19","tokensIn":3400,"tokensOut":1700,"cacheHits":800},
                {"label":"12-20","tokensIn":2600,"tokensOut":1300,"cacheHits":600},
                {"label":"12-21","tokensIn":3000,"tokensOut":1600,"cacheHits":1000},
                {"label":"12-22","tokensIn":1800,"tokensOut":960,"cacheHits":700}
            ],
            "byModel":[
                {"model":"local-model","provider":"routerx","tokens":19400,"requests":18,"actualCost":0.024,"priced":true},
                {"model":"reasoning-model","provider":"routerx","tokens":9060,"requests":6,"actualCost":0.018,"priced":true}
            ],
            "byRole":[{"key":"worker","label":"worker","tokens":23460,"requests":18,"actualCost":0.036},{"key":"router","label":"router","tokens":5000,"requests":6,"actualCost":0.006}],
            "bySession":[
                {"sessionId":"workspace-review","role":"worker","tokens":19400,"requests":18,"actualCost":0.024,"avgDurationMs":850,"lastActivity":now - 160_000,"models":["local-model"]},
                {"sessionId":"project-notes","role":"router","tokens":9060,"requests":6,"actualCost":0.018,"avgDurationMs":1200,"lastActivity":now - 3_600_000,"models":["reasoning-model"]}
            ],
            "heatmap":[{"date":"2026-12-16","requests":2},{"date":"2026-12-17","requests":4},{"date":"2026-12-18","requests":3},{"date":"2026-12-19","requests":5},{"date":"2026-12-20","requests":3},{"date":"2026-12-21","requests":4},{"date":"2026-12-22","requests":3}]
        })).unwrap());
        app.usage_tools = serde_json::from_value(json!([
            {"tool":"read_file","calls":12,"failures":0,"avgDurationMs":18},
            {"tool":"list_directory","calls":6,"failures":0,"avgDurationMs":9}
        ]))
        .unwrap();
        app.catalog_hits = serde_json::from_value(json!([
            {"provider":"routerx","providerName":"RouterX-Zero","model":{"id":"local-model","context":128000,"reasoning":false,"tools":true}},
            {"provider":"routerx","providerName":"RouterX-Zero","model":{"id":"reasoning-model","context":200000,"reasoning":true,"tools":true}}
        ])).unwrap();
    }
    app.apply_initial(&ui);
    app.sync(&ui);
    ui.show().unwrap();
    (ui, app, dir)
}

fn capture(ui: &MainWindow, name: &str, width: u32, height: u32) {
    let frame = ui.window().take_snapshot().unwrap();
    assert_eq!((frame.width(), frame.height()), (width, height));
    let colors: std::collections::HashSet<_> = frame
        .as_bytes()
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    assert!(colors.len() > 30, "{name} rendered no content");
    if let Some(path) = std::env::var_os("POTATOKING_SCREENSHOT_DIR") {
        let path = Path::new(&path).join("sections");
        std::fs::create_dir_all(&path).unwrap();
        let mut output = std::fs::File::create(path.join(format!("{name}.ppm"))).unwrap();
        write!(output, "P6\n{width} {height}\n255\n").unwrap();
        let rgb: Vec<_> = frame
            .as_bytes()
            .chunks_exact(4)
            .flat_map(|pixel| pixel[..3].iter().copied())
            .collect();
        output.write_all(&rgb).unwrap();
    }
}

fn select(ui: &MainWindow, app: &mut App, page: i32) {
    let data = ui.global::<AppData>();
    match page {
        0 => {
            app.set_tab(Tab::Flows);
            app.expanded.insert("event-4".into());
        }
        1..=3 => {
            app.set_tab(Tab::Usage);
            data.set_usage_section(page - 1);
        }
        _ => {
            app.set_tab(Tab::Settings);
            data.set_settings_section(page - 4);
        }
    }
    app.ui_dirty = true;
    app.sync(ui);
    if page == 0 {
        data.set_selected_flow_id("event-4".into());
    }
}

#[test]
fn sections_render_and_navigation_preserves_state() {
    init_backend();
    let (ui, app, dir) = build("all", true);
    let app = Rc::new(RefCell::new(app));
    bind(&ui, &app);
    let data = ui.global::<AppData>();
    let logic = ui.global::<Logic>();
    data.set_provider_api_key("unsaved-value".into());
    data.set_input_text("尚未提交的任务".into());
    for section in 0..6 {
        logic.invoke_select_settings(section);
        assert_eq!(data.get_current_tab(), 3);
        assert_eq!(data.get_settings_section(), section);
        logic.invoke_tick();
        assert_eq!(data.get_settings_section(), section);
        assert_eq!(data.get_provider_api_key(), "unsaved-value");
    }
    logic.invoke_select_settings(100);
    assert_eq!(data.get_settings_section(), 5);
    logic.invoke_select_settings(-1);
    assert_eq!(data.get_settings_section(), 0);
    logic.invoke_select_tab(2);
    for section in 0..3 {
        logic.invoke_select_usage_section(section);
        logic.invoke_tick();
        assert_eq!(data.get_usage_section(), section);
    }
    logic.invoke_select_usage_section(100);
    assert_eq!(data.get_usage_section(), 2);
    logic.invoke_select_usage_section(-1);
    assert_eq!(data.get_usage_section(), 0);
    logic.invoke_select_tab(1);
    logic.invoke_select_flow("event-4".into());
    logic.invoke_tick();
    assert_eq!(data.get_selected_flow_id(), "event-4");
    logic.invoke_set_flow_kind("worker_done".into());
    assert_eq!(data.get_selected_flow_id(), "");
    assert_eq!(data.get_flows().row_count(), 1);
    assert_eq!(data.get_input_text(), "尚未提交的任务");
    assert_eq!(data.get_provider_api_key(), "unsaved-value");
    {
        let mut app = app.borrow_mut();
        app.flow_kind.clear();
        app.flow_filter.clear();
        app.ui_dirty = true;
        app.sync(&ui);
    }
    for (width, height) in [(390, 844), (1280, 840)] {
        ui.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for (language, language_name) in [(Language::Chinese, "zh"), (Language::English, "en")] {
            app.borrow_mut().saved.language = language;
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.borrow_mut().saved.theme = mode;
                for page in 0..10 {
                    select(&ui, &mut app.borrow_mut(), page);
                    capture(
                        &ui,
                        &format!("{width}-{language_name}-{}-{page}", mode.wire()),
                        width,
                        height,
                    );
                }
            }
        }
    }
    app.borrow_mut().saved.font_scale = 1.5;
    app.borrow_mut().saved.theme = ThemeMode::Light;
    for (width, height) in [(360, 780), (800, 1280), (1440, 900)] {
        ui.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for language in [Language::Chinese, Language::English] {
            app.borrow_mut().saved.language = language;
            for page in 0..10 {
                select(&ui, &mut app.borrow_mut(), page);
                let language_name = if language == Language::Chinese {
                    "zh"
                } else {
                    "en"
                };
                capture(
                    &ui,
                    &format!("{width}-{language_name}-large-{page}"),
                    width,
                    height,
                );
            }
        }
    }
    {
        let mut app = app.borrow_mut();
        app.snapshot = Default::default();
        app.usage = None;
        app.usage_tools.clear();
        app.catalog_hits.clear();
        app.ui_dirty = true;
        app.sync(&ui);
    }
    for (width, height) in [(360, 780), (1280, 840)] {
        ui.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for page in 0..10 {
            select(&ui, &mut app.borrow_mut(), page);
            capture(&ui, &format!("{width}-empty-{page}"), width, height);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
