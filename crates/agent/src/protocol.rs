//! The Model Context Protocol, as far as a browser needs it.
//!
//! Every line is one JSON message. Since the version of July 2026, every request says which version
//! it speaks. Older programs start with a greeting instead. Both work here.

use serde_json::{Value, json};

use crate::tools::{self, Order};

const VERSION: &str = "2026-07-28";
/// The versions that start with a greeting, the newest one first.
const VERSIONS_WITH_GREETING: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";
const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";

/// Where a line has the place of a file.
const FILE_KEY: &str = "hedgewren/file";

const NOT_JSON: i32 = -32700;
const NOT_A_REQUEST: i32 = -32600;
const NO_SUCH_METHOD: i32 = -32601;
const WRONG_PARAMETERS: i32 = -32602;
const WRONG_VERSION: i32 = -32022;

/// How long a program may remember the list of tools. It only changes with a new Hedgewren.
const LASTING: u32 = 3_600_000;

/// What to do with a message.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    /// The browser has nothing to do with it. This line is the whole answer.
    Reply(String),
    Call(Call),
    /// Nobody waits for the call with this number any more.
    Cancelled(Value),
    Nothing,
}

/// Something the browser has to do.
#[derive(Debug, PartialEq)]
pub struct Call {
    /// The number that the agent gave it.
    pub id: Value,
    /// What to do, or what is wrong with the question.
    pub order: Result<Order, String>,
    is_modern: bool,
    /// The number under which the agent wants to hear how far it is.
    pub progress: Option<Value>,
}

/// What came of a call.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub picture: Option<Picture>,
    pub failed: bool,
    /// Where the browser wrote what is too big for an answer. Agents read that in the text. A command
    /// in a terminal gets it here.
    pub file: Option<String>,
}

/// A picture for an agent.
#[derive(Debug, PartialEq)]
pub struct Picture {
    /// What kind of file it is, such as `image/webp`.
    pub kind: &'static str,
    /// The file, in Base64.
    pub data: String,
}

/// Reads one line from an agent on this computer.
pub fn read(line: &str) -> Incoming {
    read_from(line, false)
}

/// Reads one line from an agent that works somewhere else. It only gets clean pages, so it learns
/// nothing of the rest.
pub fn read_from_afar(line: &str) -> Incoming {
    read_from(line, true)
}

