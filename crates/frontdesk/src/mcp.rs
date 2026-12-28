//! Checks what a program sends, and gives it a number of our own.
//!
//! The Model Context Protocol says some things twice, in headers and in the message, so that machines
//! on the way can read them. If the two differ, someone may want to fool one of the readers, so such a
//! message ends here. See "Streamable HTTP" in the version of 28 July 2026.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

/// The version in which every message says what it needs. Older ones begin with a greeting.
const VERSION: &str = "2026-07-28";
const OLDER: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

const NOT_JSON: i64 = -32700;
const NOT_A_REQUEST: i64 = -32600;
const NO_SUCH_METHOD: i64 = -32601;
const HEADER_MISMATCH: i64 = -32020;
const WRONG_VERSION: i64 = -32022;
/// For what is wrong with the front desk and not with the question.
const OUR_FAULT: i64 = -32000;

/// The headers that belong to a message.
#[derive(Clone, Copy, Debug, Default)]
pub struct Headers<'a> {
    pub version: Option<&'a str>,
    pub method: Option<&'a str>,
    pub name: Option<&'a str>,
}

/// What a program sent.
#[derive(Debug, PartialEq)]
pub enum Message {
    /// It waits for an answer.
    Request(Request),
    /// It doesn't want the answer to the request with this number any more.
    Cancels(Value),
    /// There is nothing to do.
    Nothing,
}

#[derive(Debug, PartialEq)]
pub struct Request {
    /// The number that the program gave it. Another conversation may use the same one.
    pub id: Value,
    message: Value,
    is_modern: bool,
}

/// An answer to a message: the status of HTTP, and one JSON object.
#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl Message {
    pub fn read(headers: &Headers, body: &[u8]) -> Result<Self, Reply> {
        let wrong = |code, words: &str| Err(error(400, &Value::Null, code, words));
        let Ok(message) = serde_json::from_slice::<Value>(body) else {
            return wrong(NOT_JSON, "This is not JSON.");
        };
        let (true, Some(method)) = (message.is_object(), message["method"].as_str()) else {
            return wrong(NOT_A_REQUEST, "Send one request or notification.");
        };
        let id = message.get("id").cloned();
        if id.as_ref().is_some_and(|id| !id.is_string() && !id.is_number()) {
            return wrong(NOT_A_REQUEST, "The id has to be a string or a number.");
        }
        let parameters = &message["params"];
        let version = parameters["_meta"].get(VERSION_KEY);
        let is_modern = version.is_some() || headers.version == Some(VERSION);
        let id_or_none = id.as_ref().unwrap_or(&Value::Null);
        if let Some(version) = headers.version
            && version != VERSION
            && !OLDER.contains(&version)
        {
            let mut reply = error(400, id_or_none, WRONG_VERSION, "Unsupported protocol version");
            let supported: Vec<_> = [VERSION].into_iter().chain(OLDER).collect();
            reply.body["error"]["data"] = json!({ "supported": supported, "requested": version });
            return Err(reply);
        }
        // The revision says nothing about the headers of a notification, but none may lie.
        let mismatch = |header, is: Option<&str>, wanted: Option<&str>| {
            let is_fine = is == wanted || is.is_none() && id.is_none();
            let words = format!("{header} doesn't fit the message.");
            if is_fine { Ok(()) } else { Err(error(400, id_or_none, HEADER_MISMATCH, &words)) }
        };
        if is_modern {
            mismatch("MCP-Protocol-Version", headers.version, version.and_then(Value::as_str))?;
            mismatch("Mcp-Method", headers.method, Some(method))?;
            if method == "tools/call" {
                let name = headers.name.and_then(decode);
                mismatch("Mcp-Name", name.as_deref(), parameters["name"].as_str())?;
            }
        }
        Ok(match id {
            Some(id) => Self::Request(Request { id, message, is_modern }),
            None if method == "notifications/cancelled" => {
                Self::Cancels(parameters["requestId"].clone())
            }
            None => Self::Nothing,
        })
    }
}

impl Request {
    /// The line for the browser, with a number that nobody else uses.
    pub fn line(mut self, number: u64) -> (String, Asked) {
        let asked = Asked { id: self.id, is_modern: self.is_modern };
        self.message["id"] = json!(number);
        // `serde_json` writes everything into one line, and line breaks in a text as `\n`.
        (self.message.to_string(), asked)
    }
}

/// What to remember of a request until there is an answer.
#[derive(Clone, Debug)]
pub struct Asked {
    pub id: Value,
    is_modern: bool,
}

impl Asked {
    /// The reply for a program, made from the line of the browser.
    pub fn reply(&self, mut answer: Value) -> Reply {
        answer["id"] = self.id.clone();
        let status = match answer["error"]["code"].as_i64() {
            Some(NO_SUCH_METHOD) if self.is_modern => 404,
            Some(WRONG_VERSION | NOT_A_REQUEST | NOT_JSON) => 400,
            _ => 200,
        };
        Reply { status, body: answer }
    }

    /// The reply if there is no answer.
    pub fn fails(&self, words: &str) -> Reply {
        error(200, &self.id, OUR_FAULT, words)
    }
}

/// The number of the request that a line of the browser answers, and the line. Other lines are for
/// programs that listen all the time, which nobody can do here.
pub fn answer(line: &str) -> Option<(u64, Value)> {
    let answer: Value = serde_json::from_str(line).ok()?;
    let number = answer.get("id")?.as_u64()?;
    Some((number, answer))
}

