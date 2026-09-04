//! Standalone Taskitty localhost API. Run it in the background when the
//! desktop application is not open.

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("token") {
        if let Err(error) = taskitty_lib::api::print_token() { eprintln!("{error}"); std::process::exit(1); }
        return;
    }
    let port = args.windows(2).find(|pair| pair[0] == "--port").and_then(|pair| pair[1].parse().ok())
        .unwrap_or_else(taskitty_lib::api::default_port);
    if let Err(error) = taskitty_lib::api::serve(port).await { eprintln!("taskitty-api: {error}"); std::process::exit(1); }
}
