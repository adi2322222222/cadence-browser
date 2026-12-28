use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// The way from this computer to the websites.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Route {
    pub names: Names,
    pub proxy: Option<Proxy>,
    /// Whether there is no other way than the proxy, not even to a device at home, and no way at all
    /// as long as there is no proxy. Every website in a tab logs in to it with its own name, so that
    /// it can keep them apart. Only a hidden window has this, and nobody writes it down.
    #[serde(skip)]
    pub is_hidden: bool,
}

/// Who tells the browser where the name of a website leads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Names {
    /// Whoever the computer asks. That is mostly the internet provider, and everybody on the way
    /// can read the names.
    #[default]
    Computer,
    Quad9,
    Cloudflare,
    AdGuard,
    /// A service that speaks DNS over HTTPS at this address.
    Other(Url),
}

/// A service that finds names over an encrypted connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolver {
    pub address: Url,
    /// Where the service is, because nobody can be asked for its own name. This is empty if the
    /// computer has to find it.
    pub at: Vec<IpAddr>,
}

impl Names {
    /// The services that someone can choose by name.
    pub const KNOWN: [Self; 4] = [Self::Computer, Self::Quad9, Self::Cloudflare, Self::AdGuard];

    pub fn name(&self) -> &'static str {
        match self {
            Self::Computer => "This computer",
            Self::Quad9 => "Quad9",
            Self::Cloudflare => "Cloudflare",
            Self::AdGuard => "AdGuard",
            Self::Other(_) => "Your own",
        }
    }

    pub fn resolver(&self) -> Option<Resolver> {
        // From docs.quad9.net/services, developers.cloudflare.com/1.1.1.1 and
        // adguard-dns.io/kb/general/dns-providers.
        let (address, v4, v6) = match self {
            Self::Computer => return None,
            Self::Quad9 => (
                "https://dns.quad9.net/dns-query",
                [[9, 9, 9, 9], [149, 112, 112, 112]],
                [[0x2620, 0xfe, 0, 0, 0, 0, 0, 0xfe], [0x2620, 0xfe, 0, 0, 0, 0, 0, 9]],
            ),
            Self::Cloudflare => (
                "https://cloudflare-dns.com/dns-query",
                [[1, 1, 1, 1], [1, 0, 0, 1]],
                [
                    [0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111],
                    [0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1001],
                ],
            ),
            Self::AdGuard => (
                "https://dns.adguard-dns.com/dns-query",
                [[94, 140, 14, 14], [94, 140, 15, 15]],
                [
                    [0x2a10, 0x50c0, 0, 0, 0, 0, 0xad1, 0xff],
                    [0x2a10, 0x50c0, 0, 0, 0, 0, 0xad2, 0xff],
                ],
            ),
            Self::Other(address) => {
                let at = match address.host() {
                    Some(Host::Ipv4(address)) => vec![address.into()],
                    Some(Host::Ipv6(address)) => vec![address.into()],
                    Some(Host::Domain(_)) | None => Vec::new(),
                };
                return Some(Resolver { address: address.clone(), at });
            }
        };
        let v4 = v4.into_iter().map(|address| Ipv4Addr::from(address).into());
        let v6 = v6.into_iter().map(|address| Ipv6Addr::from(address).into());
        let address = Url::parse(address).expect("a valid address");
        Some(Resolver { address, at: v4.chain(v6).collect() })
    }

    /// Reads the address of a service that someone typed.
    pub fn parse(text: &str) -> Result<Self, RouteError> {
        let text = text.trim();
        let whole = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
        let mut address = Url::parse(&whole).map_err(|_| RouteError::Address)?;
        let is_here = match address.host() {
            Some(Host::Domain(name)) => name == "localhost",
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            None => return Err(RouteError::Address),
        };
        // Nobody else can read what stays on this computer.
        if address.scheme() != "https" && !(address.scheme() == "http" && is_here) {
            return Err(RouteError::Unencrypted);
        }
        if address.path() == "/" {
            address.set_path("/dns-query");
        }
        Ok(Self::Other(address))
    }
}

