//! The settings, with a page for each subject.

use std::time::SystemTime;

use egui::{
    Align, CentralPanel, Frame, Key, Layout, Margin, Panel, RichText, ScrollArea, Sense, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{NAME, Search};
use hedgewren_updater::Step;
use hedgewren_vault::Error;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use zeroize::Zeroizing;

use crate::agent_page::AgentPage;
use crate::chrome::{Action, Sources};
use crate::connection::Connection;
use crate::customise;
use crate::developer_page;
use crate::dots::{self, Icon, draw};
use crate::downloads::size;
use crate::keeper::Keeper;
use crate::look::{self, faded, ink};
use crate::memory::Memory;
use crate::mode::Mode;
use crate::parts::{self, check, deletes, forget_typing, icon_button, option, secret};
use crate::scenery::Scenery;
use crate::settings_search::Finder;
use crate::shield;
use crate::start::not_saved;
use crate::updates::{Updates, VERSION, count};

/// How wide the list of subjects is.
const LIST: f32 = 180.0;
const GAP: f32 = 36.0;
/// How wide a page is at most. Longer lines are hard to read.
const PAGE: f32 = 560.0;
const EDGE: f32 = 24.0;
/// Short passphrases can be guessed by trying them all.
const SHORTEST_PASSPHRASE: usize = 12;
const PASSPHRASES: [&str; 4] =
    ["Current passphrase", "Passphrase", "New passphrase", "The same again"];

const PROTECTION: &str = if cfg!(windows) {
    "Your bookmarks, settings, sign-ins and history are in encrypted files that only your Windows \
     account can open. A passphrase also keeps them from other people who use your account."
} else {
    "Your bookmarks, settings, sign-ins and history are kept in encrypted files, but only if you \
     set a passphrase. Without one, Hedgewren forgets them when it closes."
};

pub const SHORTCUTS: &[(&[&str], &str)] = &[
    (&["Ctrl", "T"], "New tab"),
    (&["Ctrl", "W"], "Close the tab"),
    (&["Ctrl", "Shift", "T"], "Reopen the closed tab"),
    (&["Ctrl", "Shift", "N"], "New hidden window"),
    (&["Ctrl", "Tab"], "Next tab"),
    (&["Ctrl", "Shift", "Tab"], "Tab before"),
    (&["Ctrl", "1"], "First tab, and so on up to 8"),
    (&["Ctrl", "9"], "Last tab"),
    (&["Ctrl", "L"], "Search or type an address"),
    (&["Ctrl", "F"], "Find in the page"),
    (&["Ctrl", "D"], "Add to bookmarks, or remove"),
    (&["Ctrl", "S"], "Save the page"),
    (&["Ctrl", "J"], "Downloads"),
    (&["Ctrl", "H"], "History"),
    (&["Alt", "Left"], "Back"),
    (&["Alt", "Right"], "Forward"),
    (&["Ctrl", "R"], "Reload"),
    (&["Ctrl", "+"], "Make the page larger, also with the wheel"),
    (&["Ctrl", "-"], "Make the page smaller"),
    (&["Ctrl", "0"], "Usual size of the page"),
    (&["F11"], "Full screen, on and off"),
    (&["F9"], "Show or hide the sidebar"),
    (&["Ctrl", ","], "Settings"),
    (&["F12"], "What takes RAM and CPU"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Subject {
    #[default]
    Look,
    Search,
    Files,
    Privacy,
    Protection,
    Connection,
    Passphrase,
    Agent,
    Updates,
    Shortcuts,
    Developer,
    About,
}

impl Subject {
    pub const ALL: [(Self, &str, Icon); 12] = [
        (Self::Look, "Look", dots::BRUSH),
        (Self::Search, "Search", dots::SEARCH),
        (Self::Files, "Files", dots::SAVE),
        (Self::Privacy, "Privacy", dots::HOURGLASS),
        (Self::Protection, "Thornwall", dots::SHIELD),
        (Self::Connection, "Connection", dots::GLOBE),
        (Self::Passphrase, "Passphrase", dots::KEY),
        (Self::Agent, "Agent", dots::ROBOT),
        (Self::Updates, "Updates", dots::ARRIVE),
        (Self::Shortcuts, "Shortcuts", dots::KEYBOARD),
        (Self::Developer, "Developer", dots::CHIP),
        (Self::About, "About", dots::WREN),
    ];

    /// The name and the icon.
    pub fn look(self) -> (&'static str, Icon) {
        let (_, name, icon) = Self::ALL[self as usize];
        (name, icon)
    }

    /// Whether there is something to choose about this in a hidden window. The rest is fixed there, or
    /// belongs to the other windows.
    pub fn is_for_hidden(self) -> bool {
        matches!(
            self,
            Self::Look
                | Self::Search
                | Self::Files
                | Self::Protection
                | Self::Shortcuts
                | Self::Developer
                | Self::About
        )
    }
}

/// What the person wants after they saw the settings.
pub enum Wish {
    Stay,
    Leave,
    ReadNews,
    Do(Action),
}

#[derive(Default)]
pub struct Settings {
    subject: Subject,
    finder: Finder,
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    /// What came of the last button.
    answer: &'static str,
    /// Which of the two buttons that delete something ask whether the person is sure.
    asks: [bool; 2],
    /// This is here only while someone looks at that page.
    agent: Option<AgentPage>,
    /// In a box, because it has a lot to remember.
    connection: Box<Connection>,
}

impl Settings {
    /// The page about this.
    pub fn about(subject: Subject) -> Self {
        Self { subject, ..Self::default() }
    }

    /// Lets someone type what they look for.
    pub fn start_finding(&mut self) {
        self.finder.take_keyboard();
    }

    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &mut Memory,
        scenery: &mut Scenery,
        sources: &Sources,
    ) -> Wish {
        let mut wish = Wish::Stay;
        let room = root.available_width() - 2.0 * EDGE;
        let is_wide = room >= LIST + GAP + PAGE * 0.7;
        let is_hidden = memory.is_hidden();
        // This has to come first, because the field would lose the keyboard over it.
        let is_done = root.input(|input| input.key_pressed(Key::Escape));
        let stops_looking = is_done && self.finder.clear(root);
        if stops_looking {
            self.finder.take_keyboard();
        }
        let width = room.min(if is_wide { LIST + GAP + PAGE } else { PAGE });
        let side = EDGE + ((room - width) / 2.0).max(0.0);

        let edges = Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 16 });
        let top = Panel::top("settings title").frame(edges).show_separator_line(false);
        top.resizable(false).show(root, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(side);
                let size = vec2(width, 0.0);
                ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                    ui.label(look::title("Settings", 2.0).color(ink()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked() {
                            wish = Wish::Leave;
                        }
                        if is_wide {
                            ui.add_space(GAP - 16.0);
                            self.finder.field(ui, PAGE * 0.5);
                        }
                    });
                });
            });
            if !is_wide {
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.allocate_ui(vec2(width, 0.0), |ui| self.finder.field(ui, width));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.allocate_ui(vec2(width, 0.0), |ui| {
                        ui.horizontal_wrapped(|ui| self.subjects(ui, false, is_hidden));
                    });
                });
            }
        });
        let is_typing = root.memory(|memory| memory.focused().is_some());
        if is_done && !stops_looking && (!is_typing || self.finder.has_keyboard(root)) {
            wish = Wish::Leave;
        }
        if is_wide {
            let list = Panel::left("subjects").frame(Frame::NONE).show_separator_line(false);
            list.resizable(false).exact_size(side + LIST + GAP).show(root, |ui| {
                // A low window has no room for all of them.
                let area = ScrollArea::vertical().id_salt("subjects").auto_shrink(false);
                area.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_max_width(LIST);
                            self.subjects(ui, true, is_hidden);
                        });
                    });
                });
            });
        }
        CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
            // Every page begins at its top.
            let place = (self.subject as u8, self.finder.is_looking());
            let area = ScrollArea::vertical().id_salt(place).auto_shrink(false);
            area.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(if is_wide { 6.0 } else { side });
                    ui.vertical(|ui| {
                        ui.set_max_width(if is_wide { width - LIST - GAP } else { width });
                        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                        ui.add_space(6.0);
                        if self.finder.is_looking() {
                            if let Some((subject, name)) = self.finder.show(ui, is_hidden) {
                                self.go_to(ui, subject);
                                parts::seek(ui.ctx(), name);
                                ui.ctx().request_repaint();
                            }
                        } else {
                            match self.page(ui, memory, scenery, sources) {
                                Wish::Stay => {}
                                other => wish = other,
                            }
                            parts::stop_seeking(ui.ctx());
                        }
                        ui.add_space(EDGE);
                    });
                });
            });
        });
        let stays = matches!(
            wish,
            Wish::Stay
                | Wish::Do(
                    Action::ForgetSites
                        | Action::OpenFolder
                        | Action::Remote(_)
                        | Action::CloseTab(_)
                        | Action::CloseCleanPage(_)
                )
        );
        if !stays {
            self.forget(root);
        }
        wish
    }

    fn go_to(&mut self, ui: &Ui, subject: Subject) {
        if subject != self.subject {
            self.forget(ui);
            self.subject = subject;
        }
        self.finder.clear(ui);
    }

    /// The subjects, below each other or next to each other.
    fn subjects(&mut self, ui: &mut Ui, is_list: bool, is_hidden: bool) {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (subject, name, icon) in Subject::ALL {
            if is_hidden && !subject.is_for_hidden() {
                continue;
            }
            let is_front = subject == self.subject && !self.finder.is_looking();
            let width =
                if is_list { LIST } else { 36.0 + parts::width(ui, name, look::row()) + 12.0 };
            let (rect, response) = ui
                .allocate_ui(vec2(width, parts::ROW_HEIGHT), |ui| parts::row(ui, is_front, 0.0))
                .inner;
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, is_front, name)
            });
            draw(ui.painter(), pos2(rect.left() + 19.0, rect.center().y), ink(), icon);
            let place = rect.with_min_x(rect.left() + 36.0);
            parts::text(ui, place, name, look::row(), ink());
            if response.clicked() && !is_front {
                self.go_to(ui, subject);
            }
        }
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        memory: &mut Memory,
        scenery: &mut Scenery,
        sources: &Sources,
    ) -> Wish {
        let mut wish = Wish::Stay;
        if self.subject != Subject::Look {
            scenery.put_small_away();
        }
        match self.subject {
            Subject::Look => {
                let mut look = memory.contents().look.clone();
                customise::choices(ui, &mut look, scenery);
                if look != memory.contents().look {
                    memory.set_look(look);
                    ui.ctx().request_repaint();
                }
                ui.add_space(8.0);
                parts::heading(ui, "Tabs");
                let mut sleep = memory.contents().tabs_sleep;
                if check(ui, &mut sleep, "Let tabs sleep after 5 minutes out of sight") {
                    memory.set_tabs_sleep(sleep);
                }
                let what = "A sleeping tab takes almost no memory. Its page loads again when you \
                            come back. Pages that you typed something into stay awake.";
                ui.label(RichText::new(what).small().color(faded()));
            }
            Subject::Search => search(ui, memory),
            Subject::Files => wish = files(ui, memory),
            Subject::Privacy => wish = self.privacy(ui, memory, sources.keeper),
            Subject::Protection => {
                if shield::settings(ui, memory) {
                    wish = Wish::Do(Action::Thornwall);
                }
                if !memory.is_hidden() && lock(ui) {
                    wish = Wish::Do(Action::BreakIn);
                }
            }
            Subject::Connection => self.connection.show(ui, memory),
            Subject::Passphrase => self.passphrase(ui, memory),
            Subject::Agent => {
                let page = self.agent.get_or_insert_default();
                if let Some(action) = page.show(ui, memory, sources) {
                    wish = Wish::Do(action);
                }
            }
            Subject::Updates => wish = show_updates(ui, memory, sources.updates),
            Subject::Shortcuts => shortcuts(ui),
            Subject::Developer => {
                if let Some(action) = developer_page::show(ui, sources.meter) {
                    wish = Wish::Do(action);
                }
            }
            Subject::About => about(ui),
        }
        // What Windows does is said next to the passphrase already.
        if let Some(problem) = memory.problem() {
            let is_said = matches!(problem, Error::Unprotected);
            if !is_said || self.subject != Subject::Passphrase {
                ui.add_space(8.0);
                ui.label(not_saved(problem));
            }
        }
        wish
    }

    /// What stays when the browser closes.
    fn privacy(&mut self, ui: &mut Ui, memory: &mut Memory, keeper: &Keeper) -> Wish {
        let mut wish = Wish::Stay;
        ui.label("What should Hedgewren remember after you close it?");
        ui.add_space(4.0);
        for mode in Mode::ALL {
            if option(ui, mode == memory.mode(), mode.name(), mode.meaning()) {
                memory.set_mode(mode);
                self.answer = "";
            }
        }
        ui.add_space(4.0);
        ui.label(what_goes(memory));
        if memory.mode() != Mode::CleanSlate && !memory.lasts() {
            ui.label(
                "Nothing protects your files here yet, so Hedgewren forgets everything, whatever \
                 you choose. Set a passphrase to change that.",
            );
        }
        if memory.mode() == Mode::Everyday {
            let mut opens = memory.contents().opens_tabs_again;
            if check(ui, &mut opens, "Open my tabs again when Hedgewren starts") {
                memory.set_opens_tabs_again(opens);
            }
        }

        ui.add_space(8.0);
        parts::heading(ui, "Delete now");
        let [asks_history, asks_sites] = &mut self.asks;
        let question = "This deletes the list of all pages that you visited, and nobody can bring \
                        it back.";
        if deletes(ui, asks_history, "Delete history", question) {
            keeper.forget_history();
            self.answer = "Your history is deleted.";
        }
        let question = "This signs you out of all websites and deletes what they stored here, and \
                        nobody can bring it back.";
        if deletes(ui, asks_sites, "Delete sign-ins and site data", question) {
            wish = Wish::Do(Action::ForgetSites);
            self.answer = "Your sign-ins and the data of websites are deleted. Pages that are \
                           open notice it once they load again.";
        }
        if let Some(problem) = keeper.problem() {
            ui.label(format!("Hedgewren couldn't change the files on this computer. {problem}"));
        } else if !self.answer.is_empty() {
            ui.label(self.answer);
        }
        wish
    }

    fn passphrase(&mut self, ui: &mut Ui, memory: &mut Memory) {
        if memory.mode() == Mode::CleanSlate {
            ui.label(
                "You chose Clean slate, so there is nothing that a passphrase could protect. \
                 Hedgewren writes down none of your bookmarks, sign-ins or pages, and it deletes \
                 what was there before.",
            );
            return;
        }
        ui.label(PROTECTION);
        ui.label(
            "It can't keep them from a harmful program on this computer. If you forget the \
             passphrase, nobody can bring them back.",
        );
        ui.add_space(4.0);
        let has_passphrase = memory.has_passphrase();
        if has_passphrase {
            secret(ui, "Current passphrase", &mut self.current);
        }
        let name = if has_passphrase { "New passphrase" } else { "Passphrase" };
        secret(ui, name, &mut self.new);
        let enter = secret(ui, "The same again", &mut self.again);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let set = if has_passphrase { "Change passphrase" } else { "Set passphrase" };
            if ui.button(set).clicked() || enter {
                self.set_passphrase(ui, memory);
            }
            // Without Windows, a passphrase is the only protection.
            if cfg!(windows) && has_passphrase && ui.button("Remove passphrase").clicked() {
                self.remove_passphrase(ui, memory);
            }
        });
        if !self.answer.is_empty() {
            ui.label(self.answer);
        }
    }

    fn set_passphrase(&mut self, ui: &Ui, memory: &mut Memory) {
        self.answer = if !memory.is_passphrase(&self.current) {
            "That isn't the current passphrase."
        } else if self.new.chars().count() < SHORTEST_PASSPHRASE {
            "Use at least 12 characters. Four words that have nothing to do with each other work well."
        } else if self.new != self.again {
            "The two new passphrases are different."
        } else if memory.set_passphrase(Some(&self.new)).is_ok() {
            self.forget(ui);
            "The passphrase is set. Hedgewren asks for it the next time it starts."
        } else {
            "The passphrase couldn't be saved, so nothing changed."
        };
    }

    fn remove_passphrase(&mut self, ui: &Ui, memory: &mut Memory) {
        self.answer = if !memory.is_passphrase(&self.current) {
            "That isn't the current passphrase."
        } else if memory.set_passphrase(None).is_ok() {
            self.forget(ui);
            "The passphrase is gone. Your Windows account still protects the file."
        } else {
            "The passphrase couldn't be removed, so nothing changed."
        };
    }

    /// Wipes what was typed.
    fn forget(&mut self, ui: &Ui) {
        PASSPHRASES.iter().for_each(|name| forget_typing(ui, name));
        self.connection.forget(ui);
        let finder = std::mem::take(&mut self.finder);
        *self = Self { subject: self.subject, finder, ..Self::default() };
    }
}

