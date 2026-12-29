//! A raw HTTP client, so a test can send any Host, Origin or key, and a place with a question waiting.
#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use p256::{
    ecdsa::{Signature, SigningKey, signature::Signer as _},
    pkcs8::EncodePublicKey as _,
};
use sha2::{Digest, Sha256};
use steward_core::{
    approval::Desk,
    plug::{Answer, Approver, AskError},
    request::Request,
};
use steward_testkit::{
    contract::example,
    fakes::{FakeClock, FakeRandom},
};
use steward_web::{Link, PasskeyKey, Passkeys, Reach, WebPlace};
use steward_wire::Event;

/// The store's passkeys, and what the person says when one is added.
#[derive(Debug, Default)]
pub struct FakePasskeys {
    pub keys: std::sync::Mutex<Vec<PasskeyKey>>,
    /// Every call of `add`: id, public key, and what the person was told.
    pub added: std::sync::Mutex<Vec<(String, String, String)>>,
    pub person_says_no: std::sync::atomic::AtomicBool,
    /// When set, the Mac question waits for this before the person's answer counts, as a real one waits for a hand.
    pub answer_after: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

/// The code the fake Mac question shows, as the core would make one.
pub const SHOWN: &str = "ABCD-1234";

impl Passkeys for FakePasskeys {
    fn list(&self) -> Vec<PasskeyKey> {
        self.keys.lock().unwrap().clone()
    }
    fn add(
        &self,
        id: &str,
        public_key: &str,
        made: &str,
        typed: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        self.added
            .lock()
            .unwrap()
            .push((id.into(), public_key.into(), made.into()));
        if self
            .person_says_no
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err("The person said no.".into());
        }
        let waits = self.answer_after.lock().unwrap().take();
        if let Some(answered) = waits {
            answered.recv().unwrap();
        }
        if !typed(SHOWN) {
            return Err("The code typed on the page was not the one the Mac showed.".into());
        }
        self.keys.lock().unwrap().push(PasskeyKey {
            id: B64URL.decode(id).unwrap(),
            spki: B64URL.decode(public_key).unwrap(),
        });
        Ok(())
    }
}

pub fn place(clock: &Arc<FakeClock>) -> Arc<WebPlace> {
    place_with(clock, Arc::new(FakePasskeys::default()))
}

pub fn place_with(clock: &Arc<FakeClock>, passkeys: Arc<FakePasskeys>) -> Arc<WebPlace> {
    Arc::new(WebPlace::new(
        Reach::LOOPBACK,
        clock.clone(),
        Arc::new(FakeRandom::default()),
        passkeys,
    ))
}

/// A made-up P-256 key; `seed` tells them apart.
pub fn key(seed: u8) -> SigningKey {
    SigningKey::from_slice(&[seed; 32]).unwrap()
}

/// A passkey, as an authenticator holds it.
pub struct Authenticator {
    pub key: SigningKey,
    pub id: Vec<u8>,
}

impl Authenticator {
    pub fn new(seed: u8) -> Self {
        Self {
            key: key(seed),
            id: vec![seed; 16],
        }
    }

    pub fn spki(&self) -> Vec<u8> {
        self.key
            .verifying_key()
            .to_public_key_der()
            .unwrap()
            .as_bytes()
            .to_vec()
    }

    /// As the store would list it.
    pub fn listed(&self) -> PasskeyKey {
        PasskeyKey {
            id: self.id.clone(),
            spki: self.spki(),
        }
    }

    pub fn cred_id(&self) -> String {
        B64URL.encode(&self.id)
    }
}

/// What an assertion is made of; each test changes one thing.
pub struct Making<'a> {
    pub kind: &'a str,
    pub challenge: Vec<u8>,
    pub origin: String,
    pub site: &'a str,
    pub flags: u8,
}

