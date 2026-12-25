//! Terminals cannot be shared from a web page yet; there is never one of these.

pub enum SharedTerminal {}
impl SharedTerminal {
    pub fn output(&self, _: &[u8]) {
        match *self {}
    }
    pub fn resize(&self, _: u16, _: u16) {
        match *self {}
    }
    pub fn take_control(&self) {
        match *self {}
    }
}
