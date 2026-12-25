#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).init();
    let config = hub::Config::from_env()?;
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    let local = listener.local_addr()?;
    let app = hub::Hub::open(config, local)?;
    // What a service prints is kept in the system's log, where the key does not belong.
    if std::env::var("HUB_SHOW_KEY").as_deref() != Ok("0") {
        println!("\nOpen this address in your browser. It signs the browser in; keep it to yourself:\n\n    {}\n", app.sign_in_address());
    }
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        r = hub::serve(app, listener) => r?,
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    Ok(())
}
