//! A web page cannot listen on ports, so a server's forwarded connections are always refused.

use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};

pub(crate) enum RemoteTarget {}
impl RemoteTarget {
    pub fn serve(self: Arc<Self>, _: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {}
}
#[derive(Default)]
pub(crate) struct RemoteForwards(());
impl RemoteForwards {
    pub fn find(&self, _: &str, _: u32) -> Option<Arc<RemoteTarget>> {
        None
    }
}