/// The line that tells the browser that nobody waits for this number any more.
pub fn cancel(number: u64) -> String {
    let parameters = json!({ "requestId": number });
    json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": parameters })
        .to_string()
}

/// A header with letters that HTTP doesn't take comes in Base64.
fn decode(value: &str) -> Option<String> {
    let Some(inner) = value.strip_prefix("=?base64?").and_then(|rest| rest.strip_suffix("?="))
    else {
        return Some(value.to_owned());
    };
    String::from_utf8(BASE64_STANDARD.decode(inner).ok()?).ok()
}

fn error(status: u16, id: &Value, code: i64, message: &str) -> Reply {
    let mut body = json!({ "jsonrpc": "2.0", "error": { "code": code, "message": message } });
    if !id.is_null() {
        body["id"] = id.clone();
    }
    Reply { status, body }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers<'a>(version: &'a str, method: &'a str, name: &'a str) -> Headers<'a> {
        let some = |text: &'a str| (!text.is_empty()).then_some(text);
        Headers { version: some(version), method: some(method), name: some(name) }
    }

    fn modern(method: &str, name: &str) -> String {
        let meta = json!({ VERSION_KEY: VERSION });
        json!({ "id": "a", "method": method, "params": { "name": name, "_meta": meta } })
            .to_string()
    }

    #[test]
    fn headers_have_to_fit_the_message() {
        let body = modern("tools/call", "click");
        let read = |headers| Message::read(&headers, body.as_bytes());
        assert!(matches!(
            read(headers(VERSION, "tools/call", "click")),
            Ok(Message::Request(request)) if request.id == "a"
        ));
        assert!(read(headers(VERSION, "tools/call", "=?base64?Y2xpY2s=?=")).is_ok());
        for wrong in [
            headers("", "tools/call", "click"),
            headers("2025-11-25", "tools/call", "click"),
            headers(VERSION, "", "click"),
            headers(VERSION, "tools/list", "click"),
            headers(VERSION, "tools/call", ""),
            headers(VERSION, "tools/call", "read_page"),
            headers(VERSION, "tools/call", "=?base64?!?="),
        ] {
            let reply = read(wrong).unwrap_err();
            assert_eq!((reply.status, &reply.body["error"]["code"]), (400, &json!(-32020)));
            assert_eq!(reply.body["id"], "a");
        }
        // The header alone doesn't make a message a new one.
        let old = br#"{"id":1,"method":"tools/list"}"#;
        assert!(Message::read(&headers(VERSION, "tools/list", ""), old).is_err());
        let strange = Message::read(&headers("1999-01-01", "", ""), old).unwrap_err();
        assert_eq!(strange.body["error"]["code"], WRONG_VERSION);
        assert_eq!(strange.body["error"]["data"]["supported"][0], VERSION);
    }

    #[test]
    fn older_programs_need_no_headers() {
        for version in ["", "2025-03-26", "2025-11-25"] {
            let body = br#"{"id":1,"method":"initialize","params":{}}"#;
            assert!(Message::read(&headers(version, "", ""), body).is_ok(), "{version}");
        }
        let ready = br#"{"method":"notifications/initialized"}"#;
        assert_eq!(Message::read(&Headers::default(), ready), Ok(Message::Nothing));
        let cancel = br#"{"method":"notifications/cancelled","params":{"requestId":7}}"#;
        let cancel = Message::read(&Headers::default(), cancel);
        assert_eq!(cancel, Ok(Message::Cancels(json!(7))));
    }

    #[test]
    fn nonsense_ends_here() {
        for (body, code) in [
            ("", NOT_JSON),
            ("{", NOT_JSON),
            ("7", NOT_A_REQUEST),
            ("[]", NOT_A_REQUEST),
            (r#"[{"id":1,"method":"ping"}]"#, NOT_A_REQUEST),
            (r#"{"id":1,"result":{}}"#, NOT_A_REQUEST),
            (r#"{"id":null,"method":"ping"}"#, NOT_A_REQUEST),
            (r#"{"id":{},"method":"ping"}"#, NOT_A_REQUEST),
        ] {
            let reply = Message::read(&Headers::default(), body.as_bytes()).unwrap_err();
            assert_eq!((reply.status, reply.body["error"]["code"].as_i64()), (400, Some(code)));
        }
    }

    #[test]
    fn a_request_gets_a_number_of_our_own() {
        let body = "{\"id\":\"7\",\"method\":\"tools/call\",\"params\":{\"a\":\"x\\ny\"}}";
        let Ok(Message::Request(request)) = Message::read(&Headers::default(), body.as_bytes())
        else {
            panic!()
        };
        let (line, asked) = request.line(42);
        assert!(!line.contains('\n'));
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!((&line["id"], &line["params"]["a"]), (&json!(42), &json!("x\ny")));

        let (number, given) = answer(r#"{"jsonrpc":"2.0","id":42,"result":{}}"#).unwrap();
        assert_eq!(number, 42);
        let reply = asked.reply(given);
        assert_eq!((reply.status, &reply.body["id"]), (200, &json!("7")));
        assert_eq!(asked.fails("No.").body["id"], "7");
        assert_eq!(answer(r#"{"method":"notifications/progress"}"#), None);
        assert!(cancel(42).contains(r#""requestId":42"#));

        // Only the new version has a status for this.
        let unknown = || json!({ "error": { "code": NO_SUCH_METHOD } });
        assert_eq!(asked.reply(unknown()).status, 200);
        let asked = Asked { is_modern: true, ..asked };
        assert_eq!(asked.reply(unknown()).status, 404);
    }
}