/// Says plainly what is lost, as long as the person can still change their mind.
fn what_goes(memory: &Memory) -> String {
    match memory.mode() {
        Mode::Everyday => "Pages stay in your history for 90 days. Open it with Ctrl+H.".to_owned(),
        Mode::ShortMemory => {
            "When you close Hedgewren, it deletes your whole history, and nobody can bring it \
             back. Until then, you can open it with Ctrl+H."
                .to_owned()
        }
        Mode::CleanSlate => {
            let bookmarks = match memory.contents().bookmarks.len() {
                0 => "your bookmarks".to_owned(),
                1 => "your bookmark".to_owned(),
                count => format!("your {count} bookmarks"),
            };
            format!(
                "When you close Hedgewren, it deletes {bookmarks}, your history, your sign-ins and \
                 your settings, and nobody can bring them back. Until then, you can still choose \
                 something else. Files in your Downloads folder stay."
            )
        }
    }
}

fn search(ui: &mut Ui, memory: &mut Memory) {
    ui.label(
        "What you type goes to this search engine once you press Enter, and not before. The pages \
         that Hedgewren suggests while you type are your own bookmarks and the ones you visited.",
    );
    ui.add_space(4.0);
    for search in Search::ALL {
        let meaning = match search {
            Search::DuckDuckGo => "Its small page without scripts. It opens the fastest.",
            Search::Brave => "Finds pages with an index of its own.",
            Search::Mojeek => "A small British engine with an index of its own.",
            Search::Startpage => "Asks bigger engines for you, and doesn't tell them who you are.",
            Search::Google => "Knows the most pages, but can use your searches to show you ads.",
        };
        if option(ui, search == memory.contents().search, search.name(), meaning) {
            memory.set_search(search);
        }
    }
}

