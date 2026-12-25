mod common;
use common::*;
use net_ssh::keys::KeyType;
use net_ssh::*;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn runs_a_command_and_a_shell() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    assert_eq!(c.username(), s.user);
    let (code, out) = c.exec("cat; exit 3", b"hello", 1000).await.unwrap();
    assert_eq!((code, &out[..]), (Some(3), &b"hello"[..]));

    let options = ShellOptions {
        command: Some("stty size; echo $TERM $TEST_X; read x; stty size; exit 7".into()),
        env: vec![("TEST_X".into(), "yes".into())],
        ..Default::default()
    };
    let mut p = c.open_shell(&options).await.unwrap();
    read_until(&mut p, "24 80\r\nxterm-256color yes").await;
    p.input.send(PtyInput::Resize(PtySize { cols: 132, rows: 50, ..Default::default() })).await.unwrap();
    p.input.send(PtyInput::Data(b"\r".to_vec())).await.unwrap();
    read_until(&mut p, "50 132").await;
    loop {
        match p.output.recv().await.unwrap() {
            PtyEvent::Data(_) => {}
            e => break assert_eq!(e, PtyEvent::Exit { code: Some(7), signal: None }),
        }
    }
    assert!(c.is_alive(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn startup_text_is_typed() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    let o = ShellOptions { startup: Some("echo $((40+2))".into()), ..Default::default() };
    let mut p = c.open_shell(&o).await.unwrap();
    read_until(&mut p, "42\r\n").await;
}

#[tokio::test]
async fn output_flood_keeps_input_working() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    let mut p = c.open_shell(&ShellOptions { command: Some("yes; echo done".into()), ..Default::default() }).await.unwrap();
    // Let every buffer on the way fill up before reading.
    tokio::time::sleep(Duration::from_millis(500)).await;
    p.input.send(PtyInput::Data(vec![3])).await.unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(e) = p.output.recv().await {
            if !matches!(e, PtyEvent::Data(_)) {
                return Some(e);
            }
        }
        None
    });
    assert!(matches!(end.await.expect("Ctrl-C did not get through"), Some(PtyEvent::Exit { .. })));
}

#[tokio::test]
async fn host_key_checks() {
    let s = Sshd::start("");
    let a = answers();
    SshConnection::connect(&s.route(), a.clone()).await.unwrap();
    let seen = a.host_keys.lock().unwrap()[0].clone();
    assert_eq!(seen.status, HostKeyStatus::New);
    assert_eq!(seen.fingerprint, keys::fingerprint_of_line(&s.read("host.pub")).unwrap());

    let mut spec = s.spec();
    spec.known_keys = vec![KnownKey { public_key: seen.public_key }];
    let a = answers();
    SshConnection::connect(&route(spec.clone()), a.clone()).await.unwrap();
    assert!(a.host_keys.lock().unwrap().is_empty());

    spec.known_keys = vec![KnownKey { public_key: s.read("id.pub") }];
    let a = Arc::new(Answers { reject_host_key: true, ..Default::default() });
    let e = SshConnection::connect(&route(spec), a.clone()).await.err().unwrap();
    assert!(matches!(e, NetError::HostKeyRejected(_)), "{e:?}");
    assert!(matches!(a.host_keys.lock().unwrap()[0].status, HostKeyStatus::Changed { .. }));
    assert!(!a.steps.lock().unwrap().iter().any(|s| s.contains("Logging in")));
}

#[tokio::test]
async fn known_key_type_is_preferred() {
    let dir = tempfile::tempdir().unwrap();
    let rsa = dir.path().join("rsa").to_str().unwrap().to_owned();
    run("ssh-keygen", &["-q", "-t", "rsa", "-b", "2048", "-N", "", "-f", &rsa]);
    let s = Sshd::start(&format!("HostKey {rsa}"));
    let mut spec = s.spec();
    spec.known_keys = vec![KnownKey { public_key: std::fs::read_to_string(format!("{rsa}.pub")).unwrap() }];
    let a = answers();
    SshConnection::connect(&route(spec), a.clone()).await.unwrap();
    assert!(a.host_keys.lock().unwrap().is_empty(), "the server's other key must not look like a changed key");
}

