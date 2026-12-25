//! The hub as it runs inside an app, for the tests of its page: `Config::app` cannot be set from outside.

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = hub::Config { app: true, ..hub::Config::from_env()? };
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    let app = hub::Hub::open(config, listener.local_addr()?)?;
    println!("{}", app.sign_in_address());
    Ok(hub::serve(app, listener).await?)
}