impl Authenticator {
    /// `navigator.credentials.get`, done by hand: authenticator data, client data, and a DER signature over both.
    pub fn assert(&self, m: &Making<'_>) -> serde_json::Value {
        let client = serde_json::json!({
            "type": m.kind,
            "challenge": B64URL.encode(&m.challenge),
            "origin": m.origin,
            "crossOrigin": false,
        })
        .to_string();
        let mut auth = Sha256::digest(m.site.as_bytes()).to_vec();
        auth.push(m.flags);
        auth.extend_from_slice(&[0, 0, 0, 1]);
        let mut signed = auth.clone();
        signed.extend_from_slice(&Sha256::digest(client.as_bytes()));
        let sig: Signature = self.key.sign(&signed);
        serde_json::json!({
            "v": 1,
            "credId": self.cred_id(),
            "authenticatorData": B64URL.encode(&auth),
            "clientData": B64URL.encode(client.as_bytes()),
            "signature": B64URL.encode(sig.to_der().as_bytes()),
        })
    }
}

/// A tab's own key pair, as WebCrypto would make it.
pub struct TabKey(pub SigningKey);

impl TabKey {
    pub fn raw(&self) -> String {
        B64URL.encode(self.0.verifying_key().to_sec1_point(false).as_bytes())
    }
    /// `r || s` over the signed bytes of a yes with these choices.
    pub fn sign_yes(&self, hash: &[u8; 32], choices: &steward_wire::Choices) -> String {
        let sig: Signature = self
            .0
            .sign(&steward_web::signed_yes(hash, choices).unwrap());
        B64URL.encode(sig.to_bytes())
    }
    /// `r || s` over the words of a no, as a paired tab signs them.
    pub fn sign_words(&self, hash: &[u8; 32], words: &str) -> String {
        let mut signed = steward_wire::NO_CONTEXT.to_vec();
        signed.extend_from_slice(hash);
        signed.extend_from_slice(words.as_bytes());
        let sig: Signature = self.0.sign(&signed);
        B64URL.encode(sig.to_bytes())
    }
    /// For a question with nothing to choose.
    pub fn sign(&self, hash: &[u8; 32]) -> String {
        self.sign_yes(hash, &steward_wire::Choices::default())
    }
}

/// Posts a message as the tab of this link would, from `host`.
pub fn post(link: &Link, host: &str, path: &str, body: &str) -> Reply {
    let origin = format!("http://{host}");
    send(
        port(link),
        "POST",
        path,
        &[
            ("Host", host),
            ("Origin", &origin),
            ("x-steward-token", link.key()),
        ],
        body,
    )
}

pub fn get(link: &Link, host: &str, path: &str) -> Reply {
    send(
        port(link),
        "GET",
        path,
        &[("Host", host), ("x-steward-token", link.key())],
        "",
    )
}

