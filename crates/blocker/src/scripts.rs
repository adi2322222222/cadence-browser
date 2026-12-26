//! Cuts `scripts.js` into its parts, so that a page gets only what its rules name.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;

const SCRIPTS: &str = include_str!("scripts.js");

pub(crate) fn all() -> Vec<Resource> {
    let start = SCRIPTS.find("\n/// ").expect("the file has parts");
    SCRIPTS[start..]
        .split("\n\n/// ")
        .map(|part| part.trim_start_matches("\n/// "))
        .map(cut)
        .collect()
}

/// A part starts with its names, and maybe with what else it needs. The rest is a function.
fn cut(part: &str) -> Resource {
    let start = part.find("\nfunction ").expect("every part has a function") + 1;
    let (head, body) = part.split_at(start);
    let head = head.replace("///", " ");
    let (names, needs) = head.split_once(':').unwrap_or((&head, ""));
    let mut names = names.split_whitespace().map(str::to_owned);
    let first = names.next().expect("every part has a name");
    let (kind, name) = match first.as_str() {
        "tool" => (MimeType::FnJavascript, names.next().expect("every tool has a name")),
        _ => (MimeType::ApplicationJavascript, first),
    };
    // Such a script can put any text into a page. `pack.rs` says which rules may do that.
    let is_powerful = name.starts_with("trusted-");
    let permission = PermissionMask::from_bits(u8::from(is_powerful));
    Resource {
        name,
        aliases: names.collect(),
        kind: ResourceType::Mime(kind),
        content: BASE64_STANDARD.encode(body.trim_end()),
        dependencies: needs.split_whitespace().map(str::to_owned).collect(),
        permission,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn scripts_that_take_any_text_need_a_permission() {
        // These two do nothing more under their trusted names.
        let usual = ["no-fetch-if.js", "no-xhr-if.js"];
        for script in all() {
            let mut names = script.aliases.iter().chain([&script.name]);
            let is_trusted = names.any(|name| name.starts_with("trusted-"));
            let is_powerful = is_trusted && !usual.contains(&script.name.as_str());
            assert_eq!(script.permission.to_bits() != 0, is_powerful, "{}", script.name);
        }
    }

    #[test]
    fn every_script_has_what_it_needs() {
        let all = all();
        let names: HashSet<_> = all.iter().map(|script| script.name.as_str()).collect();
        assert_eq!(names.len(), all.len());
        assert!(names.contains("set-constant.js") && names.contains("finder"));
        for script in &all {
            let body = BASE64_STANDARD.decode(&script.content).unwrap();
            let body = String::from_utf8(body).unwrap();
            assert!(body.starts_with("function "), "{}", script.name);
            for need in &script.dependencies {
                assert!(names.contains(need.as_str()), "{} needs {need}", script.name);
            }
            for tool in names.iter().filter(|name| !name.ends_with(".js")) {
                let is_word = |(at, _): (usize, &str)| {
                    let ends = |letter: Option<char>| {
                        letter.is_none_or(|letter| !letter.is_alphanumeric() && letter != '.')
                    };
                    ends(body[..at].chars().next_back())
                        && ends(body[at + tool.len()..].chars().next())
                };
                let is_used = body.match_indices(tool).any(is_word) && *tool != script.name;
                let is_there = script.dependencies.iter().any(|need| need == tool);
                assert_eq!(is_used, is_there, "{} and {tool}", script.name);
            }
        }
    }
}
