use crate::connect::ConnectionPrompts;
use crate::{fail, Core, Result};
use async_trait::async_trait;
use net_ssh::{Connector, ForwardKind, ForwardRule, ForwardState, ForwardStats, SshConnection, Tunnel};
use std::sync::Arc;
use vault_model::{Kind, PortRule, RuleKind};

#[uniffi::export(with_foreign)]
pub trait TunnelEvents: Send + Sync {
    fn state(&self, state: ForwardState);
}

struct HostConnector {
    core: Arc<Core>,
    host_id: String,
    prompts: Arc<dyn ConnectionPrompts>,
}
#[async_trait]
impl Connector for HostConnector {
    async fn connect(&self) -> net_ssh::Result<SshConnection> {
        Ok(self.core.connection(&self.host_id, self.prompts.clone(), false).await?)
    }
}

/// A running port forward. Keeps itself going until stopped.
#[derive(uniffi::Object)]
pub struct PortTunnel(Tunnel);

#[uniffi::export]
impl Core {
    pub fn start_tunnel(self: Arc<Self>, rule_id: String, prompts: Arc<dyn ConnectionPrompts>, events: Arc<dyn TunnelEvents>) -> Result<Arc<PortTunnel>> {
        let Some(r) = self.store.find::<PortRule>(Kind::PortRule, &rule_id)? else { return fail("this rule no longer exists") };
        let r = r.value;
        let target = (r.target_host.trim().to_owned(), r.target_port);
        if r.kind != RuleKind::Dynamic && (target.0.is_empty() || target.1 == 0) {
            return fail("this rule has no destination");
        }
        let kind = match r.kind {
            RuleKind::Local => ForwardKind::Local { host: target.0, port: target.1 },
            RuleKind::Remote => ForwardKind::Remote { host: target.0, port: target.1 },
            RuleKind::Dynamic => ForwardKind::Dynamic,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let _rt = crate::runtime().enter();
        let connector = Arc::new(HostConnector { core: self, host_id: r.host_id, prompts });
        let tunnel = Tunnel::start(ForwardRule { kind, bind_address: r.bind_address, bind_port: r.bind_port }, connector);
        let mut watch = tunnel.watch();
        crate::start(async move {
            loop {
                let state = watch.borrow_and_update().clone();
                events.state(state);
                if watch.changed().await.is_err() {
                    break;
                }
            }
        });
        Ok(Arc::new(PortTunnel(tunnel)))
    }
}

#[uniffi::export]
impl PortTunnel {
    pub fn state(&self) -> ForwardState {
        self.0.state()
    }
    pub fn stats(&self) -> ForwardStats {
        self.0.stats()
    }
    pub fn last_error(&self) -> Option<String> {
        self.0.last_error()
    }
    /// To be called when the app comes back to the foreground.
    pub fn check(&self) {
        self.0.check();
    }
    pub fn stop(&self) {
        self.0.stop();
    }
}
impl Drop for PortTunnel {
    fn drop(&mut self) {
        self.0.stop();
    }
}