/// Starts pairing for this tab key; the challenge and the passkeys offered.
pub fn pair_start(link: &Link, host: &str, tab: &TabKey) -> (Vec<u8>, serde_json::Value) {
    let r = post(
        link,
        host,
        "/v1/pair/start",
        &format!(r#"{{"v":1,"tabKey":"{}"}}"#, tab.raw()),
    );
    assert_eq!(r.code, 200, "{}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    (B64URL.decode(v["challenge"].as_str().unwrap()).unwrap(), v)
}

/// The whole of pairing, done right. The status of `POST /v1/pair`.
pub fn pair(link: &Link, host: &str, passkey: &Authenticator, tab: &TabKey) -> u16 {
    let (challenge, _) = pair_start(link, host, tab);
    let m = Making {
        kind: "webauthn.get",
        challenge,
        origin: format!("http://{host}"),
        site: "localhost",
        flags: 0x05,
    };
    post(link, host, "/v1/pair", &passkey.assert(&m).to_string()).code
}

pub fn paired(link: &Link, host: &str) -> bool {
    let r = get(link, host, "/v1/pair/state");
    assert_eq!(r.code, 200, "{}", r.body);
    serde_json::from_str::<steward_wire::PairState>(&r.body)
        .unwrap()
        .paired
}

/// A yes from a tab, signed with `tab` over `signed`, for the question `id`.
pub fn yes(link: &Link, host: &str, id: &[u8; 32], tab: &TabKey, signed: &[u8; 32]) -> Reply {
    let body = format!(
        r#"{{"v":1,"id":"{}","yes":true,"sig":"{}"}}"#,
        hex(id),
        tab.sign(signed)
    );
    post(link, host, "/v1/answers", &body)
}

/// The example question of that name, as the core would issue it at the clock's time.
pub fn request(name: &str, clock: &FakeClock, nonce: u8) -> Request {
    use steward_core::plug::Clock as _;
    Desk::default()
        .issue(example(name), [nonce; 16], clock.now())
        .unwrap()
}

pub type Asking = JoinHandle<Result<Answer, AskError>>;

pub fn ask(place: &Arc<WebPlace>, request: &Request) -> Asking {
    let (place, request) = (place.clone(), request.clone());
    thread::spawn(move || place.ask(&request, 0))
}

/// A link, as soon as the server runs.
pub fn link(place: &WebPlace) -> Link {
    let started = Instant::now();
    loop {
        if place.asking() > 0
            && let Some(link) = place.link()
        {
            return link;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the page never started"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn port(link: &Link) -> u16 {
    link.base().rsplit_once(':').unwrap().1.parse().unwrap()
}

#[derive(Debug)]
pub struct Reply {
    pub code: u16,
    pub head: String,
    pub body: String,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }
}

/// Sends one request with these header lines, and reads the whole reply.
pub fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut text = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for (n, v) in headers {
        text.push_str(&format!("{n}: {v}\r\n"));
    }
    if method == "POST" {
        text.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    text.push_str("\r\n");
    text.push_str(body);
    s.write_all(text.as_bytes()).unwrap();
    let mut all = String::new();
    s.read_to_string(&mut all).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    Reply {
        code,
        head: head.to_owned(),
        body: body.to_owned(),
    }
}

/// What a tab sends with an answer: its own origin and its link's key.
pub fn answer(link: &Link, host: &str, body: &str) -> Reply {
    let origin = format!("http://{host}");
    send(
        port(link),
        "POST",
        "/v1/answers",
        &[
            ("Host", host),
            ("Origin", &origin),
            ("x-steward-token", link.key()),
        ],
        body,
    )
}

/// An open event stream: the reader, the status and the header lines.
pub struct Stream(BufReader<TcpStream>, pub u16, pub String);

impl Stream {
    pub fn open(port: u16, host: &str, path: &str, headers: &[(&str, &str)]) -> Self {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut text = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n");
        for (n, v) in headers {
            text.push_str(&format!("{n}: {v}\r\n"));
        }
        text.push_str("\r\n");
        s.write_all(text.as_bytes()).unwrap();
        let mut r = BufReader::new(s);
        let mut status = String::new();
        r.read_line(&mut status).unwrap();
        let code = status.split(' ').nth(1).unwrap().parse().unwrap();
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        Self(r, code, head)
    }

    /// For a tab of this link, on the host it was opened from.
    pub fn of(link: &Link, host: &str) -> Self {
        let s = Self::open(
            port(link),
            host,
            &format!("/v1/events?t={}", link.key()),
            &[],
        );
        assert_eq!(s.1, 200);
        s
    }

    pub fn next(&mut self) -> Event {
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the stream ended");
            if let Some(data) = line.trim_end().strip_prefix("data: ") {
                return serde_json::from_str(data).unwrap();
            }
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The code as the person types it into the page while the Mac shows it.
pub fn type_code(link: &Link, host: &str, cred_id: &str, code: &str) -> u16 {
    let body = format!(r#"{{"v":1,"credId":"{cred_id}","code":"{code}"}}"#);
    post(link, host, "/v1/passkey/code", &body).code
}
