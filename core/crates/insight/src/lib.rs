//! Only builds commands and reads their output. Nothing is installed; needs Linux and a POSIX shell.

mod agent;
mod guard;
mod hub;
mod inventory;
mod lines;
mod link;
mod logins;
mod sample;
mod sources;
mod time;
mod wazuh;
mod web;

pub use agent::{install_agent, remove_agent};
pub use guard::*;
pub use hub::*;
pub use inventory::*;
pub use lines::{LineReader, LogField, LogLevel, LogLine, LogStream};
pub use link::*;
pub use logins::*;
pub use sample::*;
pub use sources::*;
pub use wazuh::*;
pub use web::*;

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Cuts bytes into lines. What is left at the end comes out of [`Lines::rest`].
#[derive(Default)]
pub struct Lines(Vec<u8>);
impl Lines {
    /// Longer lines are cut off: nobody reads them, and a binary file has no line ends at all.
    const LONGEST: usize = 64 * 1024;
    pub fn feed(&mut self, mut data: &[u8], mut line: impl FnMut(&str)) {
        while let Some(end) = data.iter().position(|b| *b == b'\n') {
            let (now, later) = (&data[..end], &data[end + 1..]);
            if self.0.is_empty() {
                line(String::from_utf8_lossy(&now[..now.len().min(Self::LONGEST)]).trim_end_matches('\r'));
            } else {
                self.keep(now);
                line(String::from_utf8_lossy(&self.0).trim_end_matches('\r'));
                self.0.clear();
            }
            data = later;
        }
        self.keep(data);
    }
    fn keep(&mut self, data: &[u8]) {
        let room = Self::LONGEST.saturating_sub(self.0.len());
        self.0.extend_from_slice(&data[..data.len().min(room)]);
    }
    pub fn rest(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.0);
        (!rest.is_empty()).then(|| String::from_utf8_lossy(&rest).into_owned())
    }
}

pub struct Unpacked<F: FnMut(&str)> {
    start: Vec<u8>,
    unpack: Option<flate2::write::MultiGzDecoder<ToLines<F>>>,
    plain: Option<ToLines<F>>,
    /// Bytes after unpacking.
    pub size: u64,
}
struct ToLines<F: FnMut(&str)>(Lines, F, u64);
impl<F: FnMut(&str)> std::io::Write for ToLines<F> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.feed(data, &mut self.1);
        self.2 += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<F: FnMut(&str)> Unpacked<F> {
    pub fn new(line: F) -> Self {
        Self { start: vec![], unpack: None, plain: Some(ToLines(Lines::default(), line, 0)), size: 0 }
    }
    pub fn feed(&mut self, data: &[u8]) -> std::io::Result<()> {
        if self.start.len() >= 2 {
            return self.write(data);
        }
        self.start.extend_from_slice(data);
        if self.start.len() < 2 {
            return Ok(());
        }
        let start = self.start.clone();
        self.start.truncate(2);
        if start.starts_with(&[0x1f, 0x8b]) {
            self.unpack = self.plain.take().map(flate2::write::MultiGzDecoder::new);
        }
        self.write(&start)
    }
    fn write(&mut self, data: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        if let Some(u) = &mut self.unpack {
            u.write_all(data)?;
            self.size = u.get_ref().2;
        } else if let Some(p) = &mut self.plain {
            p.write_all(data)?;
            self.size = p.2;
        }
        Ok(())
    }
    pub fn finish(mut self) {
        // Cut off or damaged: what came before still counts.
        let to = match &mut self.unpack {
            Some(u) => {
                let _ = u.try_finish();
                Some(u.get_mut())
            }
            None => self.plain.as_mut(),
        };
        let Some(to) = to else { return };
        if self.start.len() == 1 {
            to.0.keep(&self.start);
        }
        if let Some(rest) = to.0.rest() {
            (to.1)(&rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unpacks_and_cuts_lines() {
        let text = "one\r\ntwo\n\nthr\u{e9}e";
        let mut z = flate2::write::GzEncoder::new(vec![], Default::default());
        z.write_all(text.as_bytes()).unwrap();
        let packed = z.finish().unwrap();
        for (data, step) in [(text.as_bytes(), 1), (text.as_bytes(), 100), (&packed[..], 1), (&packed[..], 7)] {
            let mut got = vec![];
            let mut u = Unpacked::new(|l: &str| got.push(l.to_owned()));
            data.chunks(step).for_each(|c| u.feed(c).unwrap());
            assert_eq!(u.size, text.len() as u64);
            u.finish();
            assert_eq!(got, ["one", "two", "", "thr\u{e9}e"]);
        }
        let mut got = 0;
        let mut u = Unpacked::new(|l: &str| got += l.len());
        u.feed(b"x").unwrap();
        u.finish();
        assert_eq!(got, 1);
    }
}
