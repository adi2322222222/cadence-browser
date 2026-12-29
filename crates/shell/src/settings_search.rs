//! Finds something in the settings. What someone types is compared with the names on all pages, and
//! with other words that people use for the same thing.

use egui::{
    Align, Id, Key, Layout, Margin, Modifiers, RichText, Sense, Stroke, TextEdit, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};

use crate::dots::{self, draw};
use crate::look::{self, CARD, LINE, faded, ink, paper, shade};
use crate::parts::{self, field_menu, touched};
use crate::settings::{SHORTCUTS, Subject};

const FIELD: &str = "Search the settings";
const HEIGHT: f32 = 37.0;
/// How high one row is, with a name and where it is.
const ROW: f32 = 48.0;
/// Nobody reads more than this.
const MOST: usize = 12;

/// Something in the settings.
struct Thing {
    subject: Subject,
    name: &'static str,
    /// The words that it is next to on its page, if that isn't its name.
    near: &'static str,
    /// What else people call it.
    words: &'static str,
}

const fn thing(subject: Subject, name: &'static str, words: &'static str) -> Thing {
    Thing { subject, name, near: name, words }
}

const fn near(
    subject: Subject,
    name: &'static str,
    near: &'static str,
    words: &'static str,
) -> Thing {
    Thing { subject, name, near, words }
}

