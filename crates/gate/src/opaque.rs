//! Keeps pages and data of other websites away from the process of a page.
//!
//! A page may show pictures and run scripts of other websites, but not read them. Its process gets
//! the bytes, though, because it draws the picture. So a hacked page could ask for any address as if
//! it were a picture, and read the answer. Whatever is neither a picture nor a script nor another
//! part of a page stays out of the process.
//!
//! The [standard](https://fetch.spec.whatwg.org/#orb) also has to know whether something is a script,
//! which needs a script engine. This looks for what starts like a page or like data instead, as Chrome
//! does.

use net_traits::request::{Destination, Request, RequestMode};
use net_traits::response::{Response, ResponseType};

/// How much of an answer it takes to see what it is.
pub const ENOUGH: usize = 1024;

/// Kinds of files that no page can use as a part of itself, without the ones that a script or
/// a picture can have by mistake.
const NEVER_PARTS: [&str; 24] = [
    "application/gzip",
    "application/msexcel",
    "application/mspowerpoint",
    "application/msword",
    "application/msword-template",
    "application/pdf",
    "application/vnd.ces-quickpoint",
    "application/vnd.ms-excel",
    "application/vnd.ms-powerpoint",
    "application/vnd.ms-word",
    "application/vnd.msword",
    "application/x-gzip",
    "application/x-protobuf",
    "application/x-protobuffer",
    "application/zip",
    "multipart/byteranges",
    "multipart/signed",
    "text/csv",
    "text/event-stream",
    "text/vtt",
    "application/x-ndjson",
    "application/sql",
    "application/dns-message",
    "application/signed-exchange",
];

/// What to do with an answer that a page can't read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glance {
    /// The page gets it.
    Part,
    /// The page doesn't get it.
    Private,
    /// The first [`ENOUGH`] bytes tell. See [`is_private`].
    Unsure,
}

/// Decides by what the website says about its answer.
pub fn glance(request: &Request, response: &Response) -> Glance {
    if request.mode != RequestMode::NoCors || response.response_type != ResponseType::Opaque {
        return Glance::Part;
    }
    let answer = response.actual_response();
    let kind = kind(answer);
    if NEVER_PARTS.contains(&&*kind)
        || kind.starts_with("application/vnd.openxmlformats-officedocument.")
    {
        return Glance::Private;
    }
    let is_certain = answer
        .headers
        .get("x-content-type-options")
        .is_some_and(|value| value.as_bytes().trim_ascii().eq_ignore_ascii_case(b"nosniff"));
    let is_piece = answer.status.try_code().is_some_and(|code| code == 206);
    match &*kind {
        kind if is_data(kind) || is_page(kind) => {
            if is_certain || is_piece {
                Glance::Private
            } else {
                Glance::Unsure
            }
        }
        "text/plain" if is_certain => Glance::Private,
        kind if is_script(kind) => Glance::Unsure,
        "" | "text/plain" => Glance::Unsure,
        _ => Glance::Part,
    }
}

/// Whether the page may not have an answer that starts like this.
pub fn is_private(response: &Response, start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    let kind = kind(response.actual_response());
    let is_list = is_data(&kind) && start.trim_ascii_start().starts_with(b"[");
    is_list
        || has_guard(start)
        || !is_script(&kind) && (starts_like_page(start) || starts_like_data(start))
}

/// What a page that asks with a script gets in place of a private answer: one without a content. It
/// can't tell the difference, and many websites only want to know whether another one is there. For
/// anything else, the request fails.
pub fn is_told_nothing(request: &Request) -> bool {
    request.destination == Destination::None
}

/// The name of the kind of file, such as `text/html`.
fn kind(answer: &Response) -> String {
    let kind = answer.headers.get_all("content-type").iter().next_back();
    let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

fn is_page(kind: &str) -> bool {
    kind == "text/html"
        || matches!(kind, "text/xml" | "application/xml")
        || (kind.ends_with("+xml") && !matches!(kind, "image/svg+xml" | "application/dash+xml"))
}

fn is_data(kind: &str) -> bool {
    matches!(kind, "application/json" | "text/json") || kind.ends_with("+json")
}

fn is_script(kind: &str) -> bool {
    kind.ends_with("/javascript")
        || kind.ends_with("/x-javascript")
        || kind.ends_with("/ecmascript")
}

/// Whether a text begins with something that breaks a script, which websites put in front of data so
/// that nobody else can run it as one.
fn has_guard(text: &[u8]) -> bool {
    let guards: [&[u8]; 6] = [b")]}'", b"{}&&", b"{} &&", b"for(;;);", b"for (;;);", b"while(1);"];
    guards.iter().any(|guard| text.trim_ascii_start().starts_with(guard))
}

/// Whether a text begins like HTML or XML.
fn starts_like_page(text: &[u8]) -> bool {
    const TAGS: [&str; 17] = [
        "!doctype html",
        "script",
        "html",
        "head",
        "iframe",
        "h1",
        "div",
        "font",
        "table",
        "a",
        "style",
        "title",
        "b",
        "body",
        "br",
        "p",
        "meta",
    ];
    let mut text = text.trim_ascii_start();
    while let Some(comment) = text.strip_prefix(b"<!--") {
        // One that doesn't end here can be in front of anything, also of a script.
        let Some(end) = comment.windows(3).position(|bytes| bytes == b"-->") else { return false };
        // For a script, the comment lasts until the end of the line.
        let rest = &comment[end + 3..];
        let Some(end) = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r')) else {
            return false;
        };
        text = rest[end..].trim_ascii_start();
    }
    let Some(tag) = text.strip_prefix(b"<") else { return false };
    tag.starts_with(b"?xml")
        || TAGS.iter().any(|name| {
            tag.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
                && tag
                    .get(name.len())
                    .is_none_or(|next| next.is_ascii_whitespace() || *next == b'>')
        })
}

