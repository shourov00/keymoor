use crate::page::{Link, Prompts};
use crate::{core_error, failed, json, parse, Engine, JsResult};
use core_ffi::{Inspector, LogEvents, SampleEvents, Watch};
use insight::*;
use serde::Deserialize;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

struct Told(Link);
impl SampleEvents for Told {
    fn facts(&self, f: ServerFacts) {
        self.0.tell("facts", &f);
    }
    fn sample(&self, s: Sample) {
        self.0.tell("sample", &s);
    }
    fn ended(&self, problem: Option<String>) {
        self.0.tell("ended", &problem);
    }
}
impl LogEvents for Told {
    fn lines(&self, l: Vec<LogLine>) {
        self.0.tell("lines", &l);
    }
    fn notice(&self, text: String) {
        self.0.tell("notice", &text);
    }
    fn ended(&self, problem: Option<String>) {
        self.0.tell("ended", &problem);
    }
}

pub struct Inspecting {
    inspector: Arc<Inspector>,
    watch: Option<Arc<Watch>>,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
    Root { on: bool },
    Logs,
    Search { source: LogSource, text: String, lines: u32 },
    Web { source: LogSource, minutes: Option<u32> },
    Logins { minutes: u32 },
    Inventory,
    Containers,
    Service { name: String, action: PowerAction },
    Container { name: String, action: PowerAction },
    End { pid: u32, force: bool },
    Report {
        url: Option<String>,
        #[serde(default)]
        security: bool,
    },
    Security,
    SecurityQuick,
    Fix { fix: Fix },
    Block { address: String },
    Unblock { address: String },
    WazuhInstall {
        manager: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        password: String,
        #[serde(default)]
        version: String,
    },
    WazuhRemove,
    Hub,
    HubAccess,
    HubRemove,
    Machines,
    /// The other one is an open inspector too: of the machine.
    LinkMachine { machine: u32 },
    InviteMachine,
    EndInvitation { id: String },
    ApproveMachine { asking: AskingMachine },
    SaveMachine { machine: LinkedMachine },
    DropMachine { machine: LinkedMachine },
    CloseMachines,
}

#[wasm_bindgen]
impl Engine {
    /// `id` is where questions are asked and samples arrive.
    pub fn inspect(&self, id: u32, host_id: String) {
        let inspector = self.core.clone().inspect(host_id, Arc::new(Prompts::new(&self.page, id)));
        self.inspectors.borrow_mut().insert(id, Inspecting { inspector, watch: None });
    }
    pub(crate) fn inspector(&self, id: u32) -> JsResult<Arc<Inspector>> {
        self.inspectors.borrow().get(&id).map(|i| i.inspector.clone()).ok_or_else(|| failed("this server is closed"))
    }
    /// Starts live numbers, or changes how often they come. Nothing pauses them.
    pub fn sample(&self, id: u32, seconds: Option<f64>) -> JsResult<()> {
        let mut all = self.inspectors.borrow_mut();
        let i = all.get_mut(&id).ok_or_else(|| failed("this server is closed"))?;
        match (&i.watch, seconds) {
            (Some(w), s) => w.set_interval(s),
            (None, Some(s)) => i.watch = Some(i.inspector.clone().watch(s, Arc::new(Told(Link::new(&self.page, id))))),
            (None, None) => {}
        }
        Ok(())
    }
    /// After live numbers ended, so that they can start again.
    pub fn sample_again(&self, id: u32) {
        if let Some(i) = self.inspectors.borrow_mut().get_mut(&id) {
            i.watch = None;
        }
    }
    /// Lines arrive under `log`.
    pub fn follow_log(&self, id: u32, log: u32, source: &str, lines: u32) -> JsResult<()> {
        let w = self.inspector(id)?.follow_log(parse(source)?, lines, Arc::new(Told(Link::new(&self.page, log))));
        self.logs.borrow_mut().insert(log, w);
        Ok(())
    }
    pub fn close_log(&self, log: u32) {
        if let Some(w) = self.logs.borrow_mut().remove(&log) {
            w.stop();
        }
    }
    pub fn close_inspector(&self, id: u32) {
        if let Some(w) = self.inspectors.borrow_mut().remove(&id).and_then(|i| i.watch) {
            w.stop();
        }
    }
    pub async fn inspector_do(&self, id: u32, op: String) -> JsResult<String> {
        let i = self.inspector(id)?;
        let done = match parse(&op)? {
            Op::Root { on: true } => return i.become_root().await.map_err(core_error).map(|()| "null".into()),
            Op::Root { on: false } => {
                i.give_up_root();
                return Ok("null".into());
            }
            Op::Logs => return json(&i.logs().await.map_err(core_error)?),
            Op::Search { source, text, lines } => return json(&i.search_log(source, text, lines).await.map_err(core_error)?),
            Op::Web { source, minutes } => return json(&i.web_report(source, minutes).await.map_err(core_error)?),
            Op::Logins { minutes } => return json(&i.login_report(minutes).await.map_err(core_error)?),
            Op::Inventory => return json(&i.inventory().await.map_err(core_error)?),
            Op::Containers => return json(&i.containers().await.map_err(core_error)?),
            Op::Security => return json(&i.security().await.map_err(core_error)?),
            Op::SecurityQuick => return json(&i.security_quick().await.map_err(core_error)?),
            Op::Hub => return json(&i.hub().await.map_err(core_error)?),
            Op::HubAccess => return json(&i.hub_access().await.map_err(core_error)?),
            Op::Machines => return json(&i.machines().await.map_err(core_error)?),
            Op::LinkMachine { machine } => return json(&i.link_machine(self.inspector(machine)?).await.map_err(core_error)?),
            Op::InviteMachine => return json(&i.invite_machine().await.map_err(core_error)?),
            Op::ApproveMachine { asking } => return json(&i.approve_machine(asking).await.map_err(core_error)?),
            Op::SaveMachine { machine } => return json(&i.save_machine(machine).map_err(core_error)?),
            Op::EndInvitation { id } => i.end_invitation(id).await,
            Op::DropMachine { machine } => i.drop_machine(machine).await,
            Op::CloseMachines => i.close_machines().await,
            Op::HubRemove => i.remove_hub().await,
            Op::Fix { fix } => i.fix_security(fix).await,
            Op::Block { address } => i.block_address(address).await,
            Op::Unblock { address } => i.unblock_address(address).await,
            Op::WazuhInstall { manager, name, password, version } => i.wazuh_install(manager, name, password, version).await,
            Op::WazuhRemove => i.wazuh_remove().await,
            Op::Service { name, action } => i.change_service(name, action).await,
            Op::Container { name, action } => i.change_container(name, action).await,
            Op::End { pid, force } => i.end_process(pid, force).await,
            Op::Report { url, security } => i.report_to(url, security).await,
        };
        done.map_err(core_error).map(|()| "null".into())
    }
}
