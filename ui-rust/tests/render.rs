use eframe::egui::{self, Color32, RawInput, Rect, Vec2};
use potatoking_ui::app::{install_fonts, App};
use potatoking_ui::theme::{self, ThemeMode};
use std::time::Duration;

fn frame(app: &mut App, ctx: &egui::Context) {
    let mut input = RawInput::default();
    input.screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 840.0)));
    input.time = Some(1.0);
    let _ = ctx.run(input, |ctx| {
        app.update_ui(ctx);
    });
}

#[test]
fn four_screens_tessellate_with_cjk_fonts() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let dir = std::env::temp_dir().join(format!("potatoking-render-{}", std::process::id()));
    let mut app = App::new(&ctx, dir.clone());
    for tab in [
        potatoking_ui::model::Tab::Chat,
        potatoking_ui::model::Tab::Flows,
        potatoking_ui::model::Tab::Usage,
        potatoking_ui::model::Tab::Settings,
    ] {
        app.set_tab(tab);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            app.saved.theme = mode;
            frame(&mut app, &ctx);
            let output = ctx.run(RawInput::default(), |ctx| {
                app.update_ui(ctx);
            });
            let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
            assert!(!shapes.is_empty());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn chinese_text_has_real_glyphs() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let _ = ctx.run(RawInput::default(), |_| {});
    ctx.fonts(|fonts| {
        let galley = fonts.layout_no_wrap(
            "对话、执行体、看门狗、用量账本".to_string(),
            egui::FontId::proportional(16.0),
            Color32::WHITE,
        );
        assert!(galley.size().x > 100.0);
        assert!(galley.size().y > 10.0);
    });
}

#[test]
fn compact_and_desktop_layouts_both_render() {
    for size in [Vec2::new(390.0, 844.0), Vec2::new(1440.0, 900.0)] {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let dir = std::env::temp_dir().join(format!("potatoking-layout-{}", size.x));
        let mut app = App::new(&ctx, dir.clone());
        let mut input = RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size));
        input.time = Some(1.0);
        let output = ctx.run(input, |ctx| {
            app.update_ui(ctx);
        });
        assert!(output.viewport_output.len() >= 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn update_does_not_block_on_engine_connection() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let dir = std::env::temp_dir().join("potatoking-offline-render");
    let mut app = App::new(&ctx, dir.clone());
    let started = std::time::Instant::now();
    frame(&mut app, &ctx);
    assert!(started.elapsed() < Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(dir);
}
