//! Turns the block lists into the form the blocker loads.
//!
//! The lists are written for uBlock Origin, and each one mixes several kinds of things. Here they go
//! on shelves by kind, so that the browser can say what it stopped. The build script does this for
//! the lists that come with the browser, and the browser does it for fresh ones.

use std::collections::{BTreeMap, HashSet};

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions, ParsedLine, parse_filter};
use adblock::resources::PermissionMask;

use crate::css::is_harmless;

/// The name of the shelf on which the rules of a list go. `src/lib.rs` has the same names.
pub const LISTS: [(&str, &str); 28] = [
    ("ads", "easylist/easylist"),
    ("ads", "ublock/filters"),
    ("ads", "ublock/filters-general"),
    ("ads", "ublock/filters-2020"),
    ("ads", "ublock/filters-2021"),
    ("ads", "ublock/filters-2022"),
    ("ads", "ublock/filters-2023"),
    ("ads", "ublock/filters-2024"),
    ("ads", "ublock/filters-2025"),
    ("ads", "ublock/filters-2026"),
    ("ads", "ublock/ubo-link-shorteners"),
    ("ads", "ublock/quick-fixes"),
    ("trackers", "easylist/easyprivacy"),
    ("trackers", "ublock/privacy"),
    ("trackers", "ublock/privacy-removeparam"),
    ("trackers", "ublock/unbreak"),
    ("miners", "ublock/resource-abuse"),
    ("harmful", "ublock/badware"),
    (RIGHT_NOW, PASSING),
    // Its rules name their shelf themselves.
    ("trackers", "hedgewren"),
    ("strict-social", "easylist/easylist-social"),
    ("strict-nuisances", "easylist/easylist-cookies"),
    ("strict-nuisances", "easylist/easylist-annoyances"),
    ("strict-nuisances", "easylist/easylist-chat"),
    ("strict-nuisances", "easylist/easylist-newsletters"),
    ("strict-nuisances", "easylist/easylist-notifications"),
    ("strict-nuisances", "ublock/annoyances-cookies"),
    ("strict-nuisances", "ublock/annoyances-others"),
];

/// Only these may name the scripts that can put any text into a page. uBlock Origin trusts its own
/// lists with that, and no others.
const TRUSTED: [&str; 2] = ["ublock/", "hedgewren"];
/// How to tell such a rule. If this misses one, its script stays out.
const POWERFUL: [&str; 4] = ["trusted-", "rpnt", "replace-node-text", "set-attr"];

/// The websites that spread harmful programs right now. Most of them were broken into and are repaired
/// within days. So the browser comes without this list, and an old copy doesn't count.
pub const PASSING: &str = "urlhaus/urlhaus-filter-online";
/// The shelf for them.
pub const RIGHT_NOW: &str = "harmful-now";

/// What a policy from a list may hold. Each of these only forbids a page something. With others, such
/// as `report-uri`, the browser would tell someone which page is open and what it does there.
const FORBIDS: [&str; 19] = [
    "base-uri",
    "child-src",
    "connect-src",
    "default-src",
    "font-src",
    "form-action",
    "frame-src",
    "img-src",
    "manifest-src",
    "media-src",
    "object-src",
    "sandbox",
    "script-src",
    "script-src-attr",
    "script-src-elem",
    "style-src",
    "style-src-attr",
    "style-src-elem",
    "worker-src",
];

/// The rules that forbid a page something with a policy of its own.
pub const POLICIES: &str = "policies";
/// The rules about links with another address inside. `skip.rs` reads them.
pub const SKIPS: &str = "skips";

/// No list as a whole belongs on these. Without a rule for one, it is still there, but empty.
const NAMED_BY_RULES: [&str; 4] = ["fingerprinters", "social", POLICIES, SKIPS];

/// Everything on these shelves counts only with the preset "Strict".
const STRICT: &str = "strict-";

/// Rules against trackers with one of these words are about recognising a computer.
const FINGERPRINTERS: [&str; 12] = [
    "fingerprint",
    "fpjs",
    "openfpcdn",
    "fpcdn.io",
    "fpapi.io",
    "iovation",
    "iesnare",
    "online-metrix",
    "siftscience",
    "||sift.com",
    "bluecava",
    "simility",
];