fn files(ui: &mut Ui, memory: &mut Memory) -> Wish {
    ui.label(
        "Files that you save go to the Downloads folder of this computer. Ctrl+J shows what you \
         saved since you opened Hedgewren.",
    );
    let mut asks = memory.contents().asks_where;
    if check(ui, &mut asks, "Ask me every time where a file goes") {
        memory.set_asks_where(asks);
    }
    ui.add_space(4.0);
    if ui.button("Open the Downloads folder").clicked() {
        return Wish::Do(Action::OpenFolder);
    }
    Wish::Stay
}

fn show_updates(ui: &mut Ui, memory: &mut Memory, updates: &Updates) -> Wish {
    let mut wish = Wish::Stay;
    let allowed = memory.contents().updates;
    parts::heading(ui, format!("This is {NAME} {VERSION}"));
    let has_proxy = memory.contents().route.proxy.is_some();
    let lists = updates.lists().filter(|lists| lists.is_possible());
    let is_possible = updates.is_possible() || lists.is_some();
    if has_proxy && is_possible && updates.ready().is_none() {
        ui.label(
            "Hedgewren doesn't look for new versions or block lists while you use a proxy, because \
             the question would go around it. Turn the proxy off now and then to get them.",
        );
    } else {
        ui.label(state(updates, allowed));
        if let Some(step) = updates.step() {
            let bar = vec2(ui.available_width().min(320.0), 6.0);
            let (area, _) = ui.allocate_exact_size(bar, Sense::hover());
            dots::bar(ui.painter(), area, count(step), 100, ink());
        }
    }
    if let Some(lists) = updates.lists() {
        ui.label(lists_state(lists.state()));
    }
    ui.horizontal_wrapped(|ui| {
        if updates.ready().is_some() {
            if ui.button("Update now").clicked() {
                wish = Wish::Do(Action::Update);
            }
        } else if is_possible && allowed && !has_proxy {
            let is_busy = updates.is_checking() || updates.step().is_some();
            ui.add_enabled_ui(!is_busy, |ui| {
                if ui.button("Look now").clicked() {
                    updates.check_now();
                }
            });
        }
        if ui.button("Read what's new").clicked() {
            wish = Wish::ReadNews;
        }
    });
    if is_possible {
        ui.add_space(8.0);
        let mut allows = allowed;
        let choice = "Look for new versions and block lists at every start and once a day";
        if check(ui, &mut allows, choice) {
            memory.set_updates(allows);
        }
        ui.label(
            "Hedgewren asks GitHub, where its versions and block lists are kept. GitHub sees your \
             internet address, and the question says nothing else about you. New lists stop new \
             ads and trackers, and updates close security holes that others know about, so leave \
             this on.",
        );
    }
    wish
}

