//! The guards every request passes (D144, D147): Host, Origin, Sec-Fetch-Site, the link's key and its origin, and the
//! headers of every response.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use common::{Stream, answer, ask, hex, link, place, port, request, send};
use sha2::{Digest, Sha256};
use steward_testkit::fakes::FakeClock;
use steward_web::{inline_hashes, is_loopback_host};

const RUN: &str = "run, risky with an open secret";

#[test]
fn only_loopback_names_pass_with_any_port() {
    for ok in [
        "127.0.0.1:4000",
        "localhost:51234",
        "LOCALHOST:1",
        "[::1]:9",
        "[::1]",
        "127.0.0.1",
        "localhost",
    ] {
        assert!(is_loopback_host(ok), "{ok}");
    }
    for bad in [
        "evil.example:4000",
        "127.0.0.1.evil.example",
        "localhost.evil:80",
        "127.0.0.2:4000",
        "[::2]:1",
        "",
        "localhost:80x",
        "localhost:",
        "other.localhost:4000",
        "[::1]x",
        "[::1",
        "localhost:1:2",
        "0x7f000001:80",
        "2130706433",
        "localhost:123456",
    ] {
        assert!(!is_loopback_host(bad), "{bad}");
    }
}

#[test]
fn a_rebound_name_is_refused_before_anything_else() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let asking_req = request(RUN, &clock, 1);
    let asking = ask(&place, &asking_req);
    let l = link(&place);
    for path in ["/", "/v1/events", "/v1/answers"] {
        let r = send(
            port(&l),
            "GET",
            path,
            &[("Host", "evil.example:4000"), ("x-steward-token", l.key())],
            "",
        );
        assert_eq!(r.code, 421, "{path}");
    }
    // No Host at all is no loopback name either.
    assert_eq!(send(port(&l), "GET", "/", &[], "").code, 421);
    say_no(&l, "localhost:1", &asking_req, asking);
}

#[test]
fn an_answer_needs_its_own_origin_and_the_key() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(RUN, &clock, 2);
    let asking = ask(&place, &req);
    let l = link(&place);
    let body = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash()));
    // Reached through a forward: another port than the server's, the same rules.
    let host = "localhost:61000";
    let mine = "http://localhost:61000";
    let post = |headers: &[(&str, &str)]| {
        let mut all = vec![("Host", host)];
        all.extend_from_slice(headers);
        send(port(&l), "POST", "/v1/answers", &all, &body).code
    };
    assert_eq!(
        post(&[
            ("Origin", "http://localhost:4000"),
            ("x-steward-token", l.key())
        ]),
        403,
        "another origin"
    );
    assert_eq!(
        post(&[
            ("Origin", "http://evil.example"),
            ("x-steward-token", l.key())
        ]),
        403,
        "another site"
    );
    assert_eq!(post(&[("x-steward-token", l.key())]), 403, "no origin");
    assert_eq!(
        post(&[
            ("Origin", mine),
            ("x-steward-token", l.key()),
            ("Sec-Fetch-Site", "cross-site")
        ]),
        403,
        "cross-site"
    );
    assert_eq!(post(&[("Origin", mine)]), 401, "no key");
    assert_eq!(
        post(&[("Origin", mine), ("x-steward-token", "AAAA")]),
        401,
        "a short key"
    );
    let guess = "A".repeat(43);
    assert_eq!(
        post(&[("Origin", mine), ("x-steward-token", &guess)]),
        401,
        "a wrong key"
    );
    // The key in the query counts for the event stream only.
    let in_query = send(
        port(&l),
        "POST",
        &format!("/v1/answers?t={}", l.key()),
        &[("Host", host), ("Origin", mine)],
        &body,
    );
    assert_eq!(in_query.code, 401);
    let r = answer(&l, host, &body);
    assert_eq!((r.code, r.body.as_str()), (200, "\"taken\""));
    assert!(matches!(
        asking.join().unwrap(),
        Ok(steward_core::plug::Answer::No { words: None })
    ));
}