/// Everything that someone can find, apart from the shortcuts. A test compares it with the pages.
const THINGS: &[Thing] = &[
    thing(Subject::Look, "Picture", "background wallpaper image scene photo start page"),
    thing(Subject::Look, "Another one every time", "picture background random change"),
    thing(Subject::Look, "Colours", "colors theme inks palette appearance"),
    thing(Subject::Look, "The ones that suit the picture", "colours colors theme automatic"),
    thing(Subject::Look, "Light", "dark mode night day theme bright automatic appearance"),
    thing(Subject::Look, "Search bar", "address bar url on top in the sidebar position"),
    thing(Subject::Look, "Sidebar", "left right side panel position tabs"),
    thing(Subject::Look, "Show the sidebar", "hide turn off on remove tabs panel"),
    thing(Subject::Look, "Picture at the top", "sidebar strip image hide"),
    thing(
        Subject::Look,
        "Icons of the websites you opened last",
        "sidebar recent favicons hide trail",
    ),
    thing(Subject::Look, "Movement", "animation animations motion dots dithered effects"),
    thing(
        Subject::Look,
        "Dots move when I do something",
        "animation animations motion movement dithered effects turn off on",
    ),
    thing(Subject::Look, "On the start page", "name time clock title new tab home welcome"),
    thing(Subject::Look, "Birds on the start page", "bluebird blue tit rusty dot new tab home"),
    thing(Subject::Look, "Tabs", "sleep asleep unload discard suspend"),
    thing(
        Subject::Look,
        "Let tabs sleep after 5 minutes out of sight",
        "memory ram saver unload discard suspend background tabs reload",
    ),
    near(Subject::Search, "Search engine", "", "duckduckgo brave mojeek startpage google default"),
    thing(Subject::Search, "DuckDuckGo", "search engine"),
    thing(Subject::Search, "Brave Search", "search engine"),
    thing(Subject::Search, "Mojeek", "search engine"),
    thing(Subject::Search, "Startpage", "search engine google"),
    thing(Subject::Search, "Google", "search engine"),
    near(Subject::Files, "Downloads folder", "", "save files location open directory"),
    thing(
        Subject::Files,
        "Ask me every time where a file goes",
        "downloads save location folder prompt",
    ),
    near(
        Subject::Privacy,
        "What Hedgewren remembers",
        "",
        "privacy mode modes data keep forget close cookies history",
    ),
    thing(Subject::Privacy, "Everyday", "privacy mode remember everything history normal"),
    thing(Subject::Privacy, "Short memory", "privacy mode forget history on close"),
    thing(
        Subject::Privacy,
        "Clean slate",
        "privacy mode forget delete everything on close private",
    ),
    thing(
        Subject::Privacy,
        "Open my tabs again when Hedgewren starts",
        "restore session reopen startup continue",
    ),
    thing(Subject::Privacy, "Delete now", "clear remove erase wipe browsing data"),
    near(Subject::Privacy, "Delete history", "Delete now", "clear erase browsing data visited"),
    near(
        Subject::Privacy,
        "Delete sign-ins and site data",
        "Delete now",
        "clear erase cookies cache log out logins storage",
    ),
    near(
        Subject::Protection,
        "How much is blocked",
        "",
        "thornwall shield ad ads adblock adblocker blocker trackers tracking protection ublock",
    ),
    thing(Subject::Protection, "Standard", "thornwall shield block ads trackers protection level"),
    thing(
        Subject::Protection,
        "Strict",
        "thornwall shield block cookie banners social fingerprint protection level",
    ),
    near(Subject::Protection, "Everything it blocked", "", "thornwall statistics numbers count"),
    thing(
        Subject::Protection,
        "Where Thornwall is off",
        "shield exceptions allowed websites whitelist allowlist",
    ),
    thing(
        Subject::Protection,
        "Faster scripts",
        "javascript jit speed slow performance lightning bolt",
    ),
    thing(
        Subject::Protection,
        "Turn them on when I come back to a website",
        "faster scripts javascript jit automatic",
    ),
    thing(Subject::Protection, "The lock around pages", "sandbox security hacker process"),
    near(
        Subject::Protection,
        "Break-in test",
        "The lock around pages",
        "sandbox security attack hacker",
    ),
    thing(
        Subject::Connection,
        "Who finds websites (DNS)",
        "dns over https doh quad9 cloudflare adguard provider names server encrypted",
    ),
    thing(Subject::Connection, "This computer", "dns names system default"),
    thing(Subject::Connection, "Quad9", "dns names over https doh encrypted"),
    thing(Subject::Connection, "Cloudflare", "dns names over https doh encrypted"),
    thing(Subject::Connection, "AdGuard", "dns names over https doh encrypted ads"),
    thing(Subject::Connection, "Your own", "dns names over https doh server address custom"),
    thing(Subject::Connection, "Proxy", "socks5 http vpn tor server network address port"),
    near(
        Subject::Passphrase,
        "Passphrase",
        "",
        "password lock encryption encrypt protect bookmarks sign-ins secret",
    ),
    near(Subject::Agent, "AI agents", "", "ai robot claude cursor chatgpt codex automation mcp"),
    thing(Subject::Agent, "Let agents use Hedgewren", "ai allow turn off on disable"),
    thing(
        Subject::Agent,
        "Connect an AI program",
        "claude desktop code cursor codex mcp command terminal disconnect",
    ),
    thing(Subject::Agent, "Claude Code", "ai connect agents program command"),
    thing(Subject::Agent, "Codex", "ai connect agents program openai chatgpt command"),
    thing(Subject::Agent, "Other programs", "ai connect agents mcp cursor claude desktop"),
    thing(Subject::Agent, "Terminal and scripts", "ai connect agents command line shell"),
    thing(
        Subject::Agent,
        "Remote agents",
        "ai claude phone mobile afar away remotely internet tailscale mcp connector",
    ),
    near(
        Subject::Agent,
        "Pair a program",
        "Remote agents",
        "ai claude phone afar code connect allow address remove",
    ),
    near(
        Subject::Agent,
        "Keep this computer awake meanwhile",
        "Remote agents",
        "ai claude sleep energy standby afar",
    ),
    thing(
        Subject::Agent,
        "Where agents work",
        "ai claude real tabs clean pages sandbox signed in window same browser",
    ),
    near(
        Subject::Agent,
        "Ask me for each website",
        "Where agents work",
        "ai claude afar permission allow always sites approved remove",
    ),
    thing(Subject::Agent, "What agents may do", "ai rights permissions allow"),
    thing(Subject::Agent, "Read, click and type", "agents ai rights permissions forms"),
    thing(Subject::Agent, "Only read", "agents ai rights permissions"),
    thing(Subject::Agent, "Let them run scripts", "agents ai javascript permissions"),
    thing(Subject::Agent, "Ask me before one starts", "agents ai permission confirm allow"),
    thing(
        Subject::Agent,
        "Let them open this computer and the home network",
        "agents ai localhost router local lan",
    ),
    thing(Subject::Agent, "Keep the files that agents get", "ai downloads results folder"),
    near(Subject::Updates, "Look for a new version", "", "update upgrade check install latest"),
    thing(
        Subject::Updates,
        "Look for new versions and block lists at every start and once a day",
        "automatic updates turn off on github",
    ),
    near(Subject::Updates, "Read what's new", "", "news changes release notes patch notes"),
    near(Subject::Shortcuts, "Keyboard shortcuts", "", "keys hotkeys"),
    thing(
        Subject::Developer,
        "RAM and CPU",
        "memory usage processor developer tools task manager performance slow which tab uses",
    ),
    near(Subject::About, "Version of Hedgewren", "", "about number build"),
    thing(
        Subject::About,
        "Thanks to",
        "licenses licences credits servo easylist fonts open source",
    ),
];