/// The lists as the blocker loads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    /// The finished rules for each shelf, by its name.
    pub shelves: BTreeMap<String, Vec<u8>>,
    /// What every website has to hide, one selector in each line.
    pub hidden: String,
    /// More of it, with the preset "Strict".
    pub strict_hidden: String,
    /// The rules that may put any text into a page, one in each line.
    pub powerful: String,
    /// How to get from a link to the address inside it, one way in each line. The rules on the shelf
    /// [`SKIPS`] have its number.
    pub ways: String,
}

/// The rules of a shelf.
#[derive(Default)]
struct Rules {
    usual: Vec<String>,
    powerful: Vec<String>,
}

/// Packs the lists. `read` gives the text of the list with this name, such as `ublock/filters`, and
/// `may_do_all` says whether a rule may put any text into a page. That is as good as code.
pub fn pack(
    mut read: impl FnMut(&str) -> Result<String, String>,
    may_do_all: impl Fn(&str) -> bool,
) -> Result<Packed, String> {
    let names = LISTS.iter().map(|(shelf, _)| *shelf).chain(NAMED_BY_RULES);
    let mut shelves: BTreeMap<_, _> =
        names.map(|name| (name.to_owned(), Rules::default())).collect();
    let mut powerful = Vec::new();
    // What to hide on every page, first with both presets and then only with "Strict".
    let mut hidden = [Vec::new(), Vec::new()];
    let mut shown = HashSet::new();
    let mut cancelled = Vec::new();
    let mut ways = Vec::new();
    for (shelf, list) in LISTS {
        let text = read(list)?;
        let is_strict = shelf.starts_with(STRICT);
        let is_trusted = TRUSTED.iter().any(|start| list.starts_with(start));
        let mut sorter = Sorter::new(shelf);
        for line in lines_that_count(&text) {
            let shelf = sorter.shelf(line)?;
            let Some(line) = translate(line) else { continue };
            if let Some(selector) = line.strip_prefix("#@#") {
                shown.insert(selector.to_owned());
            } else if let Some((websites, selector)) = about_all_websites(&line) {
                if is_easy_to_find(selector) {
                    hidden[usize::from(is_strict)].push(selector.to_owned());
                    let exceptions = websites.split(',').filter_map(|name| name.strip_prefix('~'));
                    let exceptions = exceptions.map(|name| format!("{name}#@#{selector}"));
                    shelves.entry(shelf.to_owned()).or_default().usual.extend(exceptions);
                }
            } else if is_powerful(&line) {
                if is_trusted && may_do_all(&line) {
                    powerful.push(line.clone());
                    shelves.entry(shelf.to_owned()).or_default().powerful.push(line);
                }
            } else if let Some((rule, way)) = split_skip(&line) {
                if is_trusted {
                    let number = ways.iter().position(|known| *known == way);
                    let number = number.unwrap_or_else(|| {
                        ways.push(way);
                        ways.len() - 1
                    });
                    let rule = about_pages(&format!("{rule},csp={number}"));
                    shelves.entry(SKIPS.to_owned()).or_default().usual.push(rule);
                }
            } else if let Some(mut policies) = policies(&line) {
                if !is_strict && policies.all(only_forbids) {
                    let rules = shelves.entry(POLICIES.to_owned()).or_default();
                    rules.usual.push(about_pages(&line));
                }
            } else {
                if is_network_rule(&line) && line.contains("badfilter") {
                    cancelled.push((is_strict, line.clone()));
                }
                shelves.entry(shelf.to_owned()).or_default().usual.push(line);
            }
        }
    }

    let mut packed =
        Packed { powerful: powerful.join("\n"), ways: ways.join("\n"), ..Packed::default() };
    for (shelf, mut rules) in shelves {
        // A list can cancel a rule of another one.
        let is_strict = shelf.starts_with(STRICT);
        let counts = |(other, _): &&(bool, String)| is_strict || !*other;
        rules.usual.extend(cancelled.iter().filter(counts).map(|(_, rule)| rule.clone()));
        let mut set = FilterSet::new(false);
        set.add_filter_list(rules.usual.join("\n"), ParseOptions::default());
        let permissions = PermissionMask::from_bits(u8::MAX);
        let options = ParseOptions { permissions, ..ParseOptions::default() };
        set.add_filter_list(rules.powerful.join("\n"), options);
        let engine = Engine::new_with_filter_set(set);
        packed.shelves.insert(shelf, engine.serialize());
    }
    let mut seen = shown;
    let [first, strict] = hidden;
    let mut unseen = |selectors: Vec<String>| {
        let new: Vec<_> =
            selectors.into_iter().filter(|selector| seen.insert(selector.clone())).collect();
        new.join("\n")
    };
    packed.hidden = unseen(first);
    packed.strict_hidden = unseen(strict);
    Ok(packed)
}