#[tokio::test]
async fn every_key_type_logs_in() {
    let s = Sshd::start("");
    let kinds = [KeyType::Ed25519, KeyType::EcdsaP256, KeyType::EcdsaP384, KeyType::EcdsaP521, KeyType::Rsa { bits: 2048 }];
    for kind in kinds {
        let k = keys::generate(kind, "made here", Some("pa ss")).unwrap();
        assert!(keys::needs_passphrase(&k.private_key));
        assert!(keys::import(&k.private_key, Some("wrong")).is_err());
        assert!(keys::import(&k.private_key, None).is_err());
        assert_eq!(keys::import(&k.private_key, Some("pa ss")).unwrap().fingerprint, k.fingerprint);
        let c = connect(&s).await;
        let command = keys::install_command(&k.public_key).unwrap().replace("~/.ssh/authorized_keys", &s.path("authorized"));
        for _ in 0..2 {
            assert_eq!(c.exec(&command, b"", 1000).await.unwrap(), (Some(0), vec![]));
        }
        assert_eq!(s.read("authorized").matches(&k.public_key).count(), 1);
        let cred = Credential::Key(AgentKey::from_text(&k.private_key, Some("pa ss"), None).unwrap());
        SshConnection::connect(&route(s.spec_with(vec![cred])), answers()).await.unwrap_or_else(|e| panic!("{kind:?}: {e}"));
    }
}

