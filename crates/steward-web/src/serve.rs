//! HTTP on loopback, with the guards every request passes (D144, D147).
//!
//! A thread per request and none for the server itself beyond its accept loop: the core is synchronous, and so is
//! `tiny_http`. The event stream is written by hand on the raw connection: `tiny_http` sends a streamed body through a
//! chunked encoder that holds 8 KiB before it writes, which would keep a question from the page.

use std::{
    io::{Read as _, Write},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use steward_wire::{
    Event, NewPasskey, PageAnswer, Pair, PairStart, PasskeyCode, PasskeyStart, VERSION,
};
use subtle::ConstantTimeEq;
use tiny_http::{Header, Method, Request, Response, Server};

use crate::{Shared, State, endpoints::Reply, page, reach::LISTEN};

/// Requests handled at once. More are refused, so a flood cannot take every thread.
const BUSY_MAX: usize = 32;
/// Event streams at once.
const STREAMS_MAX: usize = 8;
/// Events a slow stream may fall behind before it is dropped. The tab reconnects and gets them all in `Hello`.
const BEHIND_MAX: usize = 64;
/// The largest answer: the words for Claude are cut to 500 characters by the core anyway.
const BODY_MAX: u64 = 16 * 1024;
/// A comment line on an idle stream, so a dead connection is noticed: a closed tab stops counting as someone who sees
/// the page within a few of these (D158).
const KEEP_ALIVE: Duration = Duration::from_secs(2);
const ACCEPT_TICK: Duration = Duration::from_millis(200);

pub(crate) struct Running {
    pub(crate) port: u16,
    server: Arc<Server>,
    stop: Arc<AtomicBool>,
    streams: Vec<SyncSender<String>>,
    watching: Arc<AtomicUsize>,
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Running")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Running {
    /// Whether a tab has the event stream open.
    pub(crate) fn watched(&self) -> bool {
        self.watching.load(Ordering::SeqCst) > 0
    }

    /// Stops accepting, and ends every event stream: their senders go with `self`.
    pub(crate) fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.server.unblock();
    }
}

pub(crate) fn start(shared: &Arc<Shared>) -> Result<Running, ()> {
    let server = Arc::new(Server::http(LISTEN).map_err(drop)?);
    let port = server.server_addr().to_ip().ok_or(())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let watching = Arc::new(AtomicUsize::new(0));
    let ctx = Ctx {
        shared: Arc::downgrade(shared),
        busy: Arc::new(AtomicUsize::new(0)),
        watching: watching.clone(),
    };
    let (s, halt) = (server.clone(), stop.clone());
    thread::Builder::new()
        .name("steward-web".into())
        .spawn(move || accept(&s, &halt, &ctx))
        .map_err(drop)?;
    Ok(Running {
        port,
        server,
        stop,
        streams: Vec::new(),
        watching,
    })
}

/// Pushes an event to every open stream. A stream that is gone or too far behind is dropped.
pub(crate) fn send(state: &mut State, event: &Event) {
    let (Some(running), Ok(data)) = (state.running.as_mut(), serde_json::to_string(event)) else {
        return;
    };
    running
        .streams
        .retain(|tx| tx.try_send(data.clone()).is_ok());
}

#[derive(Clone)]
struct Ctx {
    shared: Weak<Shared>,
    busy: Arc<AtomicUsize>,
    watching: Arc<AtomicUsize>,
}

/// Counts a stream on its link, and out when it ends: a link a paired tab watches is someone seeing the page (D158).
struct Watched<'a> {
    shared: &'a Shared,
    link: [u8; 32],
}

impl<'a> Watched<'a> {
    fn new(shared: &'a Shared, link: &[u8; 32]) -> Self {
        shared.watch(link, true);
        Self {
            shared,
            link: *link,
        }
    }
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.shared.watch(&self.link, false);
    }
}

/// Counts a thread in, and out when it is dropped.
struct Count(Arc<AtomicUsize>);

