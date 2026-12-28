//! The address at which programs find the front desk.

use std::fmt;

use hedgewren_core::Url;

/// An address on the internet that leads to this computer, such as `my-pc.tail1234.ts.net`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address(String);

/// Why something is no such address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAddress {
    /// It isn't an address at all.
    Strange,
    /// It has no encryption.
    Open,
    /// AI programs only come to the usual port.
    Port,
    /// Nobody on the internet can reach it.
    Home,
}

impl fmt::Display for NoAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Strange => "This is no address. It looks like https://my-pc.tail1234.ts.net.",
            Self::Open => "The address has to begin with https, or others could listen in.",
            Self::Port => {
                "Leave out the number after the colon. AI programs only come to port 443."
            }
            Self::Home => "Nobody on the internet can reach this address.",
        })
    }
}

impl Address {
    /// Reads what someone pasted.
    pub fn read(text: &str) -> Result<Self, NoAddress> {
        let text = text.trim();
        let whole = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
        let url = Url::parse(&whole).map_err(|_| NoAddress::Strange)?;
        match url.scheme() {
            "https" => {}
            "http" => return Err(NoAddress::Open),
            _ => return Err(NoAddress::Strange),
        }
        if !matches!(url.path(), "" | "/" | "/mcp" | "/mcp/")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(NoAddress::Strange);
        }
        if url.port().is_some() {
            return Err(NoAddress::Port);
        }
        // An address made of numbers has no certificate, and a name without a dot is one at home.
        let host = url.domain().ok_or(NoAddress::Home)?.trim_end_matches('.');
        let end = host.rsplit_once('.').map(|(_, end)| end).ok_or(NoAddress::Home)?;
        if ["local", "localhost", "internal", "lan", "home", "test"].contains(&end) {
            return Err(NoAddress::Home);
        }
        Ok(Self(host.to_owned()))
    }

    pub fn host(&self) -> &str {
        &self.0
    }

    /// The part that all addresses here begin with.
    pub fn start(&self) -> String {
        format!("https://{}", self.0)
    }

    /// What someone types into an AI program.
    pub fn whole(&self) -> String {
        format!("https://{}/mcp", self.0)
    }

    /// Whether the header `Host` of a request names this address. A website can bring the browser of a
    /// person to a port of their own computer, but not with the name of another address.
    pub(crate) fn is_host(&self, header: &str) -> bool {
        let name = header.strip_suffix(":443").unwrap_or(header);
        name.eq_ignore_ascii_case(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_what_someone_pastes() {
        for text in [
            "https://my-pc.tail1234.ts.net",
            " https://My-PC.tail1234.ts.net/\n",
            "my-pc.tail1234.ts.net",
            "https://my-pc.tail1234.ts.net/mcp",
            "https://my-pc.tail1234.ts.net:443/",
        ] {
            let address = Address::read(text).unwrap();
            assert_eq!(address.whole(), "https://my-pc.tail1234.ts.net/mcp", "{text}");
        }
        for (text, why) in [
            ("", NoAddress::Strange),
            ("http://my-pc.ts.net", NoAddress::Open),
            ("ftp://my-pc.ts.net", NoAddress::Strange),
            ("https://my-pc.ts.net/other", NoAddress::Strange),
            ("https://me@my-pc.ts.net/", NoAddress::Strange),
            ("https://my-pc.ts.net/?a", NoAddress::Strange),
            ("https://my-pc.ts.net:8443", NoAddress::Port),
            ("https://100.64.1.2", NoAddress::Home),
            ("https://my-pc", NoAddress::Home),
            ("https://nas.local", NoAddress::Home),
        ] {
            assert_eq!(Address::read(text), Err(why), "{text}");
        }
    }

    #[test]
    fn knows_its_own_name_only() {
        let address = Address::read("my-pc.ts.net").unwrap();
        for host in ["my-pc.ts.net", "MY-PC.ts.net:443"] {
            assert!(address.is_host(host), "{host}");
        }
        for host in ["", "127.0.0.1:20000", "my-pc.ts.net:80", "evil.my-pc.ts.net", "my-pc.ts.net."]
        {
            assert!(!address.is_host(host), "{host}");
        }
    }
}
