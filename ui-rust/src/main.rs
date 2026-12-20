use potatoking_ui::{app, client};
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir = client::default_data_dir();
    let mut selftest = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--data-dir" => {
                if let Some(value) = args.get(index + 1) {
                    data_dir = PathBuf::from(value);
                    index += 1;
                }
            }
            "--selftest" => selftest = true,
            _ => {}
        }
        index += 1;
    }
    if selftest {
        std::process::exit(app::selftest(&data_dir));
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([420.0, 640.0])
            .with_app_id("sandrone.potatoking"),
        ..Default::default()
    };
    app::run(options, data_dir)
}