fn read_from(line: &str, is_afar: bool) -> Incoming {
    let instructions = if is_afar { tools::INSTRUCTIONS_AFAR } else { tools::INSTRUCTIONS };
    if line.trim().is_empty() {
        return Incoming::Nothing;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return error(&Value::Null, NOT_JSON, "This is not JSON.", None);
    };
    let parameters = &message["params"];
    let (Some(method), id) = (message["method"].as_str(), message.get("id")) else {
        // It may be an answer, but this browser never asks for anything.
        return match message.is_object() {
            true => Incoming::Nothing,
            false => error(&Value::Null, NOT_A_REQUEST, "Send one message per line.", None),
        };
    };
    let Some(id) = id else {
        return match method {
            "notifications/cancelled" => Incoming::Cancelled(parameters["requestId"].clone()),
            _ => Incoming::Nothing,
        };
    };

    let version = parameters["_meta"].get(VERSION_KEY);
    let is_modern = version.is_some();
    if let Some(version) = version {
        if version != VERSION {
            let mut supported = vec![VERSION];
            supported.extend(VERSIONS_WITH_GREETING);
            let data = json!({ "supported": supported, "requested": version });
            return error(id, WRONG_VERSION, "Unsupported protocol version", Some(data));
        }
        if !parameters["_meta"][CAPABILITIES_KEY].is_object() {
            let message = format!("{CAPABILITIES_KEY} is missing.");
            return error(id, WRONG_PARAMETERS, &message, None);
        }
    }

    match method {
        "server/discover" if is_modern => {
            let found = json!({
                "supportedVersions": [VERSION],
                "capabilities": { "tools": {} },
                "instructions": instructions,
                "_meta": { SERVER_KEY: server() },
                "ttlMs": LASTING,
                "cacheScope": "public",
            });
            result(id, found, is_modern)
        }
        "initialize" if !is_modern => {
            let wanted = parameters["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS_WITH_GREETING.into_iter().find(|version| *version == wanted);
            let greeting = json!({
                "protocolVersion": version.unwrap_or(VERSIONS_WITH_GREETING[0]),
                "capabilities": { "tools": {} },
                "serverInfo": server(),
                "instructions": instructions,
            });
            result(id, greeting, is_modern)
        }
        "ping" if !is_modern => result(id, json!({}), is_modern),
        "tools/list" => {
            let list = if is_afar { tools::list_afar() } else { tools::list() };
            let mut list = json!({ "tools": list });
            if is_modern {
                list["ttlMs"] = json!(LASTING);
                list["cacheScope"] = json!("public");
            }
            result(id, list, is_modern)
        }
        "tools/call" => {
            let name = parameters["name"].as_str().unwrap_or_default();
            let order = match is_afar {
                true => Order::read_afar(name, &parameters["arguments"]),
                false => Order::read(name, &parameters["arguments"]),
            };
            match order {
                Some(order) => {
                    let progress = parameters["_meta"].get("progressToken").cloned();
                    Incoming::Call(Call { id: id.clone(), order, is_modern, progress })
                }
                None => error(id, WRONG_PARAMETERS, &format!("Unknown tool: {name}"), None),
            }
        }
        _ => error(id, NO_SUCH_METHOD, &format!("Unknown method: {method}"), None),
    }
}

/// The name of the program that wrote this line, if it says so, in words for the person.
pub fn program(line: &str) -> Option<String> {
    const MOST: usize = 40;
    let message: Value = serde_json::from_str(line).ok()?;
    let parameters = &message["params"];
    let about = parameters["_meta"].get(CLIENT_KEY).or(parameters.get("clientInfo"))?;
    let name = about["name"].as_str()?;
    // Some use a name that is meant for other programs.
    for (start, known) in [
        ("claude-code", "Claude Code"),
        ("claude", "Claude"),
        ("cursor", "Cursor"),
        ("codex", "Codex"),
        ("visual studio code", "VS Code"),
    ] {
        if name.to_lowercase().starts_with(start) {
            return Some(known.to_owned());
        }
    }
    let name = about["title"].as_str().unwrap_or(name);
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().filter(|letter| !letter.is_control()).take(MOST).collect();
    (!name.is_empty()).then_some(name)
}

/// The line that answers a call.
pub fn answer(call: &Call, answer: Answer) -> String {
    let mut content = vec![json!({ "type": "text", "text": answer.text })];
    if let Some(Picture { kind, data }) = answer.picture {
        content.push(json!({ "type": "image", "data": data, "mimeType": kind }));
    }
    let mut result = json!({ "content": content, "isError": answer.failed });
    if let Some(file) = answer.file {
        result["_meta"] = json!({ FILE_KEY: file });
    }
    result_line(&call.id, result, call.is_modern)
}

/// How a line says how far a call is.
const PROGRESS: &str = "notifications/progress";

/// The line that says how far a call is. `token` is what the agent gave the call for that.
pub fn progress(token: &Value, done: usize, total: usize, message: &str) -> String {
    let progress = json!({
        "progressToken": token,
        "progress": done,
        "total": total,
        "message": message,
    });
    json!({ "jsonrpc": "2.0", "method": PROGRESS, "params": progress }).to_string()
}

/// The token in a line that says how far a call is.
pub fn token(line: &Value) -> Option<&Value> {
    (line["method"] == PROGRESS).then(|| &line["params"]["progressToken"])
}

/// The place of the file that belongs to an answer.
pub fn file(line: &Value) -> Option<&str> {
    line["result"]["_meta"][FILE_KEY].as_str()
}

fn server() -> Value {
    json!({ "name": "hedgewren", "title": "Hedgewren", "version": env!("CARGO_PKG_VERSION") })
}

fn result(id: &Value, result: Value, is_modern: bool) -> Incoming {
    Incoming::Reply(result_line(id, result, is_modern))
}

fn result_line(id: &Value, mut result: Value, is_modern: bool) -> String {
    if is_modern {
        result["resultType"] = json!("complete");
    }
    // `serde_json` writes everything into one line, and line breaks in a text as `\n`.
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error(id: &Value, code: i32, message: &str, data: Option<Value>) -> Incoming {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    Incoming::Reply(json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(line: &str) -> Value {
        match read(line) {
            Incoming::Reply(line) => serde_json::from_str(&line).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    fn modern(method: &str, version: &str, parameters: Value) -> String {
        let mut parameters = parameters;
        parameters["_meta"] = json!({ VERSION_KEY: version, CAPABILITIES_KEY: {} });
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": parameters }).to_string()
    }

    #[test]
    fn greets_older_programs_in_their_version() {
        for (wanted, given) in
            [("2025-06-18", "2025-06-18"), ("2024-11-05", "2024-11-05"), ("1999", "2025-11-25")]
        {
            let greeting = reply(&format!(
                r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"{wanted}","capabilities":{{}}}}}}"#
            ));
            assert_eq!(greeting["id"], 0);
            assert_eq!(greeting["result"]["protocolVersion"], given);
            assert_eq!(greeting["result"].get("resultType"), None);
        }
        let ready = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(read(ready), Incoming::Nothing);
        let ping = reply(r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#);
        assert_eq!(ping, json!({ "jsonrpc": "2.0", "id": "a", "result": {} }));
    }

    #[test]
    fn newer_programs_need_no_greeting() {
        let found = reply(&modern("server/discover", VERSION, json!({})));
        assert_eq!(found["result"]["supportedVersions"], json!([VERSION]));
        assert_eq!(found["result"]["resultType"], "complete");
        let list = reply(&modern("tools/list", VERSION, json!({})));
        assert_eq!(list["result"]["cacheScope"], "public");
        assert!(list["result"]["tools"].as_array().unwrap().len() > 5);
    }

    #[test]
    fn an_agent_from_afar_knows_only_clean_pages() {
        let reply = |line: &str| match read_from_afar(line) {
            Incoming::Reply(line) => line,
            other => panic!("{other:?}"),
        };
        let greeting = reply(r#"{"id":1,"method":"initialize","params":{}}"#);
        assert!(greeting.contains("clean page") && !greeting.contains("read_open_page"));
        let list = reply(r#"{"id":1,"method":"tools/list"}"#);
        assert!(!list.contains("read_open_page") && !list.contains(r#""clean":{"#), "{list}");
        // Nothing here can open a file on that computer.
        assert!(!list.contains("in a file") && !list.contains("as a file"), "{list}");

        let call = |name: &str, arguments: Value| {
            let parameters = json!({ "name": name, "arguments": arguments });
            let line = json!({ "id": 1, "method": "tools/call", "params": parameters });
            match read_from_afar(&line.to_string()) {
                Incoming::Call(call) => call.order,
                other => panic!("{other:?}"),
            }
        };
        for arguments in
            [json!({ "address": "a.example" }), json!({ "address": "a.example", "clean": false })]
        {
            let order = call("open_page", arguments).unwrap();
            assert!(matches!(order.tool, tools::Tool::OpenPage { clean: true, .. }));
        }
        assert!(call("click", json!({ "tab": "c1", "ref": "e1" })).is_ok());
        // The tab of the person.
        assert!(call("click", json!({ "tab": "t1", "ref": "e1" })).is_err());
        assert!(call("open_page", json!({ "tab": "t1", "address": "a.example" })).is_err());
        let open = r#"{"id":1,"method":"tools/call","params":{"name":"read_open_page"}}"#;
        assert!(reply(open).contains("Unknown tool"));
    }

    #[test]
    fn says_what_is_wrong() {
        let wrong = reply(&modern("tools/list", "2099-01-01", json!({})));
        assert_eq!(wrong["error"]["code"], WRONG_VERSION);
        assert_eq!(wrong["error"]["data"]["requested"], "2099-01-01");
        assert_eq!(wrong["error"]["data"]["supported"][0], VERSION);
        for (line, code) in [
            ("{", NOT_JSON),
            ("[]", NOT_A_REQUEST),
            (r#"{"id":1,"method":"server/discover"}"#, NO_SUCH_METHOD),
            (r#"{"id":1,"method":"resources/list"}"#, NO_SUCH_METHOD),
            (r#"{"id":1,"method":"tools/call","params":{"name":"rm"}}"#, WRONG_PARAMETERS),
        ] {
            assert_eq!(reply(line)["error"]["code"], code, "{line}");
        }
    }

    #[test]
    fn programs_have_names_for_people() {
        let greeting = |about: Value| {
            let message = json!({ "method": "initialize", "params": { "clientInfo": about } });
            program(&message.to_string())
        };
        assert_eq!(greeting(json!({ "name": "claude-ai" })).unwrap(), "Claude");
        assert_eq!(greeting(json!({ "name": "claude-code" })).unwrap(), "Claude Code");
        let other = greeting(json!({ "name": "my-tool", "title": "My\ntool" }));
        assert_eq!(other.unwrap(), "My tool");
        assert_eq!(greeting(json!({ "name": " " })), None);
        let line = json!({ "method": "tools/list", "params": { "_meta": { CLIENT_KEY: { "name": "a" } } } });
        assert_eq!(program(&line.to_string()).unwrap(), "a");
        assert_eq!(program("{"), None);
    }

    #[test]
    fn a_call_keeps_its_number() {
        let line = r#"{"id":"x","method":"tools/call","params":{"name":"read_page","arguments":{"tab":"t1"}}}"#;
        let Incoming::Call(call) = read(line) else { panic!() };
        assert!(call.order.is_ok());
        let text = "one\ntwo".to_owned();
        let picture = Picture { kind: "image/webp", data: "AA==".to_owned() };
        let line = answer(&call, Answer { text, picture: Some(picture), ..Answer::default() });
        assert!(!line.contains('\n'));
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(file(&line), None);
        assert_eq!(line["id"], "x");
        assert_eq!(line["result"]["content"][0]["text"], "one\ntwo");
        assert_eq!(line["result"]["content"][1]["mimeType"], "image/webp");

        let place = Answer { file: Some("/files/a.csv".to_owned()), ..Answer::default() };
        let line = serde_json::from_str(&answer(&call, place)).unwrap();
        assert_eq!(file(&line), Some("/files/a.csv"));

        assert_eq!(call.progress, None);
        let line = r#"{"id":1,"method":"tools/call","params":{"name":"read_page","_meta":{"progressToken":"p7"}}}"#;
        let Incoming::Call(call) = read(line) else { panic!() };
        let line = progress(&call.progress.unwrap(), 1, 2, "One");
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line["method"], "notifications/progress");
        assert_eq!(token(&line), Some(&json!("p7")));
        let wanted = json!({ "progressToken": "p7", "progress": 1, "total": 2, "message": "One" });
        assert_eq!((&line["params"], line.get("id")), (&wanted, None));

        let cancel = r#"{"method":"notifications/cancelled","params":{"requestId":"x"}}"#;
        assert_eq!(read(cancel), Incoming::Cancelled(json!("x")));
    }
}