#[tokio::test]
async fn reads_keys_made_by_other_tools() {
    let d = tempfile::tempdir().unwrap();
    let p = |n: &str| d.path().join(n).to_str().unwrap().to_owned();
    for (i, args) in [
        &["-t", "ed25519", "-N", "secret"][..],
        &["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "secret"],
        &["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", ""],
        &["-t", "ecdsa", "-m", "PKCS8", "-N", "secret"],
        &["-t", "ecdsa", "-m", "PEM", "-N", ""],
    ]
    .iter()
    .enumerate()
    {
        let f = p(&format!("k{i}"));
        run("ssh-keygen", &[&["-q", "-f", &f], *args].concat());
        let text = std::fs::read_to_string(&f).unwrap();
        let secret = args.contains(&"secret");
        assert_eq!(keys::needs_passphrase(&text), secret, "{args:?}");
        let k = keys::import(&text, secret.then_some("secret")).unwrap_or_else(|e| panic!("{args:?}: {e}"));
        let public = std::fs::read_to_string(format!("{f}.pub")).unwrap();
        assert_eq!(k.fingerprint, keys::fingerprint_of_line(&public).unwrap());
    }
    std::fs::write(p("pw"), "secret").unwrap();
    std::fs::write(p("none"), "").unwrap();
    for (version, pw) in [("2", "pw"), ("3", "pw"), ("3", "none")] {
        let f = p(&format!("k{version}{pw}.ppk"));
        let version = format!("version={version}");
        run("puttygen", &["-t", "ed25519", "--random-device", "/dev/urandom", "--ppk-param", &version, "--new-passphrase", &p(pw), "-o", &f]);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(keys::needs_passphrase(&text), pw == "pw");
        keys::import(&text, (pw == "pw").then_some("secret")).unwrap_or_else(|e| panic!("ppk {version} {pw}: {e}"));
    }
    assert!(keys::import("nonsense", None).is_err());
}

#[tokio::test]
async fn certificates() {
    let d = tempfile::tempdir().unwrap();
    let ca = d.path().join("ca").to_str().unwrap().to_owned();
    run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", &ca]);
    let s = Sshd::start(&format!("TrustedUserCAKeys {ca}.pub"));
    for kind in [KeyType::Ed25519, KeyType::Rsa { bits: 2048 }] {
        let k = keys::generate(kind, "", None).unwrap();
        let f = d.path().join("user").to_str().unwrap().to_owned();
        std::fs::write(format!("{f}.pub"), &k.public_key).unwrap();
        run("ssh-keygen", &["-q", "-s", &ca, "-I", "me@laptop", "-n", &s.user, "-V", "+1h", &format!("{f}.pub")]);
        let cert = std::fs::read_to_string(format!("{f}-cert.pub")).unwrap();
        let info = keys::certificate_info(&cert, Some(&k.public_key)).unwrap();
        assert_eq!((info.key_id.as_str(), &info.principals), ("me@laptop", &vec![s.user.clone()]));
        assert!(keys::certificate_info(&cert, Some(&s.read("id.pub"))).is_err());
        let cred = |c: Option<&str>| Credential::Key(AgentKey::from_text(&k.private_key, None, c).unwrap());
        let e = SshConnection::connect(&route(s.spec_with(vec![cred(None)])), answers()).await.err().unwrap();
        assert!(matches!(e, NetError::AuthFailed(_)), "{e:?}");
        SshConnection::connect(&route(s.spec_with(vec![cred(Some(&cert))])), answers()).await.unwrap();
    }
}

/// Stands in for the Secure Enclave: signs with OpenSSL and returns DER.
struct FakeEnclave(String);
#[async_trait::async_trait]
impl ExternalSigner for FakeEnclave {
    async fn sign(&self, data: Vec<u8>) -> std::result::Result<SignatureParts, String> {
        use std::io::Write;
        let mut c = Command::new("openssl")
            .args(["dgst", "-sha256", "-sign", &self.0])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(&data).unwrap();
        Ok(SignatureParts::EcdsaP256Der(c.wait_with_output().unwrap().stdout))
    }
}

#[tokio::test]
async fn hardware_key_logs_in_and_serves_the_agent() {
    let s = Sshd::start("");
    let pem = s.path("enclave.pem");
    run("openssl", &["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", &pem]);
    let der = Command::new("openssl").args(["ec", "-in", &pem, "-pubout", "-outform", "DER"]).output().unwrap().stdout;
    let line = keys::public_key_from_p256_point(&der[der.len() - 65..], "Mac").unwrap();
    std::fs::write(s.path("authorized"), &line).unwrap();
    let key = AgentKey::External { public: keys::parse_public(&line).unwrap(), signer: Arc::new(FakeEnclave(pem)) };
    // Several times: an integer in the signature is sometimes one byte longer.
    for _ in 0..8 {
        SshConnection::connect(&route(s.spec_with(vec![Credential::Key(key.clone())])), answers()).await.unwrap();
    }

    let rsa = keys::generate(KeyType::Rsa { bits: 2048 }, "rsa", None).unwrap();
    std::fs::write(s.path("authorized"), format!("{line}\n{}\n", rsa.public_key)).unwrap();
    let agent = BuiltInAgent::new(vec![key.clone(), AgentKey::from_text(&rsa.private_key, None, None).unwrap()]);
    let mut r = route(s.spec_with(vec![Credential::Key(key)]));
    r.agent = Some(Arc::new(agent));
    let c = SshConnection::connect(&r, answers()).await.unwrap();
    for (public, name) in [(&line, "Mac"), (&rsa.public_key, "rsa")] {
        std::fs::write(s.path("which.pub"), public).unwrap();
        let cmd = format!(
            "ssh-add -l; ssh -p {} -o IdentitiesOnly=yes -i {} -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
             -o LogLevel=ERROR {}@127.0.0.1 echo nested; ssh-add -D",
            s.port,
            s.path("which.pub"),
            s.user
        );
        let mut p = c.open_shell(&ShellOptions { command: Some(cmd), ..Default::default() }).await.unwrap();
        let t = read_until(&mut p, "Failed to remove").await;
        assert!(t.contains(name) && t.contains("nested"), "{t}");
    }
}

#[tokio::test]
async fn system_agent() {
    let s = Sshd::start("");
    let sock = s.path("agent.sock");
    let _agent = Process(Command::new("ssh-agent").args(["-D", "-a", &sock]).stdout(Stdio::null()).spawn().unwrap());
    eventually("agent socket", || std::path::Path::new(&sock).exists()).await;
    let mut st = Command::new("ssh-add").env("SSH_AUTH_SOCK", &sock).arg(s.path("id")).stderr(Stdio::null()).spawn().unwrap();
    assert!(st.wait().unwrap().success());
    SshConnection::connect(&route(s.spec_with(vec![Credential::SystemAgent(sock.into())])), answers()).await.unwrap();
    let gone = vec![Credential::SystemAgent("/nonexistent".into())];
    let e = SshConnection::connect(&route(s.spec_with(gone)), answers()).await.err().unwrap();
    assert!(matches!(e, NetError::AuthFailed(_)), "{e:?}");
}

#[tokio::test]
async fn jump_chain_and_closing() {
    let (a, b, c) = (Sshd::start(""), Sshd::start(""), Sshd::start(""));
    let r = Route { hops: vec![a.spec(), b.spec(), c.spec()], proxy: None, agent: None };
    let conn = SshConnection::connect(&r, answers()).await.unwrap();
    assert_eq!(conn.exec("echo $SSH_CONNECTION", b"", 1000).await.unwrap().1.split(|b| *b == b' ').nth(3).unwrap(), format!("{}\n", c.port).as_bytes());
    b.kill_connections();
    tokio::time::timeout(Duration::from_secs(5), conn.closed()).await.unwrap();
    assert!(conn.is_closed());

    let mut bad = r.clone();
    bad.hops[1].port = free_port();
    let e = SshConnection::connect(&bad, answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Connect(..)), "{e:?}");
}

