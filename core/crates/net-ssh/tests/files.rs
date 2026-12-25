//! Every path these tests write or delete is inside a temporary folder made by the test itself.
mod common;
use common::*;
use net_ssh::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Quiet;
impl TransferObserver for Quiet {}

fn bytes(n: usize) -> Vec<u8> {
    let mut x = 1u32;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 24) as u8
        })
        .collect()
}
async fn copy(from: Endpoint, to: Endpoint, c: Conflict) -> Result<TransferReport> {
    copy_between(from, to, c, Default::default(), Arc::new(Quiet)).await
}
fn parts(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
    names.filter(|n| n.ends_with(".part")).collect()
}
fn chmod(p: impl AsRef<Path>, mode: u32) {
    std::fs::set_permissions(p, PermissionsExt::from_mode(mode)).unwrap();
}
fn mode(p: impl AsRef<Path>) -> u32 {
    std::fs::metadata(p).unwrap().mode() & 0o777
}
fn make_old(p: impl AsRef<Path>) {
    let t = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    std::fs::File::open(p).unwrap().set_modified(t).unwrap();
}

#[tokio::test]
async fn browse_and_change() {
    use std::os::unix::ffi::OsStrExt;
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    assert_eq!(f.real_path("~").await.unwrap(), f.home());
    let d = s.path("tree");
    f.make_dir(&d).await.unwrap();
    f.make_dir(&format!("{d}/sub")).await.unwrap();
    f.write_file(&format!("{d}/A.txt"), b"one").await.unwrap();
    f.create_file(&format!("{d}/b.txt")).await.unwrap();
    assert!(f.create_file(&format!("{d}/b.txt")).await.is_err());
    f.symlink("sub", &format!("{d}/link")).await.unwrap();
    f.symlink("nowhere", &format!("{d}/broken")).await.unwrap();
    let odd = Path::new(&d).join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    std::fs::write(&odd, b"old encoding").unwrap();

    let l = f.list(&d).await.unwrap();
    let names: Vec<_> = l.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names[..5], ["link", "sub", "A.txt", "b.txt", "broken"]);
    assert_eq!((l[0].kind, l[0].links_to_directory, l[0].link_target.as_deref()), (FileKind::Symlink, true, Some("sub")));
    assert_eq!((l[2].size, l[2].mode, l[2].owner.as_deref()), (3, Some(0o644), Some(s.user.as_str())));
    assert_eq!(f.read_file(&l[5].path, 100).await.unwrap(), b"old encoding");
    f.rename(&l[5].path, &format!("{d}/café")).await.unwrap();
    assert!(!odd.exists() && Path::new(&format!("{d}/café")).exists());

    let e = f.rename(&format!("{d}/A.txt"), &format!("{d}/b.txt")).await.unwrap_err();
    assert!(e.to_string().contains("already exists"), "{e}");
    f.set_mode_recursive(&d, 0o640).await.unwrap();
    assert_eq!((mode(format!("{d}/sub")), mode(format!("{d}/A.txt"))), (0o750, 0o640));
    assert!(f.disk_space(&d).await.unwrap().total > 0);
    assert!(!f.read_file("/proc/version", 10_000).await.unwrap().is_empty(), "files that report no size");
    assert!(f.read_file(&format!("{d}/A.txt"), 2).await.is_err());
    assert!(matches!(f.stat("/no/such").await, Err(NetError::NotFound(_))));

    let outside = s.path("outside");
    f.make_dir(&outside).await.unwrap();
    f.write_file(&format!("{outside}/file"), b"keep").await.unwrap();
    f.symlink(&outside, &format!("{d}/out")).await.unwrap();
    f.delete(&d).await.unwrap();
    assert!(!Path::new(&d).exists() && Path::new(&outside).join("file").exists());
}