#[test]
fn a_spent_answer_counts_for_nothing() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let first = request(RUN, &clock, 3);
    let second = request(RUN, &clock, 4);
    let (a, b) = (ask(&place, &first), ask(&place, &second));
    let l = link(&place);
    let no = |id: &[u8; 32]| format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(id));
    assert_eq!(
        answer(&l, "localhost:5", &no(&first.hash())).body,
        "\"taken\""
    );
    a.join().unwrap().unwrap();
    // The server still runs for the second question; the first is gone.
    assert_eq!(
        answer(&l, "localhost:5", &no(&first.hash())).body,
        "\"unknown\""
    );
    assert_eq!(
        answer(&l, "localhost:5", r#"{"v":1,"id":"00","yes":false}"#).body,
        "\"unknown\""
    );
    assert_eq!(
        answer(
            &l,
            "localhost:5",
            &no(&second.hash()).replace("\"v\":1", "\"v\":2")
        )
        .body,
        "\"unknown\""
    );
    let unknown_field = no(&second.hash()).replace('}', r#","proof":"x"}"#);
    assert_eq!(answer(&l, "localhost:5", &unknown_field).code, 400);
    assert_eq!(
        answer(&l, "localhost:5", &no(&second.hash())).body,
        "\"taken\""
    );
    b.join().unwrap().unwrap();
}

#[test]
fn a_get_from_another_origin_is_refused() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(RUN, &clock, 5);
    let asking = ask(&place, &req);
    let l = link(&place);
    let host = "127.0.0.1:7";
    let path = format!("/v1/events?t={}", l.key());
    for (name, value) in [
        ("Origin", "http://evil.example"),
        ("Origin", "http://localhost:7"),
        ("Sec-Fetch-Site", "same-site"),
    ] {
        let s = Stream::open(port(&l), host, &path, &[(name, value)]);
        assert_eq!(s.1, 403, "{name}: {value}");
    }
    // The page itself, too, refuses a request another origin's script sends.
    let r = send(
        port(&l),
        "GET",
        "/",
        &[("Host", host), ("Origin", "http://evil.example")],
        "",
    );
    assert_eq!(r.code, 403);
    let r = send(port(&l), "GET", "/", &[("Host", host)], "");
    assert_eq!(r.code, 200);
    say_no(&l, host, &req, asking);
}

fn say_no(
    l: &steward_web::Link,
    host: &str,
    req: &steward_core::request::Request,
    asking: common::Asking,
) {
    let r = answer(
        l,
        host,
        &format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash())),
    );
    assert_eq!(r.body, "\"taken\"");
    asking.join().unwrap().unwrap();
}

#[test]
fn a_link_binds_to_the_first_origin_that_uses_it() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(RUN, &clock, 6);
    let asking = ask(&place, &req);
    let l = link(&place);
    let open =
        |host: &str, key: &str| Stream::open(port(&l), host, &format!("/v1/events?t={key}"), &[]).1;
    // The first use binds the link to the Mac's own port.
    assert_eq!(open("localhost:4000", l.key()), 200);
    assert_eq!(open("localhost:4000", l.key()), 200);
    // Another page on another port, with the same key: refused.
    assert_eq!(open("localhost:3000", l.key()), 403);
    assert_eq!(open("127.0.0.1:4000", l.key()), 403);
    // A second link may bind elsewhere, such as a phone's forward, and then only there.
    let phone = link(&place);
    assert_eq!(open("localhost:61000", phone.key()), 200);
    assert_eq!(open("localhost:4000", phone.key()), 403);
    say_no(&l, "localhost:4000", &req, asking);
}

#[test]
fn every_response_carries_a_strict_policy_that_allows_only_the_pages_own_start_script() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(RUN, &clock, 7);
    let asking = ask(&place, &req);
    let l = link(&place);
    let page = include_str!("../page/index.html");
    let start = page
        .split("<script type=\"module\">")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    let hash = format!("'sha256-{}'", B64.encode(Sha256::digest(start.as_bytes())));
    assert_eq!(inline_hashes(page), format!(" {hash}"));
    let host = "localhost:9";
    let replies = [
        send(port(&l), "GET", "/", &[("Host", host)], ""),
        send(port(&l), "GET", "/missing.js", &[("Host", host)], ""),
        send(port(&l), "GET", "/", &[("Host", "evil.example")], ""),
        send(port(&l), "GET", "/v1/events", &[("Host", host)], ""),
        send(port(&l), "DELETE", "/", &[("Host", host)], ""),
    ];
    for r in &replies {
        let csp = r
            .header("content-security-policy")
            .unwrap_or_else(|| panic!("no policy on {}", r.code));
        assert_eq!(
            csp,
            format!(
                "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' {hash}; style-src 'self'; img-src 'self'; \
                 connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
            )
        );
        assert!(!csp.contains("unsafe-inline"));
        for (name, value) in [
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "no-referrer"),
            ("cache-control", "no-store"),
            ("cross-origin-opener-policy", "same-origin"),
            ("cross-origin-resource-policy", "same-origin"),
        ] {
            assert_eq!(
                r.header(name).as_deref(),
                Some(value),
                "{name} on {}",
                r.code
            );
        }
    }
    assert_eq!(replies.map(|r| r.code), [200, 404, 421, 401, 405]);
    // The event stream carries them too.
    let mut s = Stream::of(&l, host);
    assert!(s.2.contains(&format!("Content-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval' {hash};")), "{}", s.2);
    assert!(s.2.contains("Content-Type: text/event-stream"));
    let _ = s.next();
    say_no(&l, host, &req, asking);
}

#[test]
fn a_script_with_a_source_or_no_body_gets_no_hash() {
    assert_eq!(
        inline_hashes(r#"<script src="/a.js"></script><script> </script>"#),
        ""
    );
}