/// How it stands with the next version.
fn state(updates: &Updates, allowed: bool) -> String {
    if let Some(update) = updates.ready() {
        format!(
            "Hedgewren {} is ready. It goes in when you close the window. If you update now, the \
             window closes with all tabs, and the new version opens a moment later.",
            update.version
        )
    } else if !updates.is_possible() {
        "This copy doesn't update itself. Look for a new version now and then, because updates \
         close security holes: github.com/hedgewren/hedgewren/releases"
            .to_owned()
    } else if !allowed {
        "Hedgewren doesn't look for new versions, because you turned that off.".to_owned()
    } else if let Some(step) = updates.step() {
        match step {
            Step::Loading { version, loaded, all } => {
                format!("Hedgewren {version} is arriving: {} of {}.", size(*loaded), size(*all))
            }
            Step::Unpacking { version } => format!("Hedgewren {version} is almost ready."),
        }
    } else if updates.is_checking() {
        "Looking for a new version.".to_owned()
    } else if let Some(problem) = updates.problem() {
        format!("The last check didn't work. {problem}")
    } else if let Some(last) = updates.last_check() {
        format!("You have the newest version. Hedgewren looked {}.", ago(last))
    } else {
        "Hedgewren hasn't looked for a new version yet.".to_owned()
    }
}

