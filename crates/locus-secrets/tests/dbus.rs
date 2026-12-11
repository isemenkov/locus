#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use common::FAST;
use futures_lite::StreamExt;
use locus_prompt::secret::Secret;
use locus_secrets::prompts::{Kind, Verdict};
use locus_secrets::service::{Answer, Options, ServiceThread, UiEvent, UiSink, WireSecret};
use locus_secrets::session;
use locus_secrets::{SecretsError, SecretsMode};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

const NAME: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

struct Bus {
    daemon: Child,
    dir: tempfile::TempDir,
    address: String,
}

impl Bus {
    fn new() -> Self {
        Self::with_service(|_| None)
    }

    /// A bus whose service directory holds the file `service` writes,
    /// given the bus's scratch directory; the daemon reads it at start.
    fn with_service(service: impl FnOnce(&Path) -> Option<String>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let services = dir.path().join("services");
        std::fs::create_dir(&services).unwrap();
        if let Some(contents) = service(dir.path()) {
            std::fs::write(services.join("org.freedesktop.secrets.service"), contents).unwrap();
        }
        let config = dir.path().join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <servicedir>{}</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#,
                dir.path().join("bus").display(),
                services.display()
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            dir,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// Answers each card with the next scripted password; `None` dismisses.
struct Driver {
    script: Mutex<VecDeque<Option<&'static str>>>,
    seen: Mutex<Vec<UiEvent>>,
}

fn start(
    bus: &Bus,
    dir: &Path,
    mode: SecretsMode,
) -> (Result<ServiceThread, SecretsError>, Arc<Driver>) {
    let driver = Arc::new(Driver {
        script: Mutex::new(VecDeque::new()),
        seen: Mutex::new(Vec::new()),
    });
    let (answers, answered) = async_channel::unbounded();
    let sink_driver = driver.clone();
    let sink: UiSink = Box::new(move |event| {
        if let UiEvent::Begin { id, .. }
        | UiEvent::Verdict {
            id,
            verdict: Verdict::Wrong,
            ..
        } = &event
        {
            let next = sink_driver.script.lock().unwrap().pop_front();
            let answer = match next {
                Some(Some(password)) => {
                    let mut secret = Secret::new();
                    secret.push_str(password);
                    Some(Answer::Password {
                        id: *id,
                        password: secret,
                    })
                }
                Some(None) => Some(Answer::Dismissed { id: *id }),
                None => None,
            };
            if let Some(answer) = answer {
                answers.try_send(answer).unwrap();
            }
        }
        sink_driver.seen.lock().unwrap().push(event);
    });
    let options = Options {
        mode,
        dir: dir.to_owned(),
        kdf: FAST,
    };
    (
        ServiceThread::start(Some(bus.address.clone()), options, sink, answered),
        driver,
    )
}

impl Driver {
    fn script(&self, answers: &[Option<&'static str>]) {
        self.script.lock().unwrap().extend(answers.iter().copied());
    }

    fn kinds(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|e| match e {
                UiEvent::Begin {
                    kind: Kind::Unlock { .. },
                    ..
                } => "unlock".into(),
                UiEvent::Begin {
                    kind: Kind::Create { .. },
                    ..
                } => "create".into(),
                UiEvent::Verdict { verdict, .. } => format!("{verdict:?}"),
                UiEvent::End { .. } => "end".into(),
            })
            .collect()
    }
}

async fn client(bus: &Bus) -> Connection {
    zbus::connection::Builder::address(bus.address.as_str())
        .build()
        .await
        .unwrap()
}

async fn proxy<'a>(conn: &Connection, path: &'a str, iface: &'a str) -> Proxy<'a> {
    Proxy::new(conn, NAME, path, iface).await.unwrap()
}

async fn open_plain(conn: &Connection) -> OwnedObjectPath {
    let service = proxy(conn, ROOT, SERVICE).await;
    let (_, path): (OwnedVariant, OwnedObjectPath) = service
        .call("OpenSession", &("plain", Variant::from("")))
        .await
        .unwrap();
    path
}

/// Runs `Prompt` and returns `Completed`'s arguments.
async fn prompt(conn: &Connection, path: &OwnedObjectPath) -> (bool, OwnedVariant) {
    let prompt = proxy(conn, path.as_str(), PROMPT).await;
    let mut completed = prompt.receive_signal("Completed").await.unwrap();
    let () = prompt.call("Prompt", &("",)).await.unwrap();
    let message = completed.next().await.unwrap();
    message.body().deserialize().unwrap()
}

fn attributes(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn item_properties(label: &str, pairs: &[(&str, &str)]) -> HashMap<String, OwnedVariant> {
    HashMap::from([
        (
            "org.freedesktop.Secret.Item.Label".to_owned(),
            OwnedVariant::try_from(Variant::from(label)).unwrap(),
        ),
        (
            "org.freedesktop.Secret.Item.Attributes".to_owned(),
            OwnedVariant::try_from(Variant::from(attributes(pairs))).unwrap(),
        ),
    ])
}

fn secret(session: &OwnedObjectPath, value: &[u8]) -> WireSecret {
    WireSecret {
        session: session.clone(),
        parameters: Vec::new(),
        value: value.to_vec(),
        content_type: "text/plain".into(),
    }
}

async fn search(
    conn: &Connection,
    pairs: &[(&str, &str)],
) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
    proxy(conn, ROOT, SERVICE)
        .await
        .call("SearchItems", &(attributes(pairs),))
        .await
        .unwrap()
}

#[test]
fn store_lookup_lock_unlock_and_clear() {
    let bus = Bus::new();
    let keyrings = tempfile::tempdir().unwrap();
    let (service, driver) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let _service = service.unwrap();
    driver.script(&[Some("pw")]);
    zbus::block_on(async {
        let conn = client(&bus).await;
        let session = open_plain(&conn).await;
        let service = proxy(&conn, ROOT, SERVICE).await;
        let alias: OwnedObjectPath = service.call("ReadAlias", &("default",)).await.unwrap();
        assert_eq!(alias.as_str(), "/");

        let default = proxy(&conn, DEFAULT, COLLECTION).await;
        let pairs = [("service", "gramdy"), ("user", "ann")];
        let (item, prompt_path): (OwnedObjectPath, OwnedObjectPath) = default
            .call(
                "CreateItem",
                &(
                    item_properties("Gramdy", &pairs),
                    secret(&session, b"s3cret"),
                    true,
                ),
            )
            .await
            .unwrap();
        assert_eq!(item.as_str(), "/");
        let (dismissed, result) = prompt(&conn, &prompt_path).await;
        assert!(!dismissed);
        let item = OwnedObjectPath::try_from(result).unwrap();
        assert_eq!(item.as_str(), "/org/freedesktop/secrets/collection/login/1");
        assert_eq!(driver.kinds(), ["create", "Done"]);

        let alias: OwnedObjectPath = service.call("ReadAlias", &("default",)).await.unwrap();
        assert_eq!(alias.as_str(), "/org/freedesktop/secrets/collection/login");
        let (unlocked, locked) = search(&conn, &[("service", "gramdy")]).await;
        assert_eq!((unlocked, locked), (vec![item.clone()], vec![]));
        let secrets: HashMap<OwnedObjectPath, WireSecret> = service
            .call("GetSecrets", &(vec![item.clone()], session.clone()))
            .await
            .unwrap();
        assert_eq!(secrets[&item].value, b"s3cret");

        let (_, none): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            service.call("Lock", &(vec![alias.clone()],)).await.unwrap();
        assert_eq!(none.as_str(), "/");
        let (unlocked, locked) = search(&conn, &[("service", "gramdy")]).await;
        assert_eq!((unlocked, locked), (vec![], vec![item.clone()]));
        let item_proxy = proxy(&conn, item.as_str(), ITEM).await;
        let refused = item_proxy
            .call::<_, _, (WireSecret,)>("GetSecret", &(session.clone(),))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("IsLocked"), "{refused}");

        driver.script(&[Some("wrong"), Some("pw")]);
        let (done, prompt_path): (Vec<OwnedObjectPath>, OwnedObjectPath) = service
            .call("Unlock", &(vec![item.clone()],))
            .await
            .unwrap();
        assert_eq!(done, Vec::<OwnedObjectPath>::new());
        let (dismissed, result) = prompt(&conn, &prompt_path).await;
        assert!(!dismissed);
        assert_eq!(
            Vec::<OwnedObjectPath>::try_from(result).unwrap(),
            std::slice::from_ref(&item)
        );
        assert_eq!(driver.kinds()[2..], ["unlock", "Wrong", "Done"]);
        let reply = item_proxy
            .call_method("GetSecret", &(session.clone(),))
            .await
            .unwrap();
        // zbus parses `oayays` and `(oayays)` to the same `Signature`; only
        // the length-prefixed string in the header tells them apart.
        let signature = b"\x08(oayays)\0";
        assert!(
            reply
                .data()
                .windows(signature.len())
                .any(|bytes| bytes == signature),
            "GetSecret must reply with one struct: {:?}",
            reply.data()
        );
        let (got,): (WireSecret,) = reply.body().deserialize().unwrap();
        assert_eq!(got.value, b"s3cret");

        let _: OwnedObjectPath = item_proxy.call("Delete", &()).await.unwrap();
        let (unlocked, locked) = search(&conn, &[("service", "gramdy")]).await;
        assert!(unlocked.is_empty() && locked.is_empty());
    });
}

#[test]
fn a_dh_session_carries_secrets_encrypted() {
    let bus = Bus::new();
    let keyrings = tempfile::tempdir().unwrap();
    let (service, driver) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let _service = service.unwrap();
    driver.script(&[Some("pw")]);
    zbus::block_on(async {
        let conn = client(&bus).await;
        let private = [7u8; 128];
        let (public, _) = session::exchange(&private, &[2]).unwrap();
        let service = proxy(&conn, ROOT, SERVICE).await;
        let (output, path): (OwnedVariant, OwnedObjectPath) = service
            .call("OpenSession", &(session::DH, Variant::from(public)))
            .await
            .unwrap();
        let theirs = Vec::<u8>::try_from(output).unwrap();
        let (_, key) = session::exchange(&private, &theirs).unwrap();
        let ours = session::Transport::Aes(key);
        let (iv, value) = ours.encrypt(b"over the wire").unwrap();
        let wire = WireSecret {
            session: path.clone(),
            parameters: iv,
            value,
            content_type: "text/plain".into(),
        };
        let default = proxy(&conn, DEFAULT, COLLECTION).await;
        let (_, prompt_path): (OwnedObjectPath, OwnedObjectPath) = default
            .call(
                "CreateItem",
                &(item_properties("x", &[("k", "v")]), wire, false),
            )
            .await
            .unwrap();
        let item = OwnedObjectPath::try_from(prompt(&conn, &prompt_path).await.1).unwrap();
        let (got,): (WireSecret,) = proxy(&conn, item.as_str(), ITEM)
            .await
            .call("GetSecret", &(path,))
            .await
            .unwrap();
        assert_ne!(got.value, b"over the wire");
        assert_eq!(
            ours.decrypt(&got.parameters, &got.value)
                .unwrap()
                .as_slice(),
            b"over the wire"
        );
    });
}

#[test]
fn only_the_caller_may_run_its_prompt_and_dismissing_answers_dismissed() {
    let bus = Bus::new();
    let keyrings = tempfile::tempdir().unwrap();
    let (service, driver) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let _service = service.unwrap();
    driver.script(&[None]);
    zbus::block_on(async {
        let conn = client(&bus).await;
        let other = client(&bus).await;
        let service = proxy(&conn, ROOT, SERVICE).await;
        let properties: HashMap<String, OwnedVariant> = HashMap::new();
        let (collection, prompt_path): (OwnedObjectPath, OwnedObjectPath) = service
            .call("CreateCollection", &(properties, "default"))
            .await
            .unwrap();
        assert_eq!(collection.as_str(), "/");
        let refused = proxy(&other, prompt_path.as_str(), PROMPT)
            .await
            .call::<_, _, ()>("Prompt", &("",))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("AccessDenied"), "{refused}");
        let (dismissed, _) = prompt(&conn, &prompt_path).await;
        assert!(dismissed);
        let alias: OwnedObjectPath = service.call("ReadAlias", &("default",)).await.unwrap();
        assert_eq!(alias.as_str(), "/");
    });
}

