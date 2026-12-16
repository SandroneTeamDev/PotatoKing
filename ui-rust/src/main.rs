mod client;

use client::Connection;
use eframe::egui;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

enum Reply {
    Snapshot(Result<Value, String>),
    Submitted(Result<Value, String>),
}

struct Shell {
    data_dir: PathBuf,
    connection: Option<Connection>,
    snapshot: Value,
    status: String,
    input: String,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    last_refresh: Instant,
    auto_refresh: bool,
}

impl Shell {
    fn new(data_dir: PathBuf) -> Self {
        let (sender, receiver) = channel();
        let mut shell = Self {
            data_dir,
            connection: None,
            snapshot: Value::Null,
            status: "connecting".to_string(),
            input: String::new(),
            sender,
            receiver,
            last_refresh: Instant::now() - Duration::from_secs(10),
            auto_refresh: true,
        };
        shell.reconnect();
        shell
    }

    fn reconnect(&mut self) {
        match client::read_connection(&self.data_dir) {
            Ok(connection) => {
                self.connection = Some(connection);
                self.status = "connected".to_string();
                self.refresh();
            }
            Err(error) => {
                self.connection = None;
                self.status = error;
            }
        }
    }

    fn refresh(&mut self) {
        let Some(connection) = self.connection.clone() else { return };
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let _ = sender.send(Reply::Snapshot(client::snapshot(&connection)));
        });
    }

    fn submit(&mut self) {
        let Some(connection) = self.connection.clone() else { return };
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.input.clear();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let _ = sender.send(Reply::Submitted(client::submit(&connection, &text)));
        });
    }

    fn drain(&mut self) {
        while let Ok(reply) = self.receiver.try_recv() {
            match reply {
                Reply::Snapshot(Ok(value)) => {
                    self.snapshot = value;
                    self.status = "connected".to_string();
                }
                Reply::Snapshot(Err(error)) => {
                    self.status = error;
                    self.connection = None;
                }
                Reply::Submitted(Ok(value)) => {
                    self.status = format!("queued: {}", value["state"].as_str().unwrap_or("?"));
                    self.refresh();
                }
                Reply::Submitted(Err(error)) => self.status = error,
            }
        }
    }
}

fn array_len(value: &Value, key: &str) -> usize {
    value.get(key).and_then(Value::as_array).map(|list| list.len()).unwrap_or(0)
}

impl eframe::App for Shell {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain();
        if self.auto_refresh && self.last_refresh.elapsed() > Duration::from_secs(3) {
            self.last_refresh = Instant::now();
            self.refresh();
        }

        egui::TopBottomPanel::top("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("PotatoKing");
                ui.separator();
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("reconnect").clicked() {
                        self.reconnect();
                    }
                    ui.checkbox(&mut self.auto_refresh, "auto");
                });
            });
        });

        egui::SidePanel::left("flows").resizable(true).default_width(320.0).show(ctx, |ui| {
            ui.heading("Flows");
            let flows = self.snapshot.get("flows").and_then(Value::as_array).cloned().unwrap_or_default();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for flow in flows.iter().rev().take(120) {
                    let kind = flow.get("type").and_then(Value::as_str).unwrap_or("");
                    let label = flow.get("label").and_then(Value::as_str).unwrap_or("");
                    ui.horizontal_wrapped(|ui| {
                        ui.small(format!("[{kind}]"));
                        ui.label(label);
                    });
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "tasks {} · workers {} · usage {} · model {}",
                    array_len(&self.snapshot, "tasks"),
                    array_len(&self.snapshot, "workers"),
                    array_len(&self.snapshot, "usage"),
                    if self.snapshot.get("modelConfigured").and_then(Value::as_bool).unwrap_or(false) {
                        "configured"
                    } else {
                        "not configured"
                    }
                ));
            });
            ui.separator();
            ui.heading("Tasks");
            let tasks = self.snapshot.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for task in tasks.iter() {
                    let title = task.get("title").and_then(Value::as_str).unwrap_or("");
                    let status = task.get("status").and_then(Value::as_str).unwrap_or("");
                    ui.label(format!("{status:<10} {title}"));
                }
            });
            ui.separator();
            ui.heading("Send");
            ui.horizontal(|ui| {
                let response = ui.text_edit_singleline(&mut self.input);
                if ui.button("submit").clicked()
                    || (response.lost_focus() && ui.input(|state| state.key_pressed(egui::Key::Enter)))
                {
                    self.submit();
                }
            });
        });

        ctx.request_repaint_after(Duration::from_millis(400));
    }
}

fn selftest(data_dir: PathBuf) -> i32 {
    let connection = match client::read_connection(&data_dir) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    match client::snapshot(&connection) {
        Ok(value) => {
            println!("connected: {}", value.get("connected").and_then(Value::as_bool).unwrap_or(false));
            println!("modelConfigured: {}", value.get("modelConfigured").and_then(Value::as_bool).unwrap_or(false));
            println!("flows: {}", array_len(&value, "flows"));
            println!("tasks: {}", array_len(&value, "tasks"));
            println!("workers: {}", array_len(&value, "workers"));
            println!("usage: {}", array_len(&value, "usage"));
            for flow in value.get("flows").and_then(Value::as_array).map(|f| f.iter().rev().take(5).collect::<Vec<_>>()).unwrap_or_default() {
                println!(
                    "  {} | {}",
                    flow.get("type").and_then(Value::as_str).unwrap_or(""),
                    flow.get("label").and_then(Value::as_str).unwrap_or("")
                );
            }
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir = client::default_data_dir();
    let mut selftest_mode = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--data-dir" => {
                if let Some(value) = args.get(index + 1) {
                    data_dir = PathBuf::from(value);
                    index += 1;
                }
            }
            "--selftest" => selftest_mode = true,
            _ => {}
        }
        index += 1;
    }

    if selftest_mode {
        std::process::exit(selftest(data_dir));
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180.0, 780.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PotatoKing",
        options,
        Box::new(move |_cc| Ok(Box::new(Shell::new(data_dir)))),
    )
}