#[tokio::test]
async fn unreachable_and_silent_servers() {
    let s = Sshd::start("");
    let mut spec = s.spec();
    spec.port = free_port();
    let e = SshConnection::connect(&route(spec.clone()), answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Connect(..)) && e.is_transient(), "{e:?}");
    spec.address = "no-such-host.invalid".into();
    let e = SshConnection::connect(&route(spec.clone()), answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Dns(_)), "{e:?}");
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    spec.address = "127.0.0.1".into();
    spec.port = l.local_addr().unwrap().port();
    spec.options.connect_timeout = Duration::from_secs(1);
    let e = SshConnection::connect(&route(spec), answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Timeout(_)), "{e:?}");
}

#[tokio::test]
async fn http_proxy() {
    let d = tempfile::tempdir().unwrap();
    let s = Sshd::start("");
    let port = free_port();
    let pw = d.path().join("pw");
    let hash = Command::new("openssl").args(["passwd", "-apr1", "p:w"]).output().unwrap().stdout;
    std::fs::write(&pw, [b"joe:", &hash[..]].concat()).unwrap();
    let helper = ["/usr/lib/squid/basic_ncsa_auth", "/usr/lib64/squid/basic_ncsa_auth"].into_iter().find(|p| std::path::Path::new(p).exists()).unwrap();
    let conf = d.path().join("squid.conf");
    let dir = d.path().display();
    std::fs::write(&conf, format!(
        "http_port 127.0.0.1:{port}\npid_filename {dir}/pid\ncache_log /dev/null\naccess_log none\ncache_store_log none\ncoredump_dir {dir}\n\
         auth_param basic program {helper} {}\nacl ok proxy_auth REQUIRED\nhttp_access allow ok\nhttp_access deny all\ncache deny all\n", pw.display())).unwrap();
    std::os::unix::fs::chown(d.path(), None, None).unwrap();
    run("chmod", &["-R", "a+rwX", d.path().to_str().unwrap()]);
    let _squid = Process(Command::new("squid").args(["-N", "-f"]).arg(&conf).stderr(Stdio::null()).spawn().unwrap());
    wait_port(port);
    let mut r = s.route();
    let proxy = |password: &str| ProxySpec { kind: ProxyKind::Http, host: "127.0.0.1".into(), port, username: Some("joe".into()), password: Some(password.into()) };
    r.proxy = Some(proxy("p:w"));
    SshConnection::connect(&r, answers()).await.unwrap();
    r.proxy = Some(proxy("wrong"));
    let e = SshConnection::connect(&r, answers()).await.err().unwrap();
    assert!(matches!(&e, NetError::Proxy(m) if m.contains("password")), "{e:?}");
}