#[tokio::test]
async fn saving_keeps_permissions_and_links() {
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    let (real, link) = (s.path("script"), s.path("link"));
    std::fs::write(&real, b"old").unwrap();
    chmod(&real, 0o750);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let big = bytes(1_000_000);
    f.write_file(&link, &big).await.unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert!(std::fs::read(&real).unwrap() == big);
    assert_eq!(mode(&real), 0o750);
    assert!(parts(s.dir.path()).is_empty());
}

#[tokio::test]
async fn folders_go_up_down_and_across() {
    let (a, b) = (Sshd::start(""), Sshd::start(""));
    let (fa, fb) = (connect(&a).await.open_sftp().await.unwrap(), connect(&b).await.open_sftp().await.unwrap());
    let here = tempfile::tempdir().unwrap();
    let src = here.path().join("src");
    std::fs::create_dir_all(src.join("deep/er/empty")).unwrap();
    for i in 0..200 {
        std::fs::write(src.join(format!("deep/{i}")), bytes(i * 13)).unwrap();
    }
    for n in [0, 1, 255 * 1024 - 1, 255 * 1024, 255 * 1024 + 1, 5_000_000] {
        std::fs::write(src.join(format!("n{n}")), bytes(n)).unwrap();
    }
    std::os::unix::fs::symlink("deep/7", src.join("link")).unwrap();
    chmod(src.join("n1"), 0o755);
    chmod(src.join("deep/er"), 0o555);
    make_old(src.join("n1"));

    let up = Endpoint::Remote(fa.clone(), a.path("up"));
    let r = copy(Endpoint::Local(src.clone()), up.clone(), Conflict::Overwrite).await.unwrap();
    assert_eq!((r.files, r.failed.len()), (207, 0), "{:?}", r.failed);
    copy(up.clone(), Endpoint::Remote(fb.clone(), b.path("across")), Conflict::Overwrite).await.unwrap();
    let back = here.path().join("back");
    let r = copy(Endpoint::Remote(fb, b.path("across")), Endpoint::Local(back.clone()), Conflict::Overwrite).await.unwrap();
    assert_eq!((r.files, r.failed.len()), (207, 0), "{:?}", r.failed);
    let o = std::process::Command::new("diff").args(["-r", "--no-dereference"]).arg(&src).arg(&back).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    assert_eq!((mode(back.join("n1")), std::fs::metadata(back.join("n1")).unwrap().mtime()), (0o755, 1_000_000_000));
    assert_eq!(mode(back.join("deep/er")), 0o555);

    let e = copy(up, Endpoint::Remote(fa, a.path("up/deep/x")), Conflict::Overwrite).await.unwrap_err();
    assert!(e.to_string().contains("into itself"), "{e}");
}

struct Asked(Mutex<Vec<ConflictInfo>>, Conflict, bool);
#[async_trait::async_trait]
impl TransferObserver for Asked {
    async fn conflict(&self, i: ConflictInfo) -> (Conflict, bool) {
        self.0.lock().unwrap().push(i);
        (self.1, self.2)
    }
}

/// A fresh pair of folders with two clashing files: `a.txt` is newer at the source, `b.txt` older.
struct Clash {
    _here: tempfile::TempDir,
    dst: std::path::PathBuf,
    ends: (Endpoint, Endpoint),
}
impl Clash {
    fn new(f: &SftpClient) -> Self {
        let here = tempfile::tempdir().unwrap();
        let (src, dst) = (here.path().join("src"), here.path().join("dst"));
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        for n in ["a.txt", "b.txt"] {
            std::fs::write(src.join(n), b"new").unwrap();
            std::fs::write(dst.join(n), b"older").unwrap();
            chmod(dst.join(n), 0o600);
        }
        make_old(dst.join("a.txt"));
        make_old(src.join("b.txt"));
        let ends = (Endpoint::Local(src), Endpoint::Remote(f.clone(), dst.to_str().unwrap().into()));
        Self { _here: here, dst, ends }
    }
    async fn copy(&self, c: Conflict) -> TransferReport {
        copy(self.ends.0.clone(), self.ends.1.clone(), c).await.unwrap()
    }
    fn read(&self, n: &str) -> String {
        std::fs::read_to_string(self.dst.join(n)).unwrap()
    }
}