/// Something that fits what someone typed.
struct Match {
    subject: Subject,
    name: &'static str,
    near: &'static str,
    /// The keys, if it is a shortcut.
    keys: &'static [&'static str],
}

/// The field, and what someone typed there.
#[derive(Default)]
pub struct Finder {
    text: String,
    /// The row that Enter opens.
    chosen: usize,
    /// Whether the field had the keyboard already.
    is_known: bool,
}

impl Finder {
    pub fn is_looking(&self) -> bool {
        !self.text.trim().is_empty()
    }

    pub fn has_keyboard(&self, ui: &Ui) -> bool {
        ui.memory(|memory| memory.has_focus(Id::new(FIELD)))
    }

    /// Empties the field. Returns whether there was something in it.
    pub fn clear(&mut self, ui: &Ui) -> bool {
        let was_looking = !self.text.is_empty();
        self.text.clear();
        self.chosen = 0;
        parts::forget_typing(ui, FIELD);
        was_looking
    }

    /// Gives the field the keyboard the next time it is drawn.
    pub fn take_keyboard(&mut self) {
        self.is_known = false;
    }

    pub fn field(&mut self, ui: &mut Ui, width: f32) {
        let id = Id::new(FIELD);
        let is_typing = self.has_keyboard(ui);
        let frame = egui::Frame::new()
            .fill(paper())
            .corner_radius(CARD)
            .inner_margin(Margin { left: 36, right: 12, top: 7, bottom: 7 })
            .stroke(Stroke::new(LINE, if is_typing { ink() } else { faded() }));
        if is_typing && self.is_looking() {
            let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            if pressed(Key::ArrowDown) {
                self.chosen += 1;
            }
            if pressed(Key::ArrowUp) {
                self.chosen = self.chosen.saturating_sub(1);
            }
        }
        let size = vec2(width, HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            let field = TextEdit::singleline(&mut self.text)
                .id(id)
                .hint_text(RichText::new(FIELD).color(faded()))
                .text_color(ink())
                .frame(frame)
                // Enter opens the first one, and someone may want to go on typing then.
                .return_key(None)
                .desired_width(f32::INFINITY);
            let response = ui.add(field);
            response.widget_info(|| WidgetInfo::text_edit(true, FIELD, &self.text, FIELD));
            let glass = pos2(response.rect.left() + 20.0, response.rect.center().y);
            draw(ui.painter(), glass, faded(), dots::SEARCH);
            // Someone who opens the settings looks for something.
            if !std::mem::replace(&mut self.is_known, true) {
                response.request_focus();
            }
            if field_menu(ui, &response, &mut self.text, false) || response.changed() {
                self.chosen = 0;
            }
        });
    }

    /// Shows what fits. Returns the page and the part of it that someone wants to see.
    pub fn show(&mut self, ui: &mut Ui, is_hidden: bool) -> Option<(Subject, &'static str)> {
        let found = find(&self.text, is_hidden);
        if found.is_empty() {
            ui.label("Nothing in the settings has these words. Try fewer, or another one.");
            return None;
        }
        self.chosen = self.chosen.min(found.len() - 1);
        ui.spacing_mut().item_spacing.y = 2.0;
        let enter = self.has_keyboard(ui) && ui.input(|input| input.key_pressed(Key::Enter));
        let mut wanted = enter.then_some(self.chosen);
        for (index, thing) in found.iter().enumerate() {
            if show_match(ui, thing, index == self.chosen) {
                wanted = Some(index);
            }
        }
        wanted.map(|index| (found[index].subject, found[index].near))
    }
}

