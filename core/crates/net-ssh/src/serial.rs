use crate::pty::pty_pair;
use crate::{NetError, PtyEvent, PtyInput, PtyStream, Result};
use serialport::{DataBits, FlowControl, Parity, StopBits};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct SerialOptions {
    pub device: String,
    pub baud: u32,
    /// 5 to 8.
    pub data_bits: u8,
    /// `none`, `even` or `odd`.
    pub parity: String,
    /// 1 or 2.
    pub stop_bits: u8,
    /// `none`, `software` or `hardware`.
    pub flow_control: String,
}

pub fn serial_ports() -> Vec<String> {
    let mut v: Vec<_> = serialport::available_ports().unwrap_or_default().into_iter().map(|p| p.port_name).collect();
    // On a Mac every port appears twice; the `cu.` one is right for calling out.
    v.retain(|p| !p.starts_with("/dev/tty."));
    v.sort();
    v
}

pub fn open_serial(o: &SerialOptions) -> Result<PtyStream> {
    let bad = |what: &str| NetError::Other(format!("unknown serial setting: {what}"));
    let mut port = serialport::new(&o.device, o.baud)
        .data_bits(match o.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            8 => DataBits::Eight,
            _ => return Err(bad("data bits")),
        })
        .parity(match o.parity.as_str() {
            "none" => Parity::None,
            "even" => Parity::Even,
            "odd" => Parity::Odd,
            p => return Err(bad(p)),
        })
        .stop_bits(match o.stop_bits {
            1 => StopBits::One,
            2 => StopBits::Two,
            _ => return Err(bad("stop bits")),
        })
        .flow_control(match o.flow_control.as_str() {
            "none" => FlowControl::None,
            "software" => FlowControl::Software,
            "hardware" => FlowControl::Hardware,
            f => return Err(bad(f)),
        })
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| NetError::Connect(o.device.clone(), e.to_string()))?;
    let mut writer = port.try_clone().map_err(|e| NetError::Other(e.to_string()))?;

    let (stream, (mut input, output)) = pty_pair();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let mut buf = [0; 4096];
        while !stopped.load(Ordering::Relaxed) {
            match port.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    if output.blocking_send(PtyEvent::Data(buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
                Err(e) => {
                    let _ = output.blocking_send(PtyEvent::Lost(format!("the device was disconnected ({e})")));
                    return;
                }
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(m) = input.blocking_recv() {
            let r = match m {
                PtyInput::Data(d) => writer.write_all(&d),
                PtyInput::Break => {
                    let _ = writer.set_break();
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = writer.clear_break();
                    Ok(())
                }
                PtyInput::Resize(_) => Ok(()),
                PtyInput::Close => break,
            };
            if r.is_err_and(|e| e.kind() != ErrorKind::TimedOut) {
                break;
            }
        }
        stop.store(true, Ordering::Relaxed);
    });
    Ok(stream)
}