fn is_powerful(line: &str) -> bool {
    line.contains("##+js(") && POWERFUL.iter().any(|name| line.contains(name))
}

/// The lists have parts for other browsers. `!#if` says which.
fn lines_that_count(text: &str) -> impl Iterator<Item = &str> {
    let mut open: Vec<bool> = Vec::new();
    text.lines().map(str::trim).filter(move |line| {
        if let Some(condition) = line.strip_prefix("!#if") {
            open.push(holds(condition));
        } else if line.starts_with("!#else") {
            if let Some(last) = open.last_mut() {
                *last = !*last;
            }
        } else if line.starts_with("!#endif") {
            open.pop();
        } else {
            return open.iter().all(|holds| *holds);
        }
        false
    })
}

/// Hedgewren can do what uBlock Origin does in Chromium. It can't change a page before it arrives
/// (`cap_html_filtering`).
fn holds(condition: &str) -> bool {
    condition.split("||").any(|all| {
        all.split("&&").all(|word| {
            let word = word.trim().trim_matches(['(', ')']);
            let (is_not, word) = match word.strip_prefix('!') {
                Some(word) => (true, word),
                None => (false, word),
            };
            is_not != matches!(word, "ext_ublock" | "env_chromium" | "cap_user_stylesheet" | "true")
        })
    })
}

/// Finds the shelf for each line of a list, in their order.
struct Sorter {
    usual: &'static str,
    shelf: &'static str,
    is_about_fingerprints: bool,
}

impl Sorter {
    fn new(usual: &'static str) -> Self {
        Self { usual, shelf: usual, is_about_fingerprints: false }
    }

    fn shelf(&mut self, line: &str) -> Result<&'static str, String> {
        if let Some(part) = line.strip_prefix("! *** easylist:easyprivacy/easyprivacy_") {
            self.shelf = match part {
                _ if part.contains("mining") => "miners",
                _ if part.contains("perimeterx") => "fingerprinters",
                _ => self.usual,
            };
        } else if let Some(name) = line.strip_prefix("! shelf: ") {
            self.shelf = match name {
                "social" => "social",
                "miners" => "miners",
                "fingerprinters" => "fingerprinters",
                "strict-social" => "strict-social",
                _ => return Err(format!("there is no shelf {name}")),
            };
        }
        if line.starts_with("! ") {
            self.is_about_fingerprints = line.to_ascii_lowercase().contains("fingerprint");
        }
        let names_it = || {
            let line = line.to_ascii_lowercase();
            FINGERPRINTERS.iter().any(|word| line.contains(word))
        };
        if self.shelf == "trackers" && (self.is_about_fingerprints || names_it()) {
            return Ok("fingerprinters");
        }
        Ok(self.shelf)
    }
}

fn is_network_rule(line: &str) -> bool {
    !["##", "#@#", "#?#", "#@?#", "#$#"].iter().any(|mark| line.contains(mark))
}

