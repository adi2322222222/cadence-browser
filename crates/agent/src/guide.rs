//! A guide for agents in the form that several AI programs know as a skill.
//!
//! The model first sees only the description at its beginning, and reads the rest once it needs it.
//! What every agent has to know is in [`INSTRUCTIONS`](crate::INSTRUCTIONS) too, because most
//! programs know no guide.

const GUIDE: &str = include_str!("guide.md");

/// The guide for a browser with this name in the lists of AI programs. `command` starts it in a
/// terminal.
pub fn guide(name: &str, command: &str) -> String {
    GUIDE.replace('\r', "").replace("{name}", name).replace("{command}", command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Order, list};

    #[test]
    fn begins_as_programs_want_it() {
        let guide = guide("hedgewren-dev", "/opt/hedgewren");
        let head = guide.strip_prefix("---\n").unwrap().split("\n---\n").next().unwrap();
        let [name, about] = head.lines().collect::<Vec<_>>()[..] else { panic!("{head}") };
        assert_eq!(name, "name: hedgewren-dev");
        let about = about.strip_prefix("description: ").unwrap();
        // The longest one that all programs take. A colon and a space would make a list of it.
        assert!(about.len() <= 1024 && !about.contains(": "), "{}", about.len());
        assert!(!guide.contains("{name}") && !guide.contains("{command}"));
        assert!(guide.contains("\n/opt/hedgewren do read <address>"));
        // Claude Code asks for less than 500 lines.
        assert!(guide.lines().count() < 150);
    }

    #[test]
    fn all_examples_work_and_no_tool_is_missing() {
        let tools = list();
        let names: Vec<_> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        let mut count = 0;
        for line in GUIDE.lines() {
            let Some((name, arguments)) = line.split_once(" {").filter(|(name, _)| {
                name.contains('_') && !name.contains(' ') && !name.contains('`')
            }) else {
                continue;
            };
            let arguments = serde_json::from_str(&format!("{{{arguments}")).unwrap();
            let order = Order::read(name, &arguments).unwrap_or_else(|| panic!("no tool {name}"));
            order.unwrap_or_else(|error| panic!("{line}: {error}"));
            count += 1;
        }
        assert!(count >= 10, "{count}");
        // These are easy to find in the list of tools, or part of `do_steps`.
        let clear = ["click", "type_text", "press_key", "scroll", "answer_message"];
        for name in names.iter().filter(|name| !clear.contains(name)) {
            assert!(GUIDE.contains(name), "{name} is missing");
        }
    }
}
