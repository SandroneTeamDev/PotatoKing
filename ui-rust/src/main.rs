use potatoking_ui::{app, client};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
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
        return ExitCode::from(app::selftest(&data_dir) as u8);
    }
    match app::run(data_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