#[test]
fn a_keyring_already_on_the_bus_is_left_alone() {
    let bus = Bus::new();
    let keyrings = tempfile::tempdir().unwrap();
    let (first, _) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let _first = first.unwrap();
    let (second, _) = start(&bus, keyrings.path(), SecretsMode::Always);
    let err = second.err().unwrap();
    assert!(matches!(err, SecretsError::ServiceExists));
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn an_activatable_keyring_wins_in_auto_but_not_in_always() {
    let bus = Bus::with_service(|dir| {
        Some(format!(
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/bin/touch {}\n",
            dir.join("activated").display()
        ))
    });
    let marker = bus.dir.path().join("activated");
    let keyrings = tempfile::tempdir().unwrap();
    let (auto, _) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let err = auto.err().unwrap();
    assert!(matches!(err, SecretsError::ServiceActivatable));
    assert_eq!(err.exit_code(), 3);
    let (always, _) = start(&bus, keyrings.path(), SecretsMode::Always);
    let _always = always.unwrap();
    zbus::block_on(async {
        let conn = client(&bus).await;
        let _ = open_plain(&conn).await;
    });
    assert!(!marker.exists());
}

fn handoff(mode: SecretsMode) -> Vec<u8> {
    let valid = locus_config::Config::builder()
        .workspaces(1)
        .secrets(locus_config::Secrets::new().mode(mode))
        .build()
        .validate()
        .unwrap();
    let handoff = locus_config::SecretsHandoff::new(&valid, locus_ipc::PROTOCOL_VERSION);
    serde_json::to_vec(&handoff).unwrap()
}

fn binary(bus: &Bus, data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_locus-secrets"));
    command
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .env("XDG_DATA_HOME", data)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[test]
fn the_binary_gives_way_with_exit_3() {
    let bus = Bus::new();
    let keyrings = tempfile::tempdir().unwrap();
    let (first, _) = start(&bus, keyrings.path(), SecretsMode::Auto);
    let _first = first.unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut child = binary(&bus, data.path()).spawn().unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&handoff(SecretsMode::Auto)).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("secrets_service_exists"), "{stderr}");
    assert_eq!(output.stdout, b"");
}

#[test]
fn the_binary_is_not_dumpable() {
    let bus = Bus::new();
    let data = tempfile::tempdir().unwrap();
    let mut child = binary(&bus, data.path()).spawn().unwrap();
    let environ = format!("/proc/{}/environ", child.id());
    let status = format!("/proc/{}/status", child.id());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let hidden = loop {
        if std::fs::read(&environ).is_err() {
            break true;
        }
        if std::time::Instant::now() > deadline {
            break false;
        }
        std::thread::yield_now();
    };
    let readable_status = std::fs::read_to_string(&status).is_ok();
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
    assert!(hidden, "the environment of locus-secrets stayed readable");
    assert!(readable_status);
}
