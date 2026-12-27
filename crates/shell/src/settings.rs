//! The settings, with a page for each subject.

use std::time::SystemTime;

use egui::{
    Align, CentralPanel, Frame, Key, Layout, Margin, Panel, ScrollArea, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use hedgewren_core::Search;
use hedgewren_vault::Error;
use zeroize::Zeroizing;

use crate::customise;
use crate::dots::{self, Icon, draw};
use crate::look::{self, ink};
use crate::memory::{Memory, Preset};
use crate::parts::{self, check, forget_typing, icon_button, option, secret};
use crate::scenery::Scenery;
use crate::start::not_saved;
use crate::updates::{Updates, VERSION};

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
    "Your bookmarks and settings are in an encrypted file that only your Windows account can open. \
     A passphrase also keeps them from other people who use your account."
} else {
    "Your bookmarks and settings are kept in an encrypted file, but only if you set a passphrase. \
     Without one, Hedgewren forgets them when it closes."
};

const SHORTCUTS: &[(&[&str], &str)] = &[
    (&["Ctrl", "T"], "New tab"),
    (&["Ctrl", "W"], "Close the tab"),
    (&["Ctrl", "Tab"], "Next tab"),
    (&["Ctrl", "Shift", "Tab"], "Tab before"),
    (&["Ctrl", "1"], "First tab, and so on up to 8"),
    (&["Ctrl", "9"], "Last tab"),
    (&["Ctrl", "L"], "Search or type an address"),
    (&["Ctrl", "F"], "Find in the page"),
    (&["Ctrl", "D"], "Add to bookmarks, or remove"),
    (&["Alt", "Left"], "Back"),
    (&["Alt", "Right"], "Forward"),
    (&["Ctrl", "R"], "Reload"),
    (&["Ctrl", "+"], "Make the page larger"),
    (&["Ctrl", "-"], "Make the page smaller"),
    (&["Ctrl", "0"], "Usual size of the page"),
    (&["F9"], "Show or hide the sidebar"),
    (&["Ctrl", ","], "Settings"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Subject {
    #[default]
    Look,
    Search,
    Protection,
    Passphrase,
    Updates,
    Shortcuts,
    About,
}

impl Subject {
    const ALL: [(Self, &str, Icon); 7] = [
        (Self::Look, "Look", dots::BRUSH),
        (Self::Search, "Search", dots::SEARCH),
        (Self::Protection, "Protection", dots::SHIELD),
        (Self::Passphrase, "Passphrase", dots::KEY),
        (Self::Updates, "Updates", dots::ARRIVE),
        (Self::Shortcuts, "Shortcuts", dots::KEYBOARD),
        (Self::About, "About", dots::WREN),
    ];
}

/// What the person wants after they saw the settings.
pub enum Wish {
    Stay,
    Leave,
    ReadNews,
    /// Close the window and open the new version.
    Update,
}

#[derive(Default)]
pub struct Settings {
    subject: Subject,
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    /// What came of the last button.
    answer: &'static str,
}

impl Settings {
    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &mut Memory,
        scenery: &mut Scenery,
        updates: &Updates,
    ) -> Wish {
        let mut wish = Wish::Stay;
        let room = root.available_width() - 2.0 * EDGE;
        let is_wide = room >= LIST + GAP + PAGE * 0.7;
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
                    });
                });
            });
            if !is_wide {
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.allocate_ui(vec2(width, 0.0), |ui| {
                        ui.horizontal_wrapped(|ui| self.subjects(ui, false));
                    });
                });
            }
        });
        let is_typing = root.memory(|memory| memory.focused().is_some());
        if !is_typing && root.input(|input| input.key_pressed(Key::Escape)) {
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
                            self.subjects(ui, true);
                        });
                    });
                });
            });
        }
        CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
            // Every page begins at its top.
            let area = ScrollArea::vertical().id_salt(self.subject as u8).auto_shrink(false);
            area.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(if is_wide { 6.0 } else { side });
                    ui.vertical(|ui| {
                        ui.set_max_width(if is_wide { width - LIST - GAP } else { width });
                        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                        ui.add_space(6.0);
                        match self.page(ui, memory, scenery, updates) {
                            Wish::Stay => {}
                            other => wish = other,
                        }
                        ui.add_space(EDGE);
                    });
                });
            });
        });
        if !matches!(wish, Wish::Stay) {
            self.forget(root);
        }
        wish
    }

    /// The subjects, below each other or next to each other.
    fn subjects(&mut self, ui: &mut Ui, is_list: bool) {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (subject, name, icon) in Subject::ALL {
            let is_front = subject == self.subject;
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
                self.forget(ui);
                self.subject = subject;
            }
        }
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        memory: &mut Memory,
        scenery: &mut Scenery,
        updates: &Updates,
    ) -> Wish {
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
            }
            Subject::Search => search(ui, memory),
            Subject::Protection => protection(ui, memory),
            Subject::Passphrase => self.passphrase(ui, memory),
            Subject::Updates => return show_updates(ui, memory, updates),
            Subject::Shortcuts => shortcuts(ui),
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
        Wish::Stay
    }

    fn passphrase(&mut self, ui: &mut Ui, memory: &mut Memory) {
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
        *self = Self { subject: self.subject, ..Self::default() };
    }
}