/// A computer that the browser reaches every website through.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proxy {
    pub kind: ProxyKind,
    /// A name or an address, without a port.
    pub host: String,
    pub port: u16,
    /// Empty if the proxy lets everyone in.
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyKind {
    #[default]
    Socks5,
    Http,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The password must not end up in a message about a problem.
        write!(f, "{:?} {}", self.kind, self.address())
    }
}

impl Proxy {
    /// Reads the address of a proxy that someone typed, such as `127.0.0.1:9050`.
    pub fn parse(kind: ProxyKind, text: &str) -> Result<Self, RouteError> {
        let text = text.trim();
        let text = text.split_once("://").map_or(text, |(_, rest)| rest).trim_end_matches('/');
        // Any scheme without a port of its own does, so that 80 and 443 count as typed.
        let address = Url::parse(&format!("proxy://{text}")).map_err(|_| RouteError::Address)?;
        let host = address.host_str().filter(|host| !host.is_empty()).ok_or(RouteError::Address)?;
        let port = address.port().ok_or(RouteError::Port)?;
        let is_plain = address.path().is_empty() && address.query().is_none();
        if !is_plain || host.contains(|letter: char| letter.is_whitespace() || letter == '%') {
            return Err(RouteError::Address);
        }
        Ok(Self {
            kind,
            host: host.to_owned(),
            port,
            user: address.username().to_owned(),
            password: address.password().unwrap_or_default().to_owned(),
        })
    }

    /// The address without the password.
    pub fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// Why the browser can't use an address that someone typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteError {
    Address,
    Port,
    Unencrypted,
}

impl std::error::Error for RouteError {}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Address => "This isn't an address.",
            Self::Port => "The port is missing, as in 127.0.0.1:9050.",
            Self::Unencrypted => "The address has to start with https.",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_is_a_name_and_a_port() {
        let parse = |text| Proxy::parse(ProxyKind::Http, text);
        for (text, expected) in [
            ("127.0.0.1:9050", "127.0.0.1:9050"),
            (" http://proxy.example:80/ ", "proxy.example:80"),
            ("[::1]:1080", "[::1]:1080"),
            ("me:secret@proxy.example:443", "proxy.example:443"),
        ] {
            assert_eq!(parse(text).unwrap().address(), expected, "{text}");
        }
        let proxy = parse("me:secret@proxy.example:443").unwrap();
        assert_eq!((proxy.user.as_str(), proxy.password.as_str()), ("me", "secret"));
        assert!(!format!("{proxy:?}").contains("secret"));
        assert_eq!(parse("proxy.example"), Err(RouteError::Port));
        for text in ["", ":80", "a b:80", "proxy.example:80/path", "proxy.example:99999"] {
            assert_eq!(parse(text), Err(RouteError::Address), "{text}");
        }
    }

    #[test]
    fn a_service_for_names_is_encrypted() {
        let parse = |text| match Names::parse(text) {
            Ok(Names::Other(address)) => Ok(address.to_string()),
            Ok(other) => panic!("{other:?}"),
            Err(error) => Err(error),
        };
        assert_eq!(parse("dns.example").as_deref(), Ok("https://dns.example/dns-query"));
        assert_eq!(parse("https://dns.example/me").as_deref(), Ok("https://dns.example/me"));
        assert_eq!(parse("http://127.0.0.1:53/q").as_deref(), Ok("http://127.0.0.1:53/q"));
        assert_eq!(parse("http://dns.example/"), Err(RouteError::Unencrypted));
        assert_eq!(parse(""), Err(RouteError::Address));
    }

    #[test]
    fn the_browser_knows_where_the_services_are() {
        for names in Names::KNOWN {
            let Some(resolver) = names.resolver() else { continue };
            assert_eq!(resolver.at.len(), 4);
            assert_eq!(resolver.address.scheme(), "https");
        }
    }
}
