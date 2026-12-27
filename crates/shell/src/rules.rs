//! What the browser does with every request and every page.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};

use hedgewren_blocker::Blocker;
use hedgewren_core::{
    Dressing, Judge, Preset, Request, RequestKind, Unwanted, Url, Verdict, site,
    without_tracking_codes,
};

/// Runs in every page before its own scripts.
const DISGUISE: &str = include_str!("disguise.js");

/// Stands between every website and the person. The window changes it, and the network asks it on many
/// threads.
#[derive(Default)]
pub struct Shield {
    /// The newest lists. They can change while the browser runs.
    blocker: RwLock<Arc<Blocker>>,
    state: RwLock<State>,
}

#[derive(Default)]
struct State {
    preset: Preset,
    /// The websites where the person turned it off.
    open: HashSet<String>,
    /// The harmful websites that the person opened all the same, until the browser closes.
    trusted: HashSet<String>,
}

impl State {
    fn is_off(&self, page: &Url) -> bool {
        site(page).is_some_and(|site| self.open.contains(site) || self.trusted.contains(site))
    }
}

impl Shield {
    /// Takes newer lists. Pages that are open keep what they got.
    pub fn use_lists(&self, blocker: Blocker) {
        *self.blocker.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(blocker);
    }

    fn blocker(&self) -> Arc<Blocker> {
        self.blocker.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Sets how much it blocks, and on which websites it is off. Returns whether that is new.
    pub fn set(&self, preset: Preset, open: &[String]) -> bool {
        let open: HashSet<_> = open.iter().cloned().collect();
        let mut state = self.change();
        let is_new = state.preset != preset || state.open != open;
        (state.preset, state.open) = (preset, open);
        is_new
    }

    /// Lets the person open this website, although it is known to do harm.
    pub fn trust(&self, page: &Url) {
        if let Some(site) = site(page) {
            self.change().trusted.insert(site.to_owned());
        }
    }

    fn change(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// How much it blocks on this page, or nothing if it is off there.
    fn preset(&self, page: Option<&Url>) -> Option<Preset> {
        let state = self.state.read().unwrap_or_else(PoisonError::into_inner);
        (!page.is_some_and(|page| state.is_off(page))).then_some(state.preset)
    }
}

impl Judge for Shield {
    fn judge(&self, request: &Request) -> Verdict {
        let is_page = request.kind == RequestKind::Page;
        // While a page is on its way, the tab still has the one before.
        let page = if is_page { Some(&request.url) } else { request.page.as_ref() };
        let Some(preset) = self.preset(page) else { return Verdict::Allow };
        let blocker = self.blocker();
        // Anything but a plain visit carries data that a second visit would lose.
        let is_visit = is_page && request.method == "GET";
        let blocked = blocker.check(request, preset);
        let is_harmful = matches!(blocked, Some((Unwanted::Harmful, _)));
        if is_visit
            && !is_harmful
            && let Some(end) = blocker.end(request, blocked.is_some())
        {
            return Verdict::OpenInstead(end);
        }
        if let Some((why, stand_in)) = blocked {
            return Verdict::Block(why, stand_in);
        }
        if is_visit {
            let clean = without_tracking_codes(&request.url);
            let request = Request {
                url: clean.clone().unwrap_or_else(|| request.url.clone()),
                ..request.clone()
            };
            if let Some(clean) = blocker.without_codes(&request).or(clean) {
                return Verdict::OpenInstead(clean);
            }
        }
        Verdict::Allow
    }

    fn dress(&self, address: &Url, tab: Option<&Url>) -> Dressing {
        let tab = tab.unwrap_or(address);
        let Some(preset) = self.preset(Some(tab)) else { return Dressing::default() };
        let Dressing { style, script } = self.blocker().dress(address, preset);
        let is_strict = preset == Preset::Strict;
        let disguise = format!("{}({is_strict});\n", DISGUISE.trim_end());
        Dressing { style, script: (disguise + &script).into() }
    }

    fn policy(&self, request: &Request) -> Option<String> {
        let tab = request.page.as_ref().unwrap_or(&request.url);
        self.preset(Some(tab))?;
        self.blocker().policy(request)
    }

    fn hides_referrer(&self) -> bool {
        self.preset(None) == Some(Preset::Strict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEWS: &str = "https://news.example/";
    const TRACKER: &str = "https://www.google-analytics.com/analytics.js";

    fn url(address: &str) -> Url {
        Url::parse(address).unwrap()
    }

    fn verdict(shield: &Shield, kind: RequestKind, method: &str, address: &str) -> Verdict {
        shield.judge(&Request {
            url: url(address),
            page: Some(url(NEWS)),
            kind,
            method: method.to_owned(),
            asked_by_person: false,
        })
    }

    fn why(shield: &Shield, kind: RequestKind, address: &str) -> Option<Unwanted> {
        match verdict(shield, kind, "GET", address) {
            Verdict::Block(why, _) => Some(why),
            _ => None,
        }
    }

    #[test]
    fn only_visits_to_pages_lose_their_tracking_codes() {
        let shield = Shield::default();
        let codes = "https://example.com/?a=1&utm_source=x";
        let clean = url("https://example.com/?a=1");
        let verdict = |kind, method| verdict(&shield, kind, method, codes);
        assert_eq!(verdict(RequestKind::Page, "GET"), Verdict::OpenInstead(clean));
        assert_eq!(verdict(RequestKind::Page, "POST"), Verdict::Allow);
        assert_eq!(verdict(RequestKind::Image, "GET"), Verdict::Allow);
    }

    #[test]
    fn the_person_decides_where_it_is_off() {
        let shield = Shield::default();
        assert_eq!(why(&shield, RequestKind::Script, TRACKER), Some(Unwanted::Tracker));
        assert!(shield.dress(&url(NEWS), None).script.contains(")(false);"));
        assert!(!shield.hides_referrer());

        assert!(shield.set(Preset::Strict, &[]) && !shield.set(Preset::Strict, &[]));
        let button = "https://platform.twitter.com/widgets.js";
        assert_eq!(why(&shield, RequestKind::Script, button), Some(Unwanted::Social));
        assert!(shield.dress(&url(NEWS), None).script.contains(")(true);"));
        assert!(shield.hides_referrer());

        assert!(shield.set(Preset::Strict, &["news.example".to_owned()]));
        assert_eq!(why(&shield, RequestKind::Script, TRACKER), None);
        // This goes by the page in the tab, also for the frames in it.
        let frame = url("https://other.example/");
        assert_eq!(shield.dress(&frame, Some(&url(NEWS))), Dressing::default());
        assert_ne!(shield.dress(&frame, None), Dressing::default());
    }

    #[test]
    fn a_link_through_a_counter_opens_the_page_itself() {
        let shield = Shield::default();
        let link = "https://go.skimresources.com/?url=https%3A%2F%2Fshop.example%2F%3Futm_id%3D1";
        let end = Verdict::OpenInstead(url("https://shop.example/?utm_id=1"));
        assert_eq!(verdict(&shield, RequestKind::Page, "GET", link), end);
        assert_ne!(verdict(&shield, RequestKind::Page, "POST", link), end);
        assert_ne!(verdict(&shield, RequestKind::Frame, "GET", link), end);
        shield.set(Preset::Standard, &["skimresources.com".to_owned()]);
        assert_eq!(verdict(&shield, RequestKind::Page, "GET", link), Verdict::Allow);
    }

    #[test]
    fn some_pages_get_a_policy_unless_it_is_off() {
        let shield = Shield::default();
        let policy = |address: &str| {
            let (url, page) = (url(address), Some(url(address)));
            let (kind, method) = (RequestKind::Page, "GET".to_owned());
            shield.policy(&Request { url, page, kind, method, asked_by_person: false })
        };
        assert!(policy("https://steamplay.com/").is_some());
        assert_eq!(policy(NEWS), None);
        shield.set(Preset::Standard, &["steamplay.com".to_owned()]);
        assert_eq!(policy("https://steamplay.com/"), None);
    }

    #[test]
    fn a_harmful_page_opens_only_if_the_person_insists() {
        let shield = Shield::default();
        let page = "https://audacity.de/";
        assert_eq!(why(&shield, RequestKind::Page, page), Some(Unwanted::Harmful));
        shield.trust(&url(page));
        assert_eq!(why(&shield, RequestKind::Page, page), None);
    }
}