fn search(ui: &mut Ui, memory: &mut Memory) {
    ui.label(
        "What you type goes to this search engine once you press Enter, and not before. So there \
         are no suggestions while you type.",
    );
    ui.add_space(4.0);
    for search in Search::ALL {
        let meaning = match search {
            Search::DuckDuckGo => "Its small page without scripts. It opens the fastest.",
            Search::Brave => "Finds pages with an index of its own.",
            Search::Mojeek => "A small British engine with an index of its own.",
            Search::Startpage => "Asks bigger engines for you, and doesn't tell them who you are.",
        };
        if option(ui, search == memory.contents().search, search.name(), meaning) {
            memory.set_search(search);
        }
    }
}

fn protection(ui: &mut Ui, memory: &mut Memory) {
    for (preset, name, meaning) in [
        (
            Preset::Standard,
            "Standard",
            "Blocks ads and trackers, keeps websites apart, and forgets them when it closes. \
             Faster scripts are on for the site in the tab, and you can turn them off per site.",
        ),
        (
            Preset::Strict,
            "Strict",
            "Also keeps faster scripts off on every site, and rounds the size of the page, so \
             that your window says less about you. Pages get a margin, and open ones that use \
             faster scripts load again.",
        ),
    ] {
        if option(ui, preset == memory.contents().preset, name, meaning) {
            memory.set_preset(preset);
        }
    }

    ui.add_space(8.0);
    ui.label(look::heading("Faster scripts"));
    let sites = memory.contents().slow_sites().to_vec();
    ui.label(match (memory.contents().preset, sites.is_empty()) {
        (Preset::Strict, _) => "They are off everywhere, because the protection is strict.",
        (Preset::Standard, true) => {
            "They are on for the site in each tab, and off for sites embedded inside it. The \
             lightning bolt next to the address turns them off for a site you don't trust."
        }
        (Preset::Standard, false) => "They are turned off for these sites:",
    });
    for site in sites {
        ui.horizontal(|ui| {
            ui.label(&site);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = ui.button("Turn on and reload");
                let name = format!("Turn on and reload {site}");
                button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
                if button.clicked() {
                    memory.set_fast_scripts(&site, true);
                }
            });
        });
    }
}

fn show_updates(ui: &mut Ui, memory: &mut Memory, updates: &Updates) -> Wish {
    let mut wish = Wish::Stay;
    let allowed = memory.contents().updates;
    ui.label(look::heading(format!("This is Hedgewren {VERSION}")));
    ui.label(state(updates, allowed));
    ui.horizontal_wrapped(|ui| {
        if updates.ready().is_some() {
            if ui.button("Update now").clicked() {
                wish = Wish::Update;
            }
        } else if updates.is_possible() && allowed {
            ui.add_enabled_ui(!updates.is_checking(), |ui| {
                if ui.button("Look now").clicked() {
                    updates.check_now();
                }
            });
        }
        if ui.button("Read what's new").clicked() {
            wish = Wish::ReadNews;
        }
    });
    if updates.is_possible() {
        ui.add_space(8.0);
        let mut allows = allowed;
        if check(ui, &mut allows, "Look for a new version once a day") {
            memory.set_updates(allows);
        }
        ui.label(
            "Hedgewren asks GitHub, where its versions are kept. GitHub sees your internet \
             address, and the question says nothing else about you. Updates close security holes \
             that others know about, so leave this on unless you update by hand.",
        );
    }
    wish
}

/// How it stands with the next version.
fn state(updates: &Updates, allowed: bool) -> String {
    if let Some(update) = updates.ready() {
        format!(
            "Hedgewren {} is ready. It is installed when you close the window. If you update now, \
             the window closes with all tabs, and the new version opens.",
            update.version
        )
    } else if !updates.is_possible() {
        "This copy doesn't update itself. Look for a new version now and then, because updates \
         close security holes: github.com/adi2322222222/cadence-browser/releases"
            .to_owned()
    } else if !allowed {
        "Hedgewren doesn't look for new versions, because you turned that off.".to_owned()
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

fn shortcuts(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 5.0;
    for (names, what) in SHORTCUTS {
        ui.horizontal(|ui| {
            let size = vec2(150.0, 24.0);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(150.0);
                parts::keys(ui, names);
            });
            ui.label(*what);
        });
    }
}

fn about(ui: &mut Ui) {
    ui.label(look::heading(format!("Hedgewren {VERSION}")));
    ui.label(
        "It forgets when it closes. History, cookies and site data are deleted, and only your \
         spaces, bookmarks and settings stay.",
    );
    ui.label(
        "This is an early version. It can't stop every harmful page from breaking out yet, so \
         don't use it for banking or important accounts.",
    );
    ui.add_space(8.0);
    ui.label(look::heading("Thanks to"));
    ui.label("Servo, the engine that shows the pages.");
    ui.label(
        "The EasyList authors (easylist.to), whose EasyList and EasyPrivacy block ads and \
         trackers. Used under CC BY-SA 3.0.",
    );
    ui.label(
        "The Braille Institute for the letters of all texts, and the Redaction Project for the \
         letters of the titles.",
    );
}