/// How old the block lists are, and when they were last asked for.
fn lists_state(state: crate::fresh::State) -> String {
    let made = Timestamp::from_second(i64::try_from(state.made).unwrap_or_default());
    let day = made
        .map(|made| made.to_zoned_datetime(TimeZone::system()).strftime("%-d %B %Y").to_string());
    let lists = match day {
        Ok(day) => format!("Block lists from {day}."),
        Err(_) => "Block lists.".to_owned(),
    };
    match state.last_check {
        Some(last) => format!("{lists} Hedgewren asked {}.", ago(last)),
        None => lists,
    }
}

/// How long ago something was, in words.
fn ago(time: SystemTime) -> String {
    let minutes = time.elapsed().unwrap_or_default().as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return "just now".to_owned(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

/// Returns whether the person wants to see the break-in test.
fn lock(ui: &mut Ui) -> bool {
    ui.add_space(8.0);
    parts::heading(ui, "The lock around pages");
    ui.label(
        "Every website is locked in a process of its own. That keeps a page that somebody has hacked \
         away from your files. You can watch one try.",
    );
    ui.button("Break-in test").clicked()
}

fn shortcuts(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 5.0;
    for (names, what) in SHORTCUTS {
        let row = ui.horizontal(|ui| {
            let size = vec2(150.0, 24.0);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(150.0);
                parts::keys(ui, names);
            });
            ui.label(*what);
        });
        parts::is_here(ui, what, row.response.rect);
    }
}

fn about(ui: &mut Ui) {
    parts::heading(ui, format!("{NAME} {VERSION}"));
    ui.label(
        "You decide what it remembers when it closes: everything, everything but your history, or \
         nothing. The choice is under Privacy.",
    );
    ui.label(
        "This is an early version. It can't stop every harmful page from breaking out yet, so \
         don't use it for banking or important accounts.",
    );
    ui.add_space(8.0);
    parts::heading(ui, "Thanks to");
    ui.label("Servo, the engine that shows the pages.");
    ui.label(
        "The EasyList authors (easylist.to), whose lists block ads, trackers and banners. Used \
         under CC BY-SA 3.0.",
    );
    ui.label(
        "Raymond Hill and the others who write the lists of uBlock Origin \
         (github.com/uBlockOrigin/uAssets), under the GPL 3.",
    );
    ui.label(
        "The Braille Institute for the letters of all texts, and the Redaction Project for the \
         letters of the titles.",
    );
}