/// Returns whether someone clicked on it.
fn show_match(ui: &mut Ui, thing: &Match, is_chosen: bool) -> bool {
    let (subject, icon) = thing.subject.look();
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let label = format!("{}, {subject}", thing.name);
    row.widget_info(|| WidgetInfo::selected(WidgetType::Link, true, is_chosen, &label));
    let fill = touched(&row, shade()).or(is_chosen.then_some(paper()));
    parts::row_background(ui, &row, rect, fill);
    draw(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), ink(), icon);
    let mut place = rect.with_min_x(rect.left() + 42.0).with_max_x(rect.right() - 12.0);
    if !thing.keys.is_empty() {
        let keys = thing.keys.join("+");
        let width = parts::width(ui, &keys, look::small());
        let end = place.with_min_x(place.right() - width);
        parts::text(ui, end, &keys, look::small(), faded());
        place.max.x -= width + 12.0;
    }
    let (above, below) = place.shrink2(vec2(0.0, 5.0)).split_top_bottom_at_fraction(0.5);
    parts::text(ui, above, thing.name, look::bold(look::body()), ink());
    parts::text(ui, below, subject, look::small(), faded());
    row.clicked()
}

/// What fits the words that someone typed, the best first.
fn find(text: &str, is_hidden: bool) -> Vec<Match> {
    let text = text.trim().to_lowercase();
    let typed: Vec<_> = text.split_whitespace().collect();
    let things = THINGS.iter().map(|thing| {
        let Thing { subject, name, near, words } = *thing;
        (Match { subject, name, near, keys: &[] }, words.to_owned())
    });
    let shortcuts = SHORTCUTS.iter().map(|&(keys, name)| {
        let words = format!("{} {}", keys.join(" "), keys.join("+")).to_lowercase();
        (Match { subject: Subject::Shortcuts, name, near: name, keys }, words)
    });
    let mut found: Vec<_> = things
        .chain(shortcuts)
        .filter(|(thing, _)| !is_hidden || thing.subject.is_for_hidden())
        .filter_map(|(thing, words)| {
            // Someone here wants to change something, and a shortcut only says how it is.
            let behind = if thing.keys.is_empty() { 0 } else { 2 };
            Some((rank(&text, &typed, &thing, &words)? + behind, thing))
        })
        .collect();
    // Those that are equally good keep the order of the pages.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, thing)| thing).take(MOST).collect()
}

