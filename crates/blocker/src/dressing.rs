//! What a page gets before its own parts: a style sheet that hides the places of ads, and scripts that
//! disarm ad walls.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::{Arc, OnceLock};

use adblock::cosmetic_filter_cache::UrlSpecificResources;
use hedgewren_core::{Dressing, Preset};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::css::is_harmless;

/// What every website has to hide, one selector in each line.
const HIDDEN: &str = include_str!(concat!(env!("OUT_DIR"), "/hidden"));
/// More of them, with the preset "Strict".
const STRICT_HIDDEN: &str = include_str!(concat!(env!("OUT_DIR"), "/strict-hidden"));
const HIDE: &str = "{display:none!important}";
/// Hides what a style sheet can't find.
const HIDE_SCRIPT: &str = include_str!("hide.js");

/// Style sheets don't know these names, or Servo doesn't.
const ONLY_FOR_SCRIPTS: [&str; 14] = [
    ":has(",
    ":has-text(",
    ":upward(",
    ":nth-ancestor(",
    ":matches-",
    ":min-text-length(",
    ":xpath(",
    ":shadow(",
    ":watch-attr(",
    ":-abp-has(",
    ":-abp-contains(",
    ":-abp-properties(",
    ":contains(",
    ":others(",
];

/// What every website has to hide, and the style sheets for pages that are no exception, which are
/// nearly all.
pub(crate) struct Wardrobe {
    hidden: Cow<'static, str>,
    strict_hidden: Cow<'static, str>,
    standard: OnceLock<Arc<str>>,
    strict: OnceLock<Arc<str>>,
}

impl Default for Wardrobe {
    fn default() -> Self {
        Self::new(HIDDEN.into(), STRICT_HIDDEN.into())
    }
}

impl Wardrobe {
    pub(crate) fn new(hidden: Cow<'static, str>, strict_hidden: Cow<'static, str>) -> Self {
        Self { hidden, strict_hidden, standard: OnceLock::new(), strict: OnceLock::new() }
    }

    /// Puts together what all lists say about a page.
    pub(crate) fn dress(
        &self,
        answers: impl Iterator<Item = UrlSpecificResources>,
        preset: Preset,
    ) -> Dressing {
        let mut all = UrlSpecificResources::empty();
        for answer in answers {
            all.hide_selectors.extend(answer.hide_selectors);
            all.procedural_actions.extend(answer.procedural_actions);
            all.exceptions.extend(answer.exceptions);
            all.injected_script.push_str(&answer.injected_script);
            all.generichide |= answer.generichide;
        }
        all.hide_selectors.retain(|selector| !all.exceptions.contains(selector));

        let (mut hidden, mut found): (Vec<_>, Vec<_>) =
            all.hide_selectors.into_iter().partition(|selector| is_plain(selector));
        hidden.retain(|selector| is_harmless(selector, ""));
        // The order says nothing, but the same page should get the same text every time.
        hidden.sort_unstable();
        found.sort_unstable();
        let mut own = String::new();
        add_rules(&mut own, hidden.iter().map(String::as_str));
        let mut rules: Vec<_> =
            found.into_iter().map(|selector| json!({ "selector": selector })).collect();
        let mut actions: Vec<_> = all.procedural_actions.into_iter().collect();
        actions.sort_unstable();
        for rule in actions.iter().filter_map(|action| serde_json::from_str(action).ok()) {
            let Rule { selector: [Part { arg: selector }], action } = rule;
            match action {
                Action::Style(style) if is_plain(&selector) => {
                    if is_harmless(&selector, &style) {
                        writeln!(own, "{selector}{{{style}}}").expect("a text has room");
                    }
                }
                Action::Style(style) if !is_harmless("a", &style) => {}
                Action::Style(arg) => rules.push(rule_with(&selector, "style", &arg)),
                Action::RemoveAttr(arg) => rules.push(rule_with(&selector, "remove-attr", &arg)),
                Action::RemoveClass(arg) => rules.push(rule_with(&selector, "remove-class", &arg)),
                Action::Remove => rules.push(rule_with(&selector, "remove", "")),
            }
        }

        let general = match preset {
            _ if all.generichide => "".into(),
            _ if !all.exceptions.is_empty() => self.sheet(preset, &all.exceptions).into(),
            Preset::Standard => self.usual(&self.standard, preset),
            Preset::Strict => self.usual(&self.strict, preset),
        };
        let style = if own.is_empty() { general } else { format!("{general}{own}").into() };
        let mut script = String::new();
        if !all.injected_script.is_empty() {
            writeln!(script, "(() => {{\n{}\n}})();", all.injected_script).expect("as above");
        }
        if !rules.is_empty() {
            writeln!(script, "{}({});", HIDE_SCRIPT.trim_end(), Value::from(rules))
                .expect("as above");
        }
        Dressing { style, script: script.into() }
    }

    fn usual(&self, sheet: &OnceLock<Arc<str>>, preset: Preset) -> Arc<str> {
        sheet.get_or_init(|| self.sheet(preset, &HashSet::new()).into()).clone()
    }

    /// The style sheet for a page with exceptions.
    fn sheet(&self, preset: Preset, exceptions: &HashSet<String>) -> String {
        let lists = match preset {
            Preset::Standard => [&*self.hidden, ""],
            Preset::Strict => [&*self.hidden, &*self.strict_hidden],
        };
        let mut sheet = String::with_capacity(lists.iter().map(|list| list.len() * 2).sum());
        let selectors = lists.into_iter().flat_map(str::lines);
        add_rules(&mut sheet, selectors.filter(|selector| !exceptions.contains(*selector)));
        sheet
    }
}

/// A rule that does something else than hiding, in the words of the library.
#[derive(Deserialize)]
struct Rule {
    selector: [Part; 1],
    action: Action,
}

#[derive(Deserialize)]
struct Part {
    arg: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "arg", rename_all = "kebab-case")]
enum Action {
    Remove,
    Style(String),
    RemoveAttr(String),
    RemoveClass(String),
}

fn rule_with(selector: &str, action: &str, arg: &str) -> Value {
    json!({ "selector": selector, "action": action, "arg": arg })
}

fn is_plain(selector: &str) -> bool {
    !ONLY_FOR_SCRIPTS.iter().any(|name| selector.contains(name))
}

/// Adds rules that hide what these selectors find.
///
/// The names of classes and parts can share one rule, which saves memory. A mistake in one of the
/// other selectors would end the whole rule, so each of them has its own one.
fn add_rules<'a>(sheet: &mut String, selectors: impl Iterator<Item = &'a str>) {
    let is_name = |selector: &&str| {
        selector.strip_prefix(['.', '#']).is_some_and(|name| {
            name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '_')
                && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        })
    };
    let (names, others): (Vec<_>, Vec<_>) = selectors.partition(is_name);
    if !names.is_empty() {
        sheet.push_str(&names.join(","));
        sheet.push_str(HIDE);
        sheet.push('\n');
    }
    for selector in others {
        sheet.push_str(selector);
        sheet.push_str(HIDE);
        sheet.push('\n');
    }
}
