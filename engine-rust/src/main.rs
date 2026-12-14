use std::sync::Arc;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = potatoking_engine::cli::run(args).await;
    std::process::exit(code);
}

#[allow(dead_code)]
fn keep(_: Arc<()>) {}
