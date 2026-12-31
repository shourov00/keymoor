//! The hub inside an app that shows the web version in a window of its own.

use crate::{answer, serve, Config, Hub};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::PathBuf;

/// The browser keeps the vault under the address with this port, so another one would show an empty vault.
pub const PORT: u16 = 48484;

/// Port 0 takes any that is free.
pub fn listen(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
}

/// Starts it on threads of its own and returns the address that signs the window in. `version` is the app's,
/// for its updates. `failed` is told if it ends.
pub fn start(listener: TcpListener, data: PathBuf, web: PathBuf, version: &str, failed: impl FnOnce(String) + Send + 'static) -> Result<String, String> {
    #[cfg(feature = "here")]
    let _ = crate::here::update::VERSION.set(version.to_owned());
    #[cfg(not(feature = "here"))]
    let _ = version;
    if !web.join("index.html").is_file() {
        return Err(format!("Files are missing in {}. Install the app again.", web.display()));
    }
    let words = |e: std::io::Error| e.to_string();
    let local = listener.local_addr().map_err(words)?;
    let port = local.port();
    // Google signs people in on `localhost`, but not on 127.0.0.1.
    let config = Config { listen: String::new(), data, web, public_url: Some(format!("http://localhost:{port}")), relay_to_itself: Some(true), app: true };
    let hub = Hub::open(config, local).map_err(|e| match e {
        crate::Error::Internal(why) => why,
        e => e.to_string(),
    })?;
    let address = hub.sign_in_address();
    // Windows tries the IPv6 address of `localhost` first, and waits long when nobody answers there.
    let second = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))).ok();
    for l in second.iter().chain([&listener]) {
        l.set_nonblocking(true).map_err(words)?;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build().map_err(words)?;
    std::thread::spawn(move || {
        let end = runtime.block_on(async move {
            if let Some(l) = second.and_then(|l| tokio::net::TcpListener::from_std(l).ok()) {
                tokio::spawn(answer(hub.clone(), l));
            }
            serve(hub, tokio::net::TcpListener::from_std(listener)?).await
        });
        failed(end.err().map_or("the hub ended".into(), |e| e.to_string()));
    });
    Ok(address)
}
