use crate::client;
use potatoking_engine::engine::Engine;
use potatoking_engine::ipc;
use potatoking_engine::store::Store;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static ENGINE_STARTED: OnceLock<()> = OnceLock::new();

fn spawn_embedded(data_dir: PathBuf) {
    ENGINE_STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("potatoking-engine".to_string())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        eprintln!("cannot create engine runtime: {error}");
                        return;
                    }
                };
                runtime.block_on(async move {
                    let store = match Store::open(&data_dir) {
                        Ok(store) => store,
                        Err(error) => {
                            eprintln!("cannot open engine store: {error}");
                            return;
                        }
                    };
                    let engine = Engine::new(store, data_dir.clone());
                    let started = match ipc::serve(engine.clone(), &data_dir, 0).await {
                        Ok(started) => started,
                        Err(error) => {
                            eprintln!("cannot start engine listener: {error}");
                            return;
                        }
                    };
                    println!("PotatoKing engine ready on 127.0.0.1:{}", started.0.port());
                    let watchdog = engine.clone();
                    let heartbeat = tokio::spawn(async move {
                        loop {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            watchdog.heartbeat();
                        }
                    });
                    loop {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        if engine.stopping() {
                            break;
                        }
                    }
                    heartbeat.abort();
                    let _ = started.1.send(());
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let _ = std::fs::remove_file(data_dir.join("connection.json"));
                });
            })
            .expect("cannot spawn engine thread");
    });
}

pub fn ensure(data_dir: &Path) -> Result<client::Connection, String> {
    std::fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    if let Ok(connection) = client::read_connection(data_dir) {
        if client::snapshot(&connection).is_ok() {
            return Ok(connection);
        }
    }
    spawn_embedded(data_dir.to_path_buf());
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut last_error = "engine is starting".to_string();
    while Instant::now() < deadline {
        match client::read_connection(data_dir) {
            Ok(connection) => match client::snapshot(&connection) {
                Ok(_) => return Ok(connection),
                Err(error) => last_error = error,
            },
            Err(error) => last_error = error,
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Err(last_error)
}
