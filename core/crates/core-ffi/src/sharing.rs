use crate::{fail, run, Core, Result, Terminal};
use std::sync::{Arc, Weak};
use web_clients::{GuestEvents, HostEvents, JoinedTerminal, Participant, SharedTerminal};

#[uniffi::export(with_foreign)]
pub trait SharingEvents: Send + Sync {
    /// Who watches, and which guest may type (`None`: you).
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>);
    /// Answer with [`Terminal::give_control`].
    fn control_requested(&self, guest: Participant);
    /// `reason` is empty if sharing was stopped on purpose.
    fn ended(&self, reason: Option<String>);
}

struct HostSide {
    terminal: Weak<Terminal>,
    events: Arc<dyn SharingEvents>,
}
impl HostEvents for HostSide {
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>) {
        self.events.participants(list, controller);
    }
    fn control_requested(&self, guest: Participant) {
        self.events.control_requested(guest);
    }
    fn input(&self, data: Vec<u8>) {
        if let Some(t) = self.terminal.upgrade() {
            t.type_text(data);
        }
    }
    fn ended(&self, reason: Option<String>) {
        if let Some(t) = self.terminal.upgrade() {
            t.end_share();
        }
        self.events.ended(reason);
    }
}

#[uniffi::export]
impl Terminal {
    /// Returns the invitation link. Whoever has it can watch; with `open_control` they can also take
    /// the keyboard without asking, one at a time.
    pub async fn start_sharing(self: Arc<Self>, open_control: bool, events: Arc<dyn SharingEvents>) -> Result<String> {
        run(async move {
            if let Some(s) = self.share() {
                return Ok(s.link().into());
            }
            let server = self.core().server()?;
            if !server.signed_in() {
                return fail("sign in to share a terminal");
            }
            let side = HostSide { terminal: Arc::downgrade(&self), events };
            let share = SharedTerminal::start(&server, self.title(), open_control, Arc::new(side)).await?;
            let link = share.link().to_owned();
            self.begin_share(share);
            Ok(link)
        })
        .await
    }
    pub fn stop_sharing(&self) {
        if let Some(s) = self.share() {
            s.stop();
        }
        self.end_share();
    }
    pub fn sharing_link(&self) -> Option<String> {
        self.share().map(|s| s.link().into())
    }
    /// Hands the keyboard to a guest, or back to you. Typing also takes it back.
    pub fn give_control(&self, guest: Option<u32>) {
        if let Some(s) = self.share() {
            s.give_control(guest);
        }
    }
    pub fn send_guest_away(&self, guest: u32) {
        if let Some(s) = self.share() {
            s.send_away(guest);
        }
    }
}

#[uniffi::export(with_foreign)]
pub trait WatchEvents: Send + Sync {
    fn welcome(&self, title: String);
    fn output(&self, data: Vec<u8>);
    /// The host's terminal size, to draw with.
    fn size(&self, columns: u16, rows: u16);
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>, me: u32);
    fn ended(&self, reason: Option<String>);
}
struct GuestSide(Arc<dyn WatchEvents>);
impl GuestEvents for GuestSide {
    fn welcome(&self, title: String) {
        self.0.welcome(title);
    }
    fn output(&self, data: Vec<u8>) {
        self.0.output(data);
    }
    fn size(&self, columns: u16, rows: u16) {
        self.0.size(columns, rows);
    }
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>, me: u32) {
        self.0.participants(list, controller, me);
    }
    fn ended(&self, reason: Option<String>) {
        self.0.ended(reason);
    }
}

#[derive(uniffi::Object)]
pub struct WatchedTerminal(Arc<JoinedTerminal>);

#[uniffi::export]
impl Core {
    /// Needs no account.
    pub async fn join_terminal(self: Arc<Self>, link: String, name: String, events: Arc<dyn WatchEvents>) -> Result<Arc<WatchedTerminal>> {
        run(async move { Ok(Arc::new(WatchedTerminal(JoinedTerminal::join(&link, &name, Arc::new(GuestSide(events))).await?))) }).await
    }
}
#[uniffi::export]
impl WatchedTerminal {
    /// Has an effect only while this guest is in control.
    pub fn write(&self, data: Vec<u8>) {
        self.0.input(data);
    }
    pub fn ask_control(&self) {
        self.0.ask_control();
    }
    pub fn give_back(&self) {
        self.0.give_back();
    }
    pub fn leave(&self) {
        self.0.leave();
    }
}
impl Drop for WatchedTerminal {
    fn drop(&mut self) {
        self.0.leave();
    }
}
