#[no_mangle]
pub fn android_main(android_app: slint::android::AndroidApp) {
    let data_dir = android_app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/potatoking"));
    if let Err(error) = slint::android::init(android_app) {
        eprintln!("PotatoKing failed to start the android backend: {error}");
        return;
    }
    if let Err(error) = potatoking_ui::app::run(data_dir) {
        eprintln!("PotatoKing stopped: {error}");
    }
}
