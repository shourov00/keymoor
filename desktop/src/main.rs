//! Kodescape Shell for Windows and Linux: the web version in a window of its own, served by a hub inside the same program.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod place;
mod system;

use std::error::Error;
use std::io::{Read, Write};
use hub::embed::{listen, start, PORT};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::{Icon, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const NAME: &str = "Kodescape Shell";
const APP: &str = if cfg!(windows) { "windows" } else { "linux" };

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("--check") => check(args.get(1).map(PathBuf::from)),
        _ => run(),
    };
    if let Err(e) = done {
        system::complain(NAME, &e.to_string());
        std::process::exit(1);
    }
}

fn data() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("KODESCAPE_DATA") {
        return Ok(d.into());
    }
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let folder = if cfg!(windows) { of("LOCALAPPDATA").map(|d| d.join(NAME)) } else { of("XDG_DATA_HOME").or_else(|| Some(of("HOME")?.join(".local/share"))).map(|d| d.join("kodescape-shell")) };
    Ok(folder.ok_or("your user folder was not found")?)
}
/// Next to the program, or where Linux packages put it.
fn web() -> Result<PathBuf> {
    if let Some(w) = std::env::var_os("KODESCAPE_WEB") {
        return Ok(w.into());
    }
    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or("the program's folder was not found")?;
    let near = folder.join("web");
    Ok(if near.is_dir() { near } else { folder.join("../share/kodescape-shell/web") })
}

/// Starts the hub and returns the address that signs the window in.
fn serve(listener: TcpListener) -> Result<String> {
    Ok(start(listener, data()?.join("hub"), web()?, |why| {
        system::complain(NAME, &why);
        std::process::exit(1);
    })?)
}

fn ask(port: u16, path: &str) -> std::io::Result<String> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(3))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n")?;
    let mut answer = vec![];
    s.read_to_end(&mut answer)?;
    Ok(String::from_utf8_lossy(&answer).into_owned())
}

/// `--check result.txt`: whether everything but the window works, for the build.
fn check(result: Option<PathBuf>) -> Result<()> {
    let listener = listen(0)?;
    let port = listener.local_addr()?.port();
    serve(listener)?;
    let (health, page) = (ask(port, "/api/health")?, ask(port, "/")?);
    let ok = health.ends_with("ok") && page.contains("<title>Kodescape Shell</title>");
    if let Some(f) = result {
        std::fs::write(f, format!("{}\n{}\n", if ok { "ok" } else { "failed" }, page.lines().next().unwrap_or_default()))?;
    }
    if ok { Ok(()) } else { Err("the page is not served".into()) }
}

fn outside(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that_detached(url);
    }
}

fn run() -> Result<()> {
    let listener = match listen(PORT) {
        Ok(l) => l,
        Err(_) if ask(PORT, "/api/health").is_ok_and(|a| a.ends_with("ok")) => {
            system::bring_forward(NAME);
            return Ok(());
        }
        Err(e) => return Err(format!("Another program uses port {PORT} on this computer, which {NAME} needs. ({e})").into()),
    };
    let address = serve(listener)?;
    let folder = data()?;
    let place = place::Place::read(&folder);

    let events = EventLoop::new();
    let picture = image()?;
    let window = place.apply(WindowBuilder::new().with_title(NAME).with_window_icon(Some(picture)).with_background_color((20, 21, 25, 255))).build(&events)?;
    let mut context = WebContext::new(Some(folder.join("window")));
    let own = format!("http://localhost:{PORT}/");
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color((20, 21, 25, 255))
        .with_url(&address)
        .with_clipboard(true)
        .with_devtools(cfg!(debug_assertions))
        .with_initialization_script(format!("window.kodescape = {{ app: '{APP}' }};"))
        .with_navigation_handler(move |url| {
            let ours = url.starts_with(&own) || url.starts_with("blob:") || url == "about:blank";
            if !ours {
                outside(&url);
            }
            ours
        })
        .with_new_window_req_handler(|url, _| {
            outside(&url);
            NewWindowResponse::Deny
        });
    #[cfg(target_os = "linux")]
    let view = view.with_download_started_handler(|_, to| {
        *to = system::free_name(&system::downloads(), to);
        true
    });
    #[cfg(not(target_os = "linux"))]
    let view = view.build(&window);
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        view.build_gtk(window.default_vbox().ok_or("the window has no room for the page")?)
    };
    let view = view.map_err(|e| format!("The window could not be made. {}\n\n{e}", system::NEEDS))?;

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        // Kept for as long as the window.
        let _ = &view;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            place::Place::of(&window).write(&folder);
            *flow = ControlFlow::Exit;
        }
    });
}

fn image() -> Result<Icon> {
    const SIDE: u32 = 64;
    Ok(Icon::from_rgba(include_bytes!("../icon-64.rgba").to_vec(), SIDE, SIDE)?)
}
