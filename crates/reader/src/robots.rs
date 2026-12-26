//! The file `robots.txt`, in which a website says what programs may read (RFC 9309).

use std::time::Duration;

use hedgewren_core::Url;

/// What Hedgewren is called there.
const NAME: &str = "hedgewren";
const MOST_LINES: usize = 20_000;
const MOST_RULES: usize = 5_000;
const LONGEST_RULE: usize = 1_000;
/// Nobody waits longer than this between two pages.
const LONGEST_DELAY: f32 = 60.0;

/// What a website allows programs like this one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Robots {
    rules: Vec<Rule>,
    /// How long to wait between two pages.
    pub delay: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    allows: bool,
    path: String,
}

impl Robots {
    pub fn read(file: &str) -> Self {
        // What is for everyone, and what is for this browser.
        let (mut all, mut own) = (Self::default(), None::<Self>);
        // Whom the next rules are for, and whether there was a rule since the last name.
        let (mut for_all, mut for_us, mut has_rule) = (false, false, false);
        for line in file.trim_start_matches('\u{feff}').lines().take(MOST_LINES) {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else { continue };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            if key == "user-agent" {
                if std::mem::take(&mut has_rule) {
                    (for_all, for_us) = (false, false);
                }
                for_all |= value == "*";
                // Some write a version behind the name.
                let name = value.split(['/', ' ']).next().unwrap_or_default();
                if name.eq_ignore_ascii_case(NAME) {
                    for_us = true;
                    own.get_or_insert_default();
                }
                continue;
            }
            let allows = match key.as_str() {
                "allow" => Some(true),
                "disallow" => Some(false),
                "crawl-delay" => None,
                _ => continue,
            };
            has_rule = true;
            let groups = [for_all.then_some(&mut all), own.as_mut().filter(|_| for_us)];
            for group in groups.into_iter().flatten() {
                match allows {
                    Some(allows) => {
                        // A rule without an address says nothing.
                        if !value.is_empty()
                            && value.len() <= LONGEST_RULE
                            && group.rules.len() < MOST_RULES
                        {
                            group.rules.push(Rule { allows, path: value.to_owned() });
                        }
                    }
                    None => {
                        let seconds = value.parse::<f32>().ok().filter(|time| time.is_finite());
                        group.delay = seconds.map(|seconds| {
                            Duration::from_secs_f32(seconds.clamp(0.0, LONGEST_DELAY))
                        });
                    }
                }
            }
        }
        own.unwrap_or(all)
    }

    /// Whether a program may read this address. The longest rule counts, and if two are the same
    /// length, the friendlier one.
    pub fn allows(&self, address: &Url) -> bool {
        let mut path = address.path().to_owned();
        if let Some(query) = address.query() {
            path.push('?');
            path.push_str(query);
        }
        let fits = self.rules.iter().filter(|rule| fits(&rule.path, &path));
        fits.max_by_key(|rule| (rule.path.len(), rule.allows)).is_none_or(|rule| rule.allows)
    }
}

/// Whether an address begins like a rule. A `*` stands for any letters, and a `$` for the end.
fn fits(rule: &str, path: &str) -> bool {
    let (rule, is_whole) = match rule.strip_suffix('$') {
        Some(rule) => (rule, true),
        None => (rule, false),
    };
    let mut parts = rule.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = path.strip_prefix(first) else { return false };
    let mut last = None;
    for part in parts {
        if let Some(part) = last.replace(part) {
            let Some((_, after)) = rest.split_once(part) else { return false };
            rest = after;
        }
    }
    match (last, is_whole) {
        (None, whole) => !whole || rest.is_empty(),
        (Some(last), true) => rest.ends_with(last),
        (Some(last), false) => rest.contains(last),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(path: &str) -> Url {
        Url::parse(&format!("https://news.example{path}")).unwrap()
    }

    #[test]
    fn the_longest_rule_counts() {
        let robots = Robots::read(
            "User-agent: *\nDisallow: /private\nAllow: /private/open # friendly\n\
             Disallow: /*.pdf$\nDisallow: /search?q=\nDisallow:\nCrawl-delay: 1.5",
        );
        for (path, allowed) in [
            ("/", true),
            ("/private", false),
            ("/private/letters", false),
            ("/private/open/day", true),
            ("/files/one.pdf", false),
            ("/files/one.pdf?page=2", true),
            ("/search?q=owls", false),
            ("/search", true),
        ] {
            assert_eq!(robots.allows(&address(path)), allowed, "{path}");
        }
        assert_eq!(robots.delay, Some(Duration::from_millis(1500)));
        assert!(Robots::read("").allows(&address("/")));
    }

    #[test]
    fn a_name_counts_more_than_everyone() {
        let robots = Robots::read(
            "User-agent: Other\nDisallow: /\n\nUser-agent: Friend\nUser-agent: Hedgewren/1\n\
             Disallow: /quiet\nSitemap: https://news.example/map\n\nUser-agent: *\nDisallow: /",
        );
        assert!(robots.allows(&address("/")));
        assert!(!robots.allows(&address("/quiet/place")));
        // The rules for others are none of our business.
        let robots = Robots::read("User-agent: Other\nDisallow: /\nUser-agent: *\nAllow: /");
        assert!(robots.allows(&address("/")));
    }

    #[test]
    fn stars_stand_for_anything() {
        for (rule, path, fit) in [
            ("/a*c", "/abbbc", true),
            ("/a*c", "/abbb", false),
            ("/a*c$", "/abcbc", true),
            ("/a*c$", "/abcb", false),
            ("*/print", "/news/print/1", true),
            ("/a*b*c", "/a-c-b", false),
            ("/a$", "/a", true),
            ("/a$", "/ab", false),
            ("/*", "/", true),
        ] {
            assert_eq!(fits(rule, path), fit, "{rule} {path}");
        }
    }
}