/// Whether a text begins like JSON.
fn starts_like_data(text: &[u8]) -> bool {
    let text = text.trim_ascii_start();
    // A name in quotation marks after the bracket can't be the start of a script.
    let Some(name) = text.strip_prefix(b"{").map(<[u8]>::trim_ascii_start) else { return false };
    let Some(name) = name.strip_prefix(b"\"") else { return false };
    let mut bytes = name.iter().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b'\\' => drop(bytes.next()),
            b'"' => return name[at + 1..].trim_ascii_start().starts_with(b":"),
            b'\n' => return false,
            _ => {}
        }
    }
    // The name is longer than what is here.
    true
}

#[cfg(test)]
mod tests {
    use http::HeaderValue;
    use net_traits::response::ResponseType;

    use super::*;
    use crate::test_requests::request;

    fn answer(kind: &'static str, is_certain: bool) -> Response {
        let address = servo_url::ServoUrl::parse("https://bank.example/").unwrap();
        let mut answer = Response::new(
            address,
            net_traits::ResourceFetchTiming::new(net_traits::ResourceTimingType::Resource),
        );
        if !kind.is_empty() {
            answer.headers.insert("content-type", HeaderValue::from_static(kind));
        }
        if is_certain {
            answer.headers.insert("x-content-type-options", HeaderValue::from_static("NoSniff"));
        }
        answer.to_filtered(ResponseType::Opaque)
    }

    #[test]
    fn a_page_gets_only_what_it_can_use() {
        let mut request =
            request("https://bank.example/", Destination::Image, "https://evil.example/").build();
        request.mode = RequestMode::NoCors;
        let look = |kind, is_certain| glance(&request, &answer(kind, is_certain));
        for kind in ["image/png", "text/css", "image/svg+xml", "font/woff2", "video/mp4"] {
            assert_eq!(look(kind, true), Glance::Part, "{kind}");
        }
        assert_eq!(look("text/javascript", true), Glance::Unsure);
        for kind in ["text/html; charset=utf-8", "application/json", "text/xml", "a/b+json"] {
            assert_eq!(look(kind, true), Glance::Private, "{kind}");
            assert_eq!(look(kind, false), Glance::Unsure, "{kind}");
        }
        assert_eq!(look("text/plain", true), Glance::Private);
        assert_eq!(look("", true), Glance::Unsure);
        assert_eq!(look("application/pdf", false), Glance::Private);
        // The website allows this page to read it.
        request.mode = RequestMode::CorsMode;
        assert_eq!(glance(&request, &answer("text/html", true)), Glance::Part);
    }

    #[test]
    fn pages_and_data_are_told_from_scripts() {
        let html = answer("text/html", false);
        let json = answer("application/json", false);
        let script = answer("text/javascript", false);
        for text in [
            "<!doctype html><p>Hello",
            "\u{feff}\n <!-- a -->\n <!-- b --> \r\n<HTML>",
            "<title>Account</title>",
            "<?xml version='1.0'?><a/>",
            "{ \"balance\": 5 }",
            "{\"a\\\"b\" : 1}",
            ")]}'\n[1]",
            "for(;;);{}",
        ] {
            assert!(is_private(&html, text.as_bytes()), "{text}");
        }
        for text in [
            "",
            "show({ \"balance\": 5 })",
            "<!-- \nvar a = 1;",
            "<!--/*--><html><script><!--//*/ a();",
            "/* <html> */ var a;",
            "{ a: 1 }",
            "{ \"use strict\"; a() }",
            "<abc>",
            "GIF89a",
        ] {
            assert!(!is_private(&html, text.as_bytes()), "{text}");
        }
        assert!(is_private(&json, b"[{}]") && !is_private(&html, b"[1].map(alert)"));
        assert!(is_private(&script, b"while(1);[1]") && !is_private(&script, b"{ \"a\": 1 }"));
    }
}