/// How well something fits. Less is better, and nothing means not at all.
fn rank(text: &str, typed: &[&str], thing: &Match, words: &str) -> Option<usize> {
    let name = thing.name.to_lowercase();
    if name.starts_with(text) {
        return Some(0);
    }
    let subject = thing.subject.look().0.to_lowercase();
    let begins = |text: &str, word: &str| {
        let mut others = text.split(|letter: char| !letter.is_alphanumeric() && letter != '+');
        others.any(|other| other.starts_with(word))
    };
    typed.iter().try_fold(1, |rank, word| {
        let step = if begins(&name, word) {
            0
        } else if begins(words, word) || words.split(' ').any(|other| other.starts_with(word)) {
            1
        } else if begins(&subject, word) {
            2
        } else if word.chars().count() >= 3 && (name.contains(word) || words.contains(word)) {
            3
        } else {
            return None;
        };
        Some(rank + step)
    })
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Pos2, RawInput, Rect};
    use hedgewren_engine::EventLoopWaker;

    use super::*;
    use crate::chrome::Sources;
    use crate::downloads::Downloads;
    use crate::guest::Sight;
    use crate::keeper::Keeper;
    use crate::memory::Memory;
    use crate::meter::Meter;
    use crate::mode::Mode;
    use crate::scenery::Scenery;
    use crate::settings::{Settings, Wish};
    use crate::updates::{Updates, VERSION};

    /// Whether these are on their page depends on the computer and on other choices.
    const SOMETIMES: [&str; 3] = [
        "Look for new versions and block lists at every start and once a day",
        "Let them run scripts",
        "Remote agents",
    ];

    struct Waker;

    impl EventLoopWaker for Waker {
        fn clone_box(&self) -> Box<dyn EventLoopWaker> {
            Box::new(Self)
        }

        fn wake(&self) {}
    }

    /// A window that shows nothing but the settings.
    struct Window {
        ctx: Context,
        settings: Settings,
        memory: Memory,
        scenery: Scenery,
        downloads: Downloads,
        updates: Updates,
        meter: Meter,
        keeper: Keeper,
        has_left: bool,
    }

    impl Window {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let ctx = Context::default();
            look::apply(&ctx);
            let mut memory = Memory::open_at(folder.path().to_owned());
            memory.set_mode(Mode::Everyday);
            Self {
                ctx,
                settings: Settings::default(),
                memory,
                scenery: Scenery::default(),
                downloads: Downloads::new(Box::new(Waker)),
                updates: Updates::new(Box::new(Waker)),
                meter: Meter::new(Box::new(Waker)),
                keeper: Keeper::new(),
                has_left: false,
            }
        }

        /// Draws once, and returns the names of all parts of the page that someone can go to.
        fn draw(&mut self, events: Vec<Event>) -> Vec<String> {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1240.0, 765.0));
            let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let sources = Sources {
                downloads: &self.downloads,
                updates: &self.updates,
                keeper: &self.keeper,
                hidden: None,
                remote: None,
                sight: Sight::default(),
                meter: &self.meter,
                copy_page: &|| None,
            };
            let mut output = self.ctx.run_ui(input, |root| {
                let wish = self.settings.show(root, &mut self.memory, &mut self.scenery, &sources);
                self.has_left |= matches!(wish, Wish::Leave);
            });
            output.textures_delta.clear();
            self.ctx.data_mut(|data| data.remove_temp(Id::NULL)).unwrap_or_default()
        }
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn names(text: &str) -> Vec<&'static str> {
        find(text, false).iter().map(|thing| thing.name).collect()
    }

    #[test]
    fn everything_on_the_pages_can_be_found_and_is_there() {
        let mut missing = Vec::new();
        for (subject, page, _) in Subject::ALL {
            let mut window = Window::new();
            window.settings = Settings::about(subject);
            let mut parts = window.draw(vec![]);
            parts.extend(window.draw(vec![]));
            for part in parts.iter().filter(|part| !part.contains(VERSION)) {
                let found = find(part, false);
                let is_found = found.iter().any(|it| it.subject == subject && it.near == part);
                if !is_found {
                    missing.push(format!("nobody finds \"{part}\" under {page}"));
                }
            }
            let shortcuts = SHORTCUTS.iter().map(|&(_, name)| (Subject::Shortcuts, name));
            let things = THINGS.iter().map(|thing| (thing.subject, thing.near)).chain(shortcuts);
            for (_, near) in things.filter(|&(other, near)| other == subject && !near.is_empty()) {
                if !parts.iter().any(|part| part == near) && !SOMETIMES.contains(&near) {
                    missing.push(format!("\"{near}\" isn't under {page}"));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn other_words_for_the_same_thing_work_too() {
        for (text, name) in [
            ("dark", "Light"),
            ("ram", "RAM and CPU"),
            ("ram saver", "Let tabs sleep after 5 minutes out of sight"),
            ("hide sidebar", "Show the sidebar"),
            ("  SIDEBAR ", "Sidebar"),
            ("animations", "Movement"),
            ("ads", "How much is blocked"),
            ("clear cookies", "Delete sign-ins and site data"),
            ("password", "Passphrase"),
            ("vpn", "Proxy"),
            ("dns", "Who finds websites (DNS)"),
            ("claude", "Claude Code"),
            ("ctrl+t", "New tab"),
            ("f9", "Show or hide the sidebar"),
        ] {
            assert_eq!(names(text).first(), Some(&name), "{text}: {:?}", names(text));
        }
        assert!(names("zebra").is_empty());
        // All words have to fit.
        assert!(names("sidebar zebra").is_empty());
        // The rest belongs to the other windows.
        assert!(!find("sidebar", true).is_empty());
        assert!(find("passphrase", true).is_empty());
    }

    #[test]
    fn enter_goes_there_and_escape_goes_back() {
        let mut window = Window::new();
        let is_typing =
            |window: &Window| window.ctx.memory(|memory| memory.has_focus(Id::new(FIELD)));
        window.draw(vec![]);
        window.draw(vec![]);
        // Someone can type right away.
        assert!(is_typing(&window));
        window.draw(vec![Event::Text("strict".to_owned())]);
        assert!(window.draw(vec![]).is_empty(), "the page is still there");
        window.draw(vec![key(Key::Escape)]);
        window.draw(vec![]);
        assert!(is_typing(&window));
        assert!(window.draw(vec![]).contains(&"Colours".to_owned()));

        window.draw(vec![Event::Text("strict".to_owned())]);
        window.draw(vec![key(Key::Enter)]);
        assert!(window.draw(vec![]).contains(&"Strict".to_owned()));
        // Escape has nothing to empty any more.
        window.draw(vec![key(Key::Escape)]);
        assert!(window.has_left);
    }
}
