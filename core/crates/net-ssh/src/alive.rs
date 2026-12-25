//! Dead-connection detection for the browser: the SSH library's own timers need the tokio runtime.

use crate::{rt, BoxStream};
use futures::FutureExt;
use std::future::Future;
use std::io::{Error, ErrorKind, Result};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;

const TRIES: u32 = 3;

type Waiting = Pin<Box<dyn Future<Output = ()> + Send + Sync>>;
/// Fails every read and write once it is cut, also those that hang.
struct Cuttable {
    stream: BoxStream,
    read: Waiting,
    write: Waiting,
}

pub struct Scissors(watch::Sender<bool>);

pub fn cuttable(stream: BoxStream) -> (BoxStream, Scissors) {
    let (tx, rx) = watch::channel(false);
    let wait = |mut rx: watch::Receiver<bool>| -> Waiting {
        Box::pin(async move {
            if rx.wait_for(|cut| *cut).await.is_err() {
                std::future::pending::<()>().await;
            }
        })
    };
    let (read, write) = (wait(rx.clone()), wait(rx));
    (Box::new(Cuttable { stream, read, write }), Scissors(tx))
}

fn check(cut: &mut Waiting, cx: &mut Context<'_>) -> Result<()> {
    match cut.poll_unpin(cx) {
        Poll::Ready(()) => Err(Error::new(ErrorKind::TimedOut, "the server stopped answering")),
        Poll::Pending => Ok(()),
    }
}
/// A finished future must not be polled again.
fn fuse(cut: &mut Waiting, r: Result<()>) -> Result<()> {
    if r.is_err() {
        *cut = Box::pin(std::future::ready(()));
    }
    r
}

impl AsyncRead for Cuttable {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<Result<()>> {
        let r = check(&mut self.read, cx);
        fuse(&mut self.read, r)?;
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}
impl AsyncWrite for Cuttable {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<Result<usize>> {
        let r = check(&mut self.write, cx);
        fuse(&mut self.write, r)?;
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        let r = check(&mut self.write, cx);
        fuse(&mut self.write, r)?;
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

pub fn watch<F, P>(every: Duration, scissors: Scissors, ping: F)
where
    F: Fn() -> Option<P> + Send + 'static,
    P: Future<Output = ()> + Send + 'static,
{
    rt::spawn(async move {
        let mut missed = 0;
        loop {
            rt::sleep(every).await;
            // The connection must not be kept open by this task, so it is looked up each time.
            let Some(ping) = ping() else { return };
            match rt::timeout(every, ping).await {
                Ok(()) => missed = 0,
                Err(_) => missed += 1,
            }
            if missed == TRIES {
                scissors.0.send_replace(true);
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn cut_streams_fail_even_while_waiting() {
        let (a, mut b) = tokio::io::duplex(8);
        let (mut a, scissors) = cuttable(Box::new(a));
        a.write_all(b"hi").await.unwrap();
        let mut two = [0; 2];
        b.read_exact(&mut two).await.unwrap();
        let waiting = tokio::spawn(async move {
            let e = a.read(&mut [0; 1]).await.unwrap_err();
            (e.kind(), a.write(b"x").await.unwrap_err().kind(), a.read(&mut [0; 1]).await.unwrap_err().kind())
        });
        tokio::task::yield_now().await;
        scissors.0.send_replace(true);
        assert_eq!(waiting.await.unwrap(), (ErrorKind::TimedOut, ErrorKind::TimedOut, ErrorKind::TimedOut));
    }

    #[tokio::test]
    async fn silence_cuts_and_answers_do_not() {
        let every = Duration::from_millis(5);
        let (_, silent) = cuttable(Box::new(tokio::io::duplex(8).0));
        let mut rx = silent.0.subscribe();
        watch(every, silent, || Some(std::future::pending()));
        rt::timeout(Duration::from_secs(5), rx.wait_for(|c| *c)).await.unwrap().unwrap();

        let (_, fine) = cuttable(Box::new(tokio::io::duplex(8).0));
        let mut rx = fine.0.subscribe();
        let left = std::sync::atomic::AtomicU32::new(10);
        watch(every, fine, move || (left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) > 0).then_some(async {}));
        assert!(rx.wait_for(|c| *c).await.is_err());
    }
}
