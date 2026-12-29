//! Signing in: what a program asks for in the browser of the person, and the page that they see then.

use std::sync::LazyLock;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::address::Address;
use crate::keys::{CODE_LETTERS, Said, Wish};

/// Where a grant may go, and which program that is. Only programs that we tried are here. Anywhere
/// else, someone could be waiting for the grant.
const PROGRAMS: [(&str, &str); 2] = [
    ("https://claude.ai/api/mcp/auth_callback", "Claude"),
    ("https://claude.com/api/mcp/auth_callback", "Claude"),
];
/// The longest value in a question.
const LONGEST: usize = 2048;
const LONGEST_NAME: usize = 200;

/// The program that takes its grants here.
pub fn program(redirect: &str) -> Option<(&'static str, &'static str)> {
    PROGRAMS.into_iter().find(|(place, _)| *place == redirect)
}

/// What a program asks for. The page keeps it while the person types the code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    kind: String,
    client: String,
    redirect: String,
    challenge: String,
    method: String,
    /// What the program wants to get back with the grant.
    state: Option<String>,
    resource: Option<String>,
    /// What the person typed.
    pub code: Option<String>,
}

impl Request {
    /// Reads it from an address or a form. Returns nothing if something is there twice, because two
    /// readers could take a different one.
    pub fn read(text: &str) -> Option<Self> {
        let mut request = Self::default();
        let mut seen = Vec::new();
        for (name, value) in form_urlencoded::parse(text.as_bytes()) {
            if value.len() > LONGEST || seen.contains(&name) {
                return None;
            }
            let value = value.into_owned();
            match name.as_ref() {
                "response_type" => request.kind = value,
                "client_id" => request.client = value,
                "redirect_uri" => request.redirect = value,
                "code_challenge" => request.challenge = value,
                "code_challenge_method" => request.method = value,
                "state" => request.state = Some(value),
                "resource" => request.resource = Some(value),
                "code" => request.code = Some(value),
                _ => continue,
            }
            seen.push(name);
        }
        Some(request)
    }

    /// The same question, without what a stranger can write as they like.
    #[cfg(any(fuzzing, test))]
    pub fn without_words(&self) -> Self {
        let state = self.state.as_ref().map(|_| String::new());
        Self { client: String::new(), state, ..self.clone() }
    }

    /// What the program gets if the person agrees. Nothing if this doesn't come from one that we know.
    pub fn wish(&self, address: &Address) -> Option<Wish> {
        let (redirect, name) = program(&self.redirect)?;
        let is_print = |text: &str| {
            text.len() == 43
                && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        };
        let is_fine = self.kind == "code"
            && self.method == "S256"
            && is_print(&self.challenge)
            && (1..=LONGEST_NAME).contains(&self.client.len())
            && self.resource.as_ref().is_none_or(|resource| is_ours(resource, address));
        let (client, challenge) = (self.client.clone(), self.challenge.clone());
        is_fine.then_some(Wish { name, client, redirect, challenge })
    }

    /// The address that takes the person back to the program, with one of these: `code` and the grant,
    /// or `error` and why not.
    pub fn way_back(&self, wish: &Wish, what: &str, value: &str, address: &Address) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        query.append_pair(what, value);
        if let Some(state) = &self.state {
            query.append_pair("state", state);
        }
        query.append_pair("iss", &address.start());
        format!("{}?{}", wish.redirect, query.finish())
    }
}

/// Whether a program means this front desk. Some leave out the path.
pub fn is_ours(resource: &str, address: &Address) -> bool {
    let resource = resource.strip_suffix('/').unwrap_or(resource);
    resource == address.whole() || resource == address.start()
}

/// Says to programs what this place is, and where to get keys.
pub fn about_resource(address: &Address) -> Value {
    json!({
        "resource": address.whole(),
        "resource_name": hedgewren_core::NAME,
        "authorization_servers": [address.start()],
        "bearer_methods_supported": ["header"],
    })
}

