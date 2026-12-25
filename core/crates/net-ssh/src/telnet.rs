use crate::pty::pty_pair;
use crate::transport::dial;
use crate::{ProxySpec, PtyEvent, PtyInput, PtySize, PtyStream, Result};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Debug)]
pub struct TelnetOptions {
    pub address: String,
    pub port: u16,
    pub proxy: Option<ProxySpec>,
    pub term: String,
    pub size: PtySize,
    pub timeout: Duration,
}

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const BRK: u8 = 243;
const SE: u8 = 240;
const BINARY: u8 = 0;
const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const NAWS: u8 = 31;

#[derive(Default)]
enum Parse {
    #[default]
    Data,
    Iac,
    Option(u8),
    Sub(Vec<u8>),
    SubIac(Vec<u8>),
}

struct Telnet {
    parse: Parse,
    term: String,
    size: PtySize,
    naws: bool,
    /// Options already agreed for each side, to never answer the same request twice (a loop).
    ours: [bool; 256],
    theirs: [bool; 256],
    after_cr: bool,
}

impl Telnet {
    fn new(term: String, size: PtySize) -> Self {
        Self { parse: Parse::Data, term, size, naws: false, ours: [false; 256], theirs: [false; 256], after_cr: false }
    }

    fn window(&self) -> Vec<u8> {
        let mut m = vec![IAC, SB, NAWS];
        for b in self.size.cols.to_be_bytes().into_iter().chain(self.size.rows.to_be_bytes()) {
            m.push(b);
            if b == IAC {
                m.push(IAC);
            }
        }
        m.extend([IAC, SE]);
        m
    }

    fn receive(&mut self, input: &[u8], out: &mut Vec<u8>, reply: &mut Vec<u8>) {
        for &b in input {
            self.parse = match std::mem::take(&mut self.parse) {
                Parse::Data if b == IAC => Parse::Iac,
                Parse::Data => {
                    // CR NUL is a plain carriage return.
                    if !(b == 0 && self.after_cr) {
                        out.push(b);
                    }
                    self.after_cr = b == b'\r';
                    Parse::Data
                }
                Parse::Iac => match b {
                    IAC => {
                        out.push(IAC);
                        Parse::Data
                    }
                    WILL | WONT | DO | DONT => Parse::Option(b),
                    SB => Parse::Sub(vec![]),
                    _ => Parse::Data,
                },
                Parse::Option(verb) => {
                    self.negotiate(verb, b, reply);
                    Parse::Data
                }
                Parse::Sub(s) if b == IAC => Parse::SubIac(s),
                Parse::Sub(mut s) => {
                    if s.len() < 4096 {
                        s.push(b);
                    }
                    Parse::Sub(s)
                }
                Parse::SubIac(mut s) => match b {
                    IAC => {
                        s.push(IAC);
                        Parse::Sub(s)
                    }
                    SE => {
                        if s == [TTYPE, 1] {
                            reply.extend([IAC, SB, TTYPE, 0]);
                            reply.extend(self.term.bytes().filter(|b| *b != IAC));
                            reply.extend([IAC, SE]);
                        }
                        Parse::Data
                    }
                    _ => Parse::Sub(s),
                },
            };
        }
    }

    fn negotiate(&mut self, verb: u8, option: u8, reply: &mut Vec<u8>) {
        let o = option as usize;
        match verb {
            DO => {
                let yes = matches!(option, TTYPE | NAWS | SGA | BINARY);
                if yes && !self.ours[o] {
                    self.ours[o] = true;
                    reply.extend([IAC, WILL, option]);
                    if option == NAWS {
                        self.naws = true;
                        reply.extend(self.window());
                    }
                } else if !yes {
                    reply.extend([IAC, WONT, option]);
                }
            }
            DONT if std::mem::take(&mut self.ours[o]) => {
                self.naws &= option != NAWS;
                reply.extend([IAC, WONT, option]);
            }
            WILL => {
                let yes = matches!(option, ECHO | SGA | BINARY);
                if yes && !self.theirs[o] {
                    self.theirs[o] = true;
                    reply.extend([IAC, DO, option]);
                } else if !yes {
                    reply.extend([IAC, DONT, option]);
                }
            }
            WONT if std::mem::take(&mut self.theirs[o]) => reply.extend([IAC, DONT, option]),
            _ => {}
        }
    }

    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() + 8);
        for &b in data {
            out.push(b);
            match b {
                IAC => out.push(IAC),
                b'\r' if !self.ours[BINARY as usize] => out.push(0),
                _ => {}
            }
        }
        out
    }
}

pub async fn open_telnet(o: &TelnetOptions) -> Result<PtyStream> {
    let s = dial(&o.address, o.port, o.proxy.as_ref(), o.timeout).await?;
    let (mut r, mut w) = tokio::io::split(s);
    let (stream, (mut input, output)) = pty_pair();
    let mut t = Telnet::new(o.term.clone(), o.size);
    crate::rt::spawn(async move {
        let mut buf = vec![0; 32 * 1024];
        let end = loop {
            tokio::select! {
                n = r.read(&mut buf) => match n {
                    Ok(0) => break PtyEvent::Exit { code: None, signal: None },
                    Err(e) => break PtyEvent::Lost(e.to_string()),
                    Ok(n) => {
                        let (mut out, mut reply) = (vec![], vec![]);
                        t.receive(&buf[..n], &mut out, &mut reply);
                        if !reply.is_empty() && w.write_all(&reply).await.is_err() {
                            break PtyEvent::Lost("the server closed it".into());
                        }
                        if !out.is_empty() && output.send(PtyEvent::Data(out)).await.is_err() {
                            return;
                        }
                    }
                },
                m = input.recv() => {
                    let bytes = match m {
                        Some(PtyInput::Data(d)) => t.encode(&d),
                        Some(PtyInput::Resize(z)) => { t.size = z; if t.naws { t.window() } else { continue } }
                        Some(PtyInput::Break) => vec![IAC, BRK],
                        Some(PtyInput::Close) | None => { let _ = w.shutdown().await; return }
                    };
                    if let Err(e) = w.write_all(&bytes).await { break PtyEvent::Lost(e.to_string()) }
                }
            }
        };
        let _ = output.send(end).await;
    });
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_and_filters() {
        let mut t = Telnet::new("xterm".into(), PtySize { cols: 255, rows: 40, ..Default::default() });
        let (mut out, mut reply) = (vec![], vec![]);
        // Split in the middle of a command, as the network may do.
        t.receive(&[b'a', IAC], &mut out, &mut reply);
        t.receive(&[DO, NAWS, IAC, WILL, ECHO, IAC, DO, 39, b'b', IAC, IAC, b'\r', 0, b'\n'], &mut out, &mut reply);
        assert_eq!(out, [b'a', b'b', IAC, b'\r', b'\n']);
        assert_eq!(
            reply,
            [IAC, WILL, NAWS, IAC, SB, NAWS, 0, 255, 255, 0, 40, IAC, SE, IAC, DO, ECHO, IAC, WONT, 39]
        );
        reply.clear();
        t.receive(&[IAC, DO, NAWS, IAC, WILL, ECHO], &mut out, &mut reply);
        assert!(reply.is_empty(), "agreeing twice would loop forever");
        t.receive(&[IAC, SB, TTYPE, 1, IAC, SE], &mut out, &mut reply);
        assert_eq!(reply, [&[IAC, SB, TTYPE, 0][..], b"xterm", &[IAC, SE]].concat());
        assert_eq!(t.encode(&[b'\r', IAC]), [b'\r', 0, IAC, IAC]);
    }
}