/// Puts a line into words that our library knows, or drops it if there are none.
fn translate(line: &str) -> Option<String> {
    if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
        return None;
    }
    if !is_network_rule(line) {
        return Some(line.strip_prefix("*##").map_or(line.to_owned(), |rest| format!("##{rest}")));
    }
    let Some((start, options)) = line.rsplit_once('$') else { return Some(line.to_owned()) };
    if !options.contains("denyallow=") {
        return Some(line.to_owned());
    }
    // All websites but these.
    let options: Vec<_> = options
        .split(',')
        .map(|option| match option.strip_prefix("denyallow=") {
            Some(names) => {
                let names: Vec<_> = names.split('|').map(|name| format!("~{name}")).collect();
                format!("to={}", names.join("|"))
            }
            None => option.to_owned(),
        })
        .collect();
    let is_double = options.iter().filter(|option| option.starts_with("to=")).count() > 1;
    (!is_double).then(|| format!("{start}${}", options.join(",")))
}

/// Splits a rule about links with another address inside into the rest of the rule and the way to that
/// address. The way can have the same marks as the rule.
fn split_skip(line: &str) -> Option<(String, String)> {
    const NAME: &str = "urlskip=";
    // What can follow. A comma can also be a part of the way.
    const OTHERS: [&str; 8] =
        ["doc", "1p", "3p", "to=", "from=", "domain=", "match-case", "important"];
    let start = line.find(NAME).filter(|start| line[..*start].ends_with(['$', ',']))?;
    if !is_network_rule(line) {
        return None;
    }
    let (before, way) = (&line[..start], &line[start + NAME.len()..]);
    let end = way
        .match_indices(',')
        .map(|(end, _)| end)
        .find(|end| OTHERS.iter().any(|name| way[end + 1..].starts_with(name)))
        .unwrap_or(way.len());
    let (way, after) = way.split_at(end);
    let rest = format!("{before}{}", after.trim_start_matches(','));
    Some((rest.trim_end_matches(',').to_owned(), way.trim().to_owned()))
}

/// Drops the words that say that a rule with `csp` is about pages. Our library knows that, and takes
/// none that say so.
fn about_pages(line: &str) -> String {
    let Some((start, options)) = line.rsplit_once('$') else { return line.to_owned() };
    let options: Vec<_> = options
        .split(',')
        .filter(|option| !["doc", "document", "frame", "subdocument"].contains(option))
        .collect();
    format!("{start}${}", options.join(","))
}

/// The policies that this rule gives a page, if it is about that. An exception can have an empty one.
fn policies(line: &str) -> Option<impl Iterator<Item = &str>> {
    let (_, options) = line.rsplit_once('$').filter(|_| is_network_rule(line))?;
    let policies = options.split(',').filter_map(|option| {
        // Our library takes a rule with this mark, too, and doesn't care about it.
        let option = option.trim_start_matches('~');
        let (name, policy) = option.split_once('=').unwrap_or((option, ""));
        (name == "csp").then_some(policy)
    });
    policies.clone().next().is_some().then_some(policies)
}

/// Whether this policy does nothing but forbid a page something.
fn only_forbids(policy: &str) -> bool {
    let mut names = policy.split(';').filter_map(|part| part.split_ascii_whitespace().next());
    names.all(|name| FORBIDS.iter().any(|known| name.eq_ignore_ascii_case(known)))
}

/// The websites that are an exception from a rule that hides something everywhere, and its selector.
fn about_all_websites(line: &str) -> Option<(&str, &str)> {
    // In the parts of a network rule, two of them don't follow each other.
    let (websites, selector) = line.split_once("##")?;
    let is_exception = |website: &str| website.is_empty() || website.starts_with('~');
    websites.split(',').all(is_exception).then_some((websites, selector))
}

/// Whether a style sheet can find this in every page without slowing it down.
fn is_easy_to_find(selector: &str) -> bool {
    let is_rule = matches!(
        parse_filter(&format!("##{selector}"), false, ParseOptions::default()),
        Ok(ParsedLine::Cosmetic(rule)) if rule.action.is_none()
    );
    // Servo's style sheets don't know the first ones, and a script that looks for them in every page
    // would cost too much for a handful of rules. For a star at the end, Servo has to look at all
    // neighbours of all elements.
    let is_hard = ["+js(", ":has(", ":has-text(", ":upward(", ":matches-", ":xpath(", ":others("]
        .iter()
        .any(|word| selector.contains(word))
        || selector.ends_with(['*', '{', '}', ',']);
    is_rule && !is_hard && is_harmless(selector, "")
}
