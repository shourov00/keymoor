//! In the browser there is one thread and no tokio runtime, so tasks and timers differ there.

use std::future::Future;
use std::time::Duration;

pub use web_time::Instant;

#[derive(Debug)]
pub struct Elapsed;

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;

    pub struct Task(tokio::task::JoinHandle<()>);
    impl Task {
        pub fn abort(&self) {
            self.0.abort();
        }
    }
    pub fn spawn(f: impl Future<Output = ()> + Send + 'static) -> Task {
        Task(tokio::spawn(f))
    }
    pub async fn sleep(d: Duration) {
        tokio::time::sleep(d).await;
    }
    pub async fn timeout<T>(d: Duration, f: impl Future<Output = T>) -> Result<T, Elapsed> {
        tokio::time::timeout(d, f).await.map_err(|_| Elapsed)
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use futures::future::{abortable, AbortHandle};
    use send_wrapper::SendWrapper;

    pub struct Task(AbortHandle);
    impl Task {
        pub fn abort(&self) {
            self.0.abort();
        }
    }
    pub fn spawn(f: impl Future<Output = ()> + 'static) -> Task {
        let (f, handle) = abortable(f);
        wasm_bindgen_futures::spawn_local(async move {
            let _ = f.await;
        });
        Task(handle)
    }
    pub fn sleep(d: Duration) -> impl Future<Output = ()> + Send {
        // Never leaves this thread: there is no other.
        SendWrapper::new(gloo_timers::future::TimeoutFuture::new(d.as_millis().min(i32::MAX as u128) as u32))
    }
    pub async fn timeout<T>(d: Duration, f: impl Future<Output = T>) -> Result<T, Elapsed> {
        tokio::select! {
            biased;
            r = f => Ok(r),
            _ = sleep(d) => Err(Elapsed),
        }
    }
}
pub use imp::*;
