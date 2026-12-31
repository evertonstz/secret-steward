//! Where the page is reached (D147). The one replaceable part: a Tailscale HTTPS name would be another `Reach`. Nothing
//! else in this crate names a scheme, a host or a passkey site.

/// The address the server listens on: loopback, a port the system picks at each start, kept while the server runs
/// (D160). A fixed one would let a program hold it while the page is off and be the page's origin when a browser opens
/// it.
pub(crate) const LISTEN: &str = "127.0.0.1:0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// `http` on loopback; `https` for a name with a certificate.
    pub scheme: &'static str,
    /// The host the link names, and the passkey's site name (RP ID) once pairing exists. `localhost` is a secure
    /// context in browsers without a certificate.
    pub site: &'static str,
}

impl Reach {
    pub const LOOPBACK: Self = Self {
        scheme: "http",
        site: "localhost",
    };

    /// May a request that names this host reach the page at all? A loopback name with any port: a forward from
    /// another device arrives on another port. A name of an attacker's (DNS rebinding) is never one.
    pub fn takes_host(&self, host: &str) -> bool {
        is_loopback_host(host)
    }

    /// The origin a browser sends for a page it loaded from `host`.
    pub fn origin_of(&self, host: &str) -> String {
        format!("{}://{host}", self.scheme)
    }

    /// Where a link points when the server listens on `port`.
    pub fn base(&self, port: u16) -> String {
        format!("{}://{}:{port}", self.scheme, self.site)
    }
}

/// `127.0.0.1`, `localhost` or `[::1]`, each with an optional port of digits only. Not a parser of URLs: the `Host`
/// header is a name and a port, and anything else is refused. `url` and `http::uri::Authority` were not added for
/// this: both accept more forms (user info, other IP notations) that would only have to be refused again here.
pub fn is_loopback_host(host: &str) -> bool {
    let (name, port) = if host.starts_with('[') {
        match host.split_once(']') {
            Some((name, rest)) => match rest.strip_prefix(':') {
                Some(port) => (&host[..=name.len()], Some(port)),
                None if rest.is_empty() => (&host[..=name.len()], None),
                None => return false,
            },
            None => return false,
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        }
    };
    let port_ok =
        port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    let name = name.to_ascii_lowercase();
    port_ok && matches!(name.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}
