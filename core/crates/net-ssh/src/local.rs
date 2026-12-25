//! A shell on this Mac. Only in builds that run outside the App Store sandbox.

use crate::pty::pty_pair;
use crate::{NetError, PtyEvent, PtyInput, PtySize, PtyStream, Result};
use portable_pty::{native_pty_system, CommandBuilder};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct LocalOptions {
    /// The login shell when empty.
    pub program: Option<String>,
    pub args: Vec<String>,
    pub directory: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub size: PtySize,
}

fn size(z: PtySize) -> portable_pty::PtySize {
    portable_pty::PtySize { rows: z.rows, cols: z.cols, pixel_width: z.pixel_width, pixel_height: z.pixel_height }
}

pub fn open_local(o: &LocalOptions) -> Result<PtyStream> {
    let err = |e: anyhow::Error| NetError::Other(e.to_string());
    let pair = native_pty_system().openpty(size(o.size)).map_err(err)?;
    let mut cmd = match &o.program {
        Some(p) => {
            let mut c = CommandBuilder::new(p);
            c.args(&o.args);
            c
        }
        None => CommandBuilder::new_default_prog(),
    };
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    for (k, v) in &o.env {
        cmd.env(k, v);
    }
    if let Some(d) = o.directory.clone().or_else(|| std::env::var_os("HOME").map(PathBuf::from)) {
        cmd.cwd(d);
    }
    let mut child = pair.slave.spawn_command(cmd).map_err(err)?;
    drop(pair.slave);
    let mut killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader().map_err(err)?;
    let mut writer = pair.master.take_writer().map_err(err)?;
    let master = pair.master;

    let (stream, (mut input, output)) = pty_pair();
    let out = output.clone();
    let (drained_tx, drained) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _done = drained_tx;
        let mut buf = [0; 64 * 1024];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            if out.blocking_send(PtyEvent::Data(buf[..n].to_vec())).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(m) = input.blocking_recv() {
            match m {
                PtyInput::Data(d) => {
                    if writer.write_all(&d).and_then(|_| writer.flush()).is_err() {
                        break;
                    }
                }
                PtyInput::Resize(z) => {
                    let _ = master.resize(size(z));
                }
                PtyInput::Break => {}
                PtyInput::Close => break,
            }
        }
        let _ = killer.kill();
    });
    std::thread::spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        // Let the last output through, but do not wait for background jobs that keep the terminal.
        let _ = drained.recv_timeout(Duration::from_millis(500));
        let _ = output.blocking_send(PtyEvent::Exit { code, signal: None });
    });
    Ok(stream)
}