impl Drop for Count {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn accept(server: &Server, stop: &AtomicBool, ctx: &Ctx) {
    while !stop.load(Ordering::SeqCst) {
        let request = match server.recv_timeout(ACCEPT_TICK) {
            Ok(Some(request)) => request,
            Ok(None) => {
                // This server's own flag: a stopped server never stops the next one. It stops when the Mac sleeps (D157).
                if stop.load(Ordering::SeqCst) || ctx.shared.upgrade().is_none() {
                    return;
                }
                continue;
            }
            Err(_) => return,
        };
        let Some(shared) = ctx.shared.upgrade() else {
            return;
        };
        if ctx.busy.fetch_add(1, Ordering::SeqCst) >= BUSY_MAX {
            ctx.busy.fetch_sub(1, Ordering::SeqCst);
            let _ = respond(request, &shared.policy, 503, TEXT, b"busy".to_vec());
            continue;
        }
        let (ctx, busy) = (ctx.clone(), ctx.busy.clone());
        let spawned = thread::Builder::new()
            .name("steward-web-request".into())
            .spawn(move || {
                let _count = Count(ctx.busy.clone());
                handle(&shared, &ctx, request);
            });
        if spawned.is_err() {
            busy.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

const TEXT: &str = "text/plain; charset=utf-8";
const JSON: &str = "application/json";

/// What the guards read of a request. A header that comes twice is refused: which one counts would be a guess.
struct Seen {
    post: bool,
    path: String,
    query: String,
    host: String,
    origin: Option<String>,
    fetch_site: Option<String>,
    key: Option<String>,
}

impl Seen {
    fn of(request: &Request) -> Result<Self, u16> {
        let post = match request.method() {
            Method::Get => false,
            Method::Post => true,
            _ => return Err(405),
        };
        let one = |name: &'static str| -> Result<Option<String>, u16> {
            let mut found = request
                .headers()
                .iter()
                .filter(|h| h.field.equiv(name))
                .map(|h| h.value.as_str().to_owned());
            let first = found.next();
            if found.next().is_some() {
                return Err(400);
            }
            Ok(first)
        };
        let (path, query) = match request.url().split_once('?') {
            Some((p, q)) => (p.to_owned(), q.to_owned()),
            None => (request.url().to_owned(), String::new()),
        };
        Ok(Self {
            post,
            path,
            query,
            host: one("Host")?.unwrap_or_default(),
            origin: one("Origin")?,
            fetch_site: one("Sec-Fetch-Site")?,
            key: one("x-steward-token")?,
        })
    }

    fn is_api(&self) -> bool {
        self.path.starts_with("/v1/")
    }
}

/// Every request passes here before anything else. `Ok`: the origin of the page, and for `/v1/` the link it came with,
/// bound to that origin.
fn guard(shared: &Shared, seen: &Seen) -> Result<(String, Option<[u8; 32]>), u16> {
    // A name an attacker's DNS points at loopback never reaches the page (DNS rebinding).
    if !shared.reach.takes_host(&seen.host) {
        return Err(421);
    }
    let ours = shared.reach.origin_of(&seen.host);
    // Another site's script: refused on every path. A POST must say where it comes from.
    match (&seen.origin, seen.post && seen.is_api()) {
        (Some(o), _) if *o != ours => return Err(403),
        (None, true) => return Err(403),
        _ => {}
    }
    if !seen.is_api() {
        return Ok((ours, None));
    }
    if seen
        .fetch_site
        .as_deref()
        .is_some_and(|s| s != "same-origin")
    {
        return Err(403);
    }
    // In the query only for the event stream: `EventSource` cannot send a header.
    let from_query = || {
        (seen.path == "/v1/events")
            .then(|| seen.query.split('&').find_map(|kv| kv.strip_prefix("t=")))
            .flatten()
            .map(str::to_owned)
    };
    let key = seen.key.clone().or_else(from_query).ok_or(401_u16)?;
    let key: [u8; 32] = B64URL
        .decode(key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or(401_u16)?;
    let now = shared.now();
    let mut state = shared.lock();
    // Every key is compared, in constant time, so the time taken says nothing about how close a guess came.
    let mut found = None;
    for (i, link) in state.links.iter().enumerate() {
        if bool::from(link.key.ct_eq(&key)) {
            found = Some(i);
        }
    }
    let link = found.and_then(|i| state.links.get_mut(i)).ok_or(401_u16)?;
    match &link.origin {
        None => link.origin = Some(ours.clone()),
        Some(bound) if *bound == ours => {}
        Some(_) => return Err(403),
    }
    state.active = now;
    Ok((ours, Some(key)))
}

fn handle(shared: &Shared, ctx: &Ctx, mut request: Request) {
    let policy = &shared.policy;
    let seen = match Seen::of(&request) {
        Ok(seen) => seen,
        Err(code) => {
            let _ = respond(request, policy, code, TEXT, Vec::new());
            return;
        }
    };
    let (origin, link) = match guard(shared, &seen) {
        Ok(found) => found,
        Err(code) => {
            let _ = respond(request, policy, code, TEXT, Vec::new());
            return;
        }
    };
    let Some(link) = link else {
        let _ = file(shared, request, seen.post, &seen.path);
        return;
    };
    if (seen.post, seen.path.as_str()) == (false, "/v1/events") {
        events(shared, ctx, &link, request);
        return;
    }
    let reply = if seen.post {
        let mut body = Vec::new();
        match request
            .as_reader()
            .take(BODY_MAX + 1)
            .read_to_end(&mut body)
        {
            Ok(n) if n as u64 > BODY_MAX => Reply::Code(413),
            Ok(_) => post(shared, &link, &origin, &seen.path, &body),
            Err(_) => Reply::Code(400),
        }
    } else {
        match seen.path.as_str() {
            "/v1/pair/state" => shared.pair_state(&link),
            _ => Reply::Code(404),
        }
    };
    let _ = match reply {
        Reply::Json(json) => respond(request, policy, 200, JSON, json),
        Reply::Code(code) => respond(request, policy, code, TEXT, Vec::new()),
    };
}

/// A body that is not exactly the message is refused: `deny_unknown_fields` on every one.
fn post(shared: &Shared, link: &[u8; 32], origin: &str, path: &str, body: &[u8]) -> Reply {
    fn read<'a, T: serde::Deserialize<'a>>(body: &'a [u8]) -> Result<T, Reply> {
        serde_json::from_slice(body).map_err(|_| Reply::Code(400))
    }
    let reply = match path {
        "/v1/answers" => read::<PageAnswer>(body).map(|a| {
            let taken = shared.take(link, a);
            serde_json::to_vec(&taken).map_or(Reply::Code(500), Reply::Json)
        }),
        "/v1/passkey/start" => read::<PasskeyStart>(body).map(|v| {
            if v.v == VERSION {
                shared.passkey_start(link)
            } else {
                Reply::Code(400)
            }
        }),
        "/v1/passkey" => read::<NewPasskey>(body).map(|n| shared.new_passkey(link, origin, &n)),
        "/v1/passkey/code" => read::<PasskeyCode>(body).map(|c| shared.passkey_code(link, &c)),
        "/v1/pair/start" => read::<PairStart>(body).map(|p| shared.pair_start(link, &p)),
        "/v1/pair" => read::<Pair>(body).map(|p| shared.pair(link, origin, &p)),
        _ => Ok(Reply::Code(404)),
    };
    reply.unwrap_or_else(|r| r)
}

/// The page's own files. Nothing is posted to them.
fn file(shared: &Shared, request: Request, post: bool, path: &str) -> std::io::Result<()> {
    let policy = &shared.policy;
    if post {
        return respond(request, policy, 405, TEXT, Vec::new());
    }
    let name = match path.trim_start_matches('/') {
        "" => "index.html",
        name => name,
    };
    match page::file(name) {
        Some((bytes, mime)) => respond(request, policy, 200, mime, bytes.to_vec()),
        None => respond(request, policy, 404, TEXT, Vec::new()),
    }
}

/// The headers of every response, a refusal included.
fn guarding(policy: &str) -> [(&'static str, &str); 6] {
    [
        ("Content-Security-Policy", policy),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        ("Cache-Control", "no-store"),
        ("Cross-Origin-Opener-Policy", "same-origin"),
        ("Cross-Origin-Resource-Policy", "same-origin"),
    ]
}

fn respond(
    request: Request,
    policy: &str,
    code: u16,
    mime: &str,
    body: Vec<u8>,
) -> std::io::Result<()> {
    let mut response = Response::from_data(body).with_status_code(code);
    for (name, value) in guarding(policy).into_iter().chain([("Content-Type", mime)]) {
        if let Ok(h) = Header::from_bytes(name.as_bytes(), value.as_bytes()) {
            response.add_header(h);
        }
    }
    request.respond(response)
}

/// Server-sent events: `Hello` with the open questions, then each `Asked` and `Gone`, until the server stops.
fn events(shared: &Shared, ctx: &Ctx, link: &[u8; 32], request: Request) {
    let policy = &shared.policy;
    if ctx.watching.fetch_add(1, Ordering::SeqCst) >= STREAMS_MAX {
        ctx.watching.fetch_sub(1, Ordering::SeqCst);
        let _ = respond(request, policy, 503, TEXT, Vec::new());
        return;
    }
    let _watching = Count(ctx.watching.clone());
    let _link_watched = Watched::new(shared, link);
    let (tx, rx) = sync_channel::<String>(BEHIND_MAX);
    {
        let mut state = shared.lock();
        let hello = Event::Hello {
            v: VERSION,
            questions: state.open.iter().map(|w| w.asked.clone()).collect(),
        };
        let Some(running) = state.running.as_mut() else {
            drop(state);
            let _ = respond(request, policy, 503, TEXT, Vec::new());
            return;
        };
        let Ok(hello) = serde_json::to_string(&hello) else {
            return;
        };
        if tx.try_send(hello).is_err() {
            return;
        }
        running.streams.push(tx);
    }
    let mut out = request.into_writer();
    let mut head =
        String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n");
    for (name, value) in guarding(policy) {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    if out
        .write_all(head.as_bytes())
        .and_then(|()| out.flush())
        .is_err()
    {
        return;
    }
    loop {
        let chunk = match rx.recv_timeout(KEEP_ALIVE) {
            Ok(data) => format!("data: {data}\n\n"),
            Err(RecvTimeoutError::Timeout) => ":\n\n".to_owned(),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if out
            .write_all(chunk.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            return;
        }
    }
}
