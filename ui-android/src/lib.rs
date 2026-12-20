use eframe::egui;
use potatoking_ui::app;
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;

#[no_mangle]
pub fn android_main(android_app: AndroidApp) {
    let data_dir = android_app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/potatoking"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("sandrone.potatoking"),
        event_loop_builder: Some(Box::new(move |builder| {
            builder.with_android_app(android_app);
        })),
        ..Default::default()
    };
    if let Err(error) = app::run(options, data_dir) {
        eprintln!("PotatoKing stopped: {error}");
    }
}