#[tokio::test]
async fn dropbear_and_password_prompts() {
    let d = tempfile::tempdir().unwrap();
    let f = |n: &str| d.path().join(n).to_str().unwrap().to_owned();
    run("dropbearkey", &["-t", "rsa", "-s", "2048", "-f", &f("host")]);
    let port = free_port();
    // Dropbear refuses root's password by default here; a wrong password must lead to a new
    // question and finally to a clear failure.
    let _d = Process(Command::new("dropbear").args(["-F", "-E", "-p", &format!("127.0.0.1:{port}"), "-r", &f("host")]).stderr(Stdio::null()).spawn().unwrap());
    wait_port(port);
    let s = Sshd::start("");
    let mut spec = s.spec_with(vec![Credential::Password("bad0".into())]);
    spec.port = port;
    let a = answers();
    *a.passwords.lock().unwrap() = vec!["bad3".into(), "bad2".into(), "bad1".into()];
    let e = SshConnection::connect(&route(spec.clone()), a.clone()).await.err().unwrap();
    assert!(matches!(e, NetError::AuthFailed(_)), "{e:?}");
    assert!(a.passwords.lock().unwrap().is_empty(), "asked three times");
    let e = SshConnection::connect(&route(spec), answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Cancelled), "{e:?}");
}

#[tokio::test]
async fn old_algorithms_only_on_request() {
    let s = Sshd::start_with(
        "KexAlgorithms diffie-hellman-group14-sha1\nCiphers aes128-cbc,3des-cbc\nMACs hmac-sha1\nHostKeyAlgorithms ssh-rsa",
        "rsa",
    );
    let mut spec = s.spec();
    let e = SshConnection::connect(&route(spec.clone()), answers()).await.err().unwrap();
    assert!(matches!(&e, NetError::NoCommonAlgorithm { .. }), "{e:?}");
    spec.options.legacy_algorithms = true;
    let c = SshConnection::connect(&route(spec), answers()).await.unwrap();
    assert_eq!(c.exec("echo ok", b"", 10).await.unwrap().1, b"ok\n");
}

#[tokio::test]
async fn post_quantum_and_compression() {
    for kex in ["mlkem768x25519-sha256", "sntrup761x25519-sha512@openssh.com"] {
        // This sshd may be older than ML-KEM.
        let known = Command::new("ssh").args(["-Q", "kex"]).output().unwrap().stdout;
        if !String::from_utf8_lossy(&known).contains(kex) {
            eprintln!("not offered by this OpenSSH: {kex}");
            continue;
        }
        let s = Sshd::start(&format!("KexAlgorithms {kex}\nCompression yes"));
        let mut spec = s.spec();
        spec.options.compression = true;
        let c = SshConnection::connect(&route(spec.clone()), answers()).await.unwrap();
        let (_, out) = c.exec("head -c 300000 /dev/zero", b"", 1 << 20).await.unwrap();
        assert_eq!(out.len(), 300_000);
        spec.options.post_quantum = false;
        assert!(SshConnection::connect(&route(spec), answers()).await.is_err());
    }
}