#[tokio::test]
async fn conflicts() {
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    let c = Clash::new(&f);
    assert_eq!(c.copy(Conflict::Skip).await.skipped, 2);
    assert_eq!(c.read("a.txt"), "older");
    c.copy(Conflict::IfNewer).await;
    assert_eq!((c.read("a.txt"), c.read("b.txt")), ("new".into(), "older".into()));
    let c = Clash::new(&f);
    c.copy(Conflict::KeepBoth).await;
    assert_eq!((c.read("a.txt"), c.read("a 2.txt")), ("older".into(), "new".into()));
    let c = Clash::new(&f);
    c.copy(Conflict::Overwrite).await;
    assert_eq!((c.read("a.txt"), mode(c.dst.join("a.txt"))), ("new".into(), 0o600), "keeps the server's permissions");
    for (all, questions) in [(true, 1), (false, 2)] {
        let c = Clash::new(&f);
        let a = Arc::new(Asked(Mutex::default(), Conflict::Overwrite, all));
        copy_between(c.ends.0.clone(), c.ends.1.clone(), Conflict::Ask, Default::default(), a.clone()).await.unwrap();
        assert_eq!((a.0.lock().unwrap().len(), c.read("b.txt")), (questions, "new".into()));
    }
}

#[tokio::test]
async fn one_bad_file_does_not_stop_the_rest() {
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    let here = tempfile::tempdir().unwrap();
    std::fs::write(here.path().join("good"), b"x").unwrap();
    std::fs::write(here.path().join("clash"), b"x").unwrap();
    run("mkfifo", &[here.path().join("pipe").to_str().unwrap()]);
    std::fs::create_dir_all(s.path("dst/clash")).unwrap();
    let r = copy(Endpoint::Local(here.path().into()), Endpoint::Remote(f, s.path("dst")), Conflict::Overwrite).await.unwrap();
    assert_eq!((r.files, r.failed.len()), (1, 2), "{r:?}");
}

struct StopAt(u64, Arc<TransferControl>, Mutex<Progress>);
impl TransferObserver for StopAt {
    fn progress(&self, p: Progress) {
        if p.bytes_done >= self.0 {
            self.1.cancel();
        }
        *self.2.lock().unwrap() = p;
    }
}

#[tokio::test]
async fn cancelled_copy_resumes() {
    let s = Sshd::start("");
    let here = tempfile::tempdir().unwrap();
    let (src, up) = (here.path().join("big"), here.path().join("up"));
    let data = bytes(60_000_000);
    std::fs::write(&src, &data).unwrap();
    std::fs::create_dir(&up).unwrap();
    let f = connect(&s).await.open_sftp().await.unwrap();
    let target = up.join("big");
    let to = Endpoint::Remote(f, target.to_str().unwrap().into());
    let control = Arc::new(TransferControl::default());
    // Not through the progress reports: a fast machine is done before the first one.
    let stop = async {
        while !parts(&up).first().is_some_and(|p| up.join(p).metadata().is_ok_and(|m| m.len() > 0)) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        control.cancel();
    };
    let watch = Arc::new(StopAt(u64::MAX, control.clone(), Mutex::default()));
    let (r, ()) = tokio::join!(copy_between(Endpoint::Local(src.clone()), to.clone(), Conflict::Overwrite, control.clone(), watch), stop);
    assert!(matches!(r, Err(NetError::Cancelled)), "{r:?}");
    assert!(!target.exists(), "no half file under the real name");
    // Make the kept part a known size, longer than the window that is always sent again, and mark
    // its start: if the mark is in the result, the copy resumed instead of starting over.
    let part = up.join(&parts(&up)[0]);
    let mut half = data[..40_000_000].to_vec();
    half[..4].copy_from_slice(b"MARK");
    std::fs::write(&part, &half).unwrap();
    copy(Endpoint::Local(src.clone()), to.clone(), Conflict::Overwrite).await.unwrap();
    let got = std::fs::read(&target).unwrap();
    assert!(got[..4] == b"MARK"[..] && got[4..] == data[4..]);
    std::fs::write(&part, &half).unwrap();
    make_old(&src);
    copy(Endpoint::Local(src), to, Conflict::Overwrite).await.unwrap();
    assert!(std::fs::read(&target).unwrap() == data);
}