/// Says to programs how to get keys.
pub fn about_keys(address: &Address) -> Value {
    let start = address.start();
    json!({
        "issuer": start,
        "authorization_endpoint": format!("{start}/authorize"),
        "token_endpoint": format!("{start}/token"),
        "registration_endpoint": format!("{start}/register"),
        "revocation_endpoint": format!("{start}/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "authorization_response_iss_parameter_supported": true,
    })
}

/// Answers a program that introduces itself. Nothing has to be remembered: the name says nothing about
/// who it is, and the grant goes only to a place that we know.
pub fn register(body: &[u8]) -> Result<Value, &'static str> {
    let about: Value = serde_json::from_slice(body).map_err(|_| "invalid_client_metadata")?;
    let places = about["redirect_uris"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is_known = |place: &Value| place.as_str().and_then(program).is_some();
    if places.is_empty() || !places.iter().all(is_known) {
        return Err("invalid_redirect_uri");
    }
    Ok(json!({
        "client_id": crate::keys::new_key(),
        "client_id_issued_at": crate::now(),
        "redirect_uris": places,
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
    }))
}

/// The look of the pages: Moss, by day and by night. See `docs/DESIGN.md`.
const STYLE: &str = "\
:root{--ground:#d9eace;--paper:#f7fbf2;--ink:#142b22;--faded:#2c5a47}\
@media(prefers-color-scheme:dark){:root{--ground:#1d3c30;--paper:#142b22;--ink:#ebf4de;--faded:#adcea7}}\
*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:24px;background:var(--ground);\
color:var(--ink);font:16px/1.5 'Atkinson Hyperlegible Next',system-ui,sans-serif}\
main{width:100%;max-width:440px}\
h1{font-size:28px;line-height:1.2;margin:0 0 16px}\
p{margin:0 0 16px}\
input,form{margin:0 0 16px}\
label{display:block;font-weight:bold;margin-bottom:8px}\
input,button{font:inherit;color:var(--ink);width:100%;min-height:48px;border-radius:0;padding:8px 12px}\
input{background:var(--paper);border:2px solid var(--faded);font-size:28px;letter-spacing:4px;\
text-align:center}\
input:focus-visible,button:focus-visible{outline:2px solid var(--ink);outline-offset:2px}\
button{border:0;background:var(--ink);color:var(--ground);font-weight:bold;cursor:pointer}\
[role=alert]{border:2px solid var(--ink);padding:8px 12px}";

/// The only things that a page may do: have this look, and send its form here. The answer to that leads
/// back to the program.
pub static POLICY: LazyLock<String> = LazyLock::new(|| {
    let style = BASE64_STANDARD.encode(digest(&SHA256, STYLE.as_bytes()));
    format!(
        "default-src 'none'; style-src 'sha256-{style}'; form-action 'self' https://claude.ai \
         https://claude.com; frame-ancestors 'none'; base-uri 'none'"
    )
});

/// The page with the field for the code. `said` is what came of the last try.
pub fn ask_for_code(request: &Request, wish: &Wish, said: Option<Said>) -> String {
    let mut kept = String::new();
    for (name, value) in [
        ("response_type", Some(&request.kind)),
        ("client_id", Some(&request.client)),
        ("redirect_uri", Some(&request.redirect)),
        ("code_challenge", Some(&request.challenge)),
        ("code_challenge_method", Some(&request.method)),
        ("state", request.state.as_ref()),
        ("resource", request.resource.as_ref()),
    ] {
        if let Some(value) = value {
            kept += &format!("<input type=hidden name={name} value=\"{}\">", escape(value));
        }
    }
    let alert = match said {
        Some(Said::Wrong) => "<p role=alert>That isn't the code. Look at it again.</p>",
        _ => "",
    };
    let program = wish.name;
    page(
        &format!("Let {program} use Hedgewren"),
        &format!(
            "<p>{program} gets clean pages on your computer, where nobody is signed in, unless you choose \
             real tabs for it in the settings of Hedgewren. It never gets your files or your home \
             network.</p>{alert}<form method=post action=/authorize>{kept}\
             <label for=code>The code in the window of Hedgewren</label>\
             <input id=code name=code inputmode=numeric autocomplete=one-time-code \
             maxlength={} required autofocus>\
             <p>Go on only if you added Hedgewren to your own {program} a moment ago. If someone \
             sent you here, close this page.</p>\
             <button>Go on</button></form>\
             <p>Then press Allow in the window of Hedgewren. This page waits for it.</p>",
            CODE_LETTERS + 2
        ),
    )
}

/// The page if there is no code to type.
pub fn no_code() -> String {
    page(
        "There is no code at the moment",
        "<p>Open Hedgewren on your computer, go to Settings, Agent, and press Pair a program. A code \
         shows there for five minutes. Then start again in your AI program.</p>",
    )
}

/// The page for a question that makes no sense.
pub fn wrong_question() -> String {
    page(
        "This doesn't work with Hedgewren",
        "<p>The program that sent you here isn't one that Hedgewren knows. At the moment, that is only \
         Claude.</p>",
    )
}

/// The page at the address itself.
pub fn nothing_here() -> String {
    page(
        "Hedgewren",
        "<p>This address is for an AI program and not for a browser. Add it there as a connector.</p>",
    )
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width\"><title>{title}</title>\
         <style>{STYLE}</style><main><h1>{title}</h1>{body}</main></html>"
    )
}

fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => safe += "&amp;",
            '<' => safe += "&lt;",
            '>' => safe += "&gt;",
            '"' => safe += "&quot;",
            '\'' => safe += "&#39;",
            letter => safe.push(letter),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUESTION: &str = "response_type=code&client_id=abc&redirect_uri=https%3A%2F%2Fclaude.ai%2F\
        api%2Fmcp%2Fauth_callback&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&\
        code_challenge_method=S256&state=a%26b%22%3E&scope=x&resource=https%3A%2F%2Fpc.ts.net%2Fmcp";

    fn address() -> Address {
        Address::read("pc.ts.net").unwrap()
    }

    #[test]
    fn only_programs_that_we_know_can_ask() {
        let request = Request::read(QUESTION).unwrap();
        let wish = request.wish(&address()).unwrap();
        assert_eq!((wish.name, wish.client.as_str()), ("Claude", "abc"));
        for (from, to) in [
            ("claude.ai", "claude.ai.evil.example"),
            ("claude.ai", "CLAUDE.ai"),
            ("auth_callback", "auth_callback%2F.."),
            ("https%3A%2F%2Fclaude", "http%3A%2F%2Fclaude"),
            ("response_type=code", "response_type=token"),
            ("S256", "plain"),
            ("E9Mel", "E9M"),
            ("client_id=abc", "client_id="),
            ("pc.ts.net", "other.ts.net"),
        ] {
            let request = Request::read(&QUESTION.replace(from, to)).unwrap();
            assert_eq!(request.wish(&address()), None, "{to}");
        }
        assert!(Request::read(&format!("{QUESTION}&redirect_uri=https://evil.example")).is_none());
        // Some programs leave this out.
        let old = QUESTION.split("&resource").next().unwrap();
        assert!(Request::read(old).unwrap().wish(&address()).is_some());
    }

    #[test]
    fn the_way_back_has_what_the_program_sent() {
        let request = Request::read(QUESTION).unwrap();
        let wish = request.wish(&address()).unwrap();
        assert_eq!(
            request.way_back(&wish, "code", "x&y", &address()),
            "https://claude.ai/api/mcp/auth_callback?code=x%26y&state=a%26b%22%3E&\
             iss=https%3A%2F%2Fpc.ts.net"
        );
    }

    #[test]
    fn a_page_shows_nothing_that_it_was_given() {
        let request = Request::read(QUESTION).unwrap();
        let wish = request.wish(&address()).unwrap();
        let page = ask_for_code(&request, &wish, Some(Said::Wrong));
        assert!(page.contains(r#"value="a&amp;b&quot;&gt;""#), "{page}");
        assert!(page.contains("role=alert>That isn't"));
        assert!(!ask_for_code(&request, &wish, None).contains("role=alert>"));
        assert!(POLICY.contains("default-src 'none'"));
    }

    #[test]
    fn a_program_can_introduce_itself() {
        let known = br#"{"redirect_uris":["https://claude.ai/api/mcp/auth_callback"]}"#;
        let answer = register(known).unwrap();
        assert_eq!(answer["token_endpoint_auth_method"], "none");
        assert!(answer["client_id"].as_str().unwrap().len() > 20);
        for (body, why) in [
            (&b"{"[..], "invalid_client_metadata"),
            (b"{}", "invalid_redirect_uri"),
            (br#"{"redirect_uris":[]}"#, "invalid_redirect_uri"),
            (
                br#"{"redirect_uris":["https://claude.ai/api/mcp/auth_callback","https://evil.example"]}"#,
                "invalid_redirect_uri",
            ),
        ] {
            assert_eq!(register(body), Err(why));
        }
    }

    #[test]
    fn programs_find_everything() {
        let about = about_resource(&address());
        assert_eq!(about["resource"], "https://pc.ts.net/mcp");
        let keys = about_keys(&address());
        assert_eq!(about["authorization_servers"][0], keys["issuer"]);
        // With this, programs would bring an address that the front desk has to open.
        assert_eq!(keys.get("client_id_metadata_document_supported"), None);
    }
}