#[tokio::test]
async fn lost_connection_then_retry() {
    let mut s = Sshd::start("");
    let here = tempfile::tempdir().unwrap();
    let (src, up) = (here.path().join("big"), here.path().join("up"));
    let data = bytes(150_000_000);
    std::fs::write(&src, &data).unwrap();
    std::fs::create_dir(&up).unwrap();
    let target = up.join("big");
    let to = |f| Endpoint::Remote(f, target.to_str().unwrap().into());
    let (a, b) = (Endpoint::Local(src.clone()), to(connect(&s).await.open_sftp().await.unwrap()));
    let job = tokio::spawn(copy(a, b, Conflict::Overwrite));
    eventually("under way", || !parts(&up).is_empty()).await;
    s.restart();
    let r = tokio::time::timeout(Duration::from_secs(10), job).await.unwrap().unwrap();
    assert!(r.as_ref().is_err_and(|e| e.is_transient()), "{r:?}");
    let f = connect(&s).await.open_sftp().await.unwrap();
    copy(Endpoint::Local(src), to(f), Conflict::Overwrite).await.unwrap();
    assert!(std::fs::read(&target).unwrap() == data);
}

#[tokio::test]
async fn pause_stops_the_flow() {
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    std::fs::write(s.path("big"), bytes(20_000_000)).unwrap();
    let here = tempfile::tempdir().unwrap();
    let control = Arc::new(TransferControl::default());
    control.pause();
    let watch = Arc::new(StopAt(u64::MAX, control.clone(), Mutex::default()));
    let ends = (Endpoint::Remote(f, s.path("big")), Endpoint::Local(here.path().join("big")));
    let job = tokio::spawn(copy_between(ends.0, ends.1, Conflict::Overwrite, control.clone(), watch.clone()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(watch.2.lock().unwrap().bytes_done, 0);
    control.resume();
    job.await.unwrap().unwrap();
    let p = watch.2.lock().unwrap().clone();
    assert_eq!((p.bytes_done, p.bytes_total, p.files_done), (20_000_000, 20_000_000, 1));
}

#[tokio::test]
#[ignore = "measurement; run with --release"]
async fn throughput() {
    let s = Sshd::start("");
    let f = connect(&s).await.open_sftp().await.unwrap();
    let here = tempfile::tempdir().unwrap();
    let src = here.path().join("big");
    let n = 500_000_000u64;
    std::fs::write(&src, bytes(n as usize)).unwrap();
    let mbs = |t: Instant| n as f64 / 1e6 / t.elapsed().as_secs_f64();
    let t = Instant::now();
    copy(Endpoint::Local(src.clone()), Endpoint::Remote(f.clone(), s.path("up")), Conflict::Overwrite).await.unwrap();
    println!("upload   {:.0} MB/s", mbs(t));
    let t = Instant::now();
    copy(Endpoint::Remote(f, s.path("up")), Endpoint::Local(here.path().join("down")), Conflict::Overwrite).await.unwrap();
    println!("download {:.0} MB/s", mbs(t));
    let (id, port) = (s.path("id"), s.port.to_string());
    let common = ["-q", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-i", &id, "-P", &port];
    let remote = format!("{}@127.0.0.1:{}", s.user, s.path("up2"));
    let t = Instant::now();
    run("scp", &[&common[..], &[src.to_str().unwrap(), &remote]].concat());
    println!("scp up   {:.0} MB/s", mbs(t));
    let t = Instant::now();
    run("scp", &[&common[..], &[&remote, here.path().join("d2").to_str().unwrap()]].concat());
    println!("scp down {:.0} MB/s", mbs(t));
}
