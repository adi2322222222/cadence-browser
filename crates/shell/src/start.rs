//! What a tab without a page shows: the start page and the settings. The browser draws both
//! itself, so they load nothing.

use std::time::Duration;

use std::time::SystemTime;

use egui::text_edit::TextEditState;
use egui::{
    Align, CentralPanel, Context, FontId, Frame, Id, Key, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::Search;
use hedgewren_vault::Error;
use zeroize::Zeroizing;

use crate::chrome::{Action, AddressField, Sources, focus_ring};
use crate::customise::{self, check};
use crate::dots::{self, Icon};
use crate::look::{self, faded, ground, ink, paper, shade};
use crate::memory::{Light, Look, Memory, Preset, Title};
use crate::scenery::{SCENES, Scenery};
use crate::tab::RequestLog;
use crate::updates::{Updates, VERSION};

const WIDTH: f32 = 620.0;
/// How wide the address is.
const FIELD_WIDTH: f32 = 560.0;
/// Short passphrases can be guessed by trying them all.
const SHORTEST_PASSPHRASE: usize = 12;

const PROTECTION: &str = if cfg!(windows) {
    "Your bookmarks and settings are in an encrypted file that only your Windows account can open. \
     A passphrase also keeps them from other people who use your account."
} else {
    "Your bookmarks and settings are kept in an encrypted file, but only if you set a passphrase. \
     Without one, Hedgewren forgets them when it closes."
};

#[derive(Default)]
pub struct StartPage {
    /// Whether it shows the settings.
    settings: bool,
    /// Whether the choices for the look of the window are open.
    customises: bool,
    /// Whether the lower edge has two rows, because the window is narrow.
    has_two_rows: bool,
    scenery: Scenery,
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    /// What came of the last button.
    answer: &'static str,
}

impl StartPage {
    pub fn show_settings(&mut self, settings: bool) {
        let scenery = std::mem::take(&mut self.scenery);
        *self = Self { settings, scenery, ..Self::default() };
    }

    pub fn set_colours(&self, ctx: &Context, look: &Look, is_dark: bool) {
        let is_night = match look.light {
            Light::Day => false,
            Light::Night => true,
            Light::Computer => is_dark,
        };
        look::set(ctx, self.scenery.inks(look), is_night);
    }

    /// Called when the window shows something else.
    pub fn put_away(&mut self) {
        self.scenery.put_away();
    }

    pub fn has_scene(&self) -> bool {
        self.scenery.title().is_some()
    }

    /// Draws the scenery behind everything else that `show` puts there.
    pub fn show_scene(&mut self, root: &Ui, memory: &Memory) {
        let area = root.available_rect_before_wrap();
        let look = &memory.contents().look;
        match self.scenery.scene(look).filter(|_| !self.shows_settings(memory)) {
            Some(scene) => {
                self.scenery.show(root.painter(), area, scene, look::colours());
                // The colour of what is next to the picture runs out into it.
                let window = root.ctx().content_rect();
                if area.left() > window.left() {
                    dots::edge(root.painter(), area, true, ground());
                }
                if area.right() < window.right() {
                    dots::edge(root.painter(), area, false, ground());
                }
            }
            None => {
                self.put_away();
                root.painter().rect_filled(area, 0.0, ground());
            }
        }
    }

    /// Shows the choices for the look of the window next to the start page.
    pub fn customise(&mut self, root: &mut Ui, memory: &mut Memory) {
        // While the file is locked, nothing can be kept.
        self.customises &= memory.is_open() && !self.settings;
        if self.customises {
            self.customises = customise::show(root, memory, &mut self.scenery);
        } else {
            self.scenery.put_small_away();
        }
    }

    fn shows_settings(&self, memory: &Memory) -> bool {
        self.settings && memory.is_open()
    }

    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &mut Memory,
        sources: &Sources,
        address: &mut AddressField,
        actions: &mut Vec<Action>,
    ) {
        let shows_settings = self.shows_settings(memory);
        if !shows_settings {
            self.bottom(root, memory);
        }
        CentralPanel::default().frame(Frame::new()).show(root, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if shows_settings {
                    ui.add_space(24.0);
                    column(ui, |ui| self.settings(ui, memory, sources.updates));
                    ui.add_space(24.0);
                } else {
                    self.start(ui, sources.session, memory, address, actions);
                }
            });
        });
    }

    /// The name, the address, and at most one line about what was blocked.
    fn start(
        &mut self,
        ui: &mut Ui,
        session: &RequestLog,
        memory: &mut Memory,
        address: &mut AddressField,
        actions: &mut Vec<Action>,
    ) {
        // The upper part of every scene is calm.
        ui.add_space((ui.available_height() * 0.03).max(4.0));
        let width = FIELD_WIDTH.min(ui.available_width() - 48.0);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let title = match memory.contents().look.title {
                    Title::Name => Some("Hedgewren".to_owned()),
                    Title::Time => Some(time(ui)),
                    Title::Nothing => None,
                };
                if let Some(title) = title {
                    let color = self.scenery.title().unwrap_or(ink());
                    ui.label(look::title(title, 2.0).color(color));
                    ui.add_space(4.0);
                }
                address.show(ui, None, memory.contents().search, actions);
                if let Some(blocked) = blocked(session) {
                    note(ui, |ui| ui.label(RichText::new(blocked).small().color(ink())));
                }
                if let Some(problem) = memory.problem().filter(|_| memory.is_open()) {
                    note(ui, |ui| ui.label(RichText::new(not_saved(problem)).small().color(ink())));
                }
                if !memory.is_open() {
                    ui.add_space(6.0);
                    let frame = Frame::new().fill(ground()).corner_radius(12).inner_margin(18);
                    frame.show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let layout = Layout::top_down(Align::Min);
                        ui.with_layout(layout, |ui| self.closed(ui, memory));
                    });
                }
            });
        });
    }

    /// A warning that stays until someone outside has checked the browser, and what can be changed.
    fn bottom(&mut self, root: &mut Ui, memory: &mut Memory) {
        let frame = Frame::new().inner_margin(Margin::symmetric(14, 12));
        let panel = Panel::bottom("bottom").frame(frame).show_separator_line(false);
        panel.resizable(false).show(root, |ui| {
            let warning = "Early version. Don't use it for banking or important accounts yet.";
            let warning = RichText::new(warning).small().color(ink());
            let has_two_rows = ui.available_width() < WIDTH;
            if std::mem::replace(&mut self.has_two_rows, has_two_rows) != has_two_rows {
                // The panel only knows how high it has to be after it was drawn once.
                ui.ctx().request_discard("the lower edge has another height");
            }
            if has_two_rows {
                ui.vertical_centered(|ui| note(ui, |ui| ui.label(warning)));
                ui.horizontal(|ui| {
                    let layout = Layout::right_to_left(Align::Center);
                    ui.with_layout(layout, |ui| self.choices(ui, memory));
                });
            } else {
                ui.horizontal(|ui| {
                    note(ui, |ui| ui.label(warning));
                    let layout = Layout::right_to_left(Align::Center);
                    ui.with_layout(layout, |ui| self.choices(ui, memory));
                });
            }
        });
    }

    /// Opens the choices for the look, and says what the scene shows.
    fn choices(&mut self, ui: &mut Ui, memory: &mut Memory) {
        if !self.customises
            && memory.is_open()
            && chip(ui, "Customise", "Choose the picture and the colours", dots::BRUSH, 22.0)
        {
            self.customises = true;
        }
        let look = &memory.contents().look;
        if let Some(scene) = self.scenery.scene(look) {
            let help = "Show another picture";
            if chip(ui, SCENES[scene].name, help, dots::SMALL_RIGHT, 10.0) {
                let look = self.scenery.next(look);
                if look != memory.contents().look {
                    memory.set_look(look);
                }
                ui.ctx().request_repaint();
            }
        }
    }

    /// Shown in place of the bookmarks when their file can't be opened.
    fn closed(&mut self, ui: &mut Ui, memory: &mut Memory) {
        let text = match memory.problem() {
            None | Some(Error::Locked | Error::Unprotected) => {
                ui.label("Your bookmarks and settings are locked. What is the passphrase?");
                let enter = field(ui, "Passphrase", &mut self.current);
                ui.add_space(2.0);
                if ui.button("Unlock").clicked() || enter {
                    memory.unlock(&self.current);
                    self.forget(ui);
                    self.answer = if memory.is_open() { "" } else { "That isn't the passphrase." };
                }
                if self.answer.is_empty() {
                    return;
                }
                ui.label(RichText::new(self.answer).color(ink()));
                "If you forgot it, nobody can open the file. You can begin with a new one, and the \
                 locked file stays next to it."
                    .to_owned()
            }
            Some(Error::Damaged) => "The file with your bookmarks and settings is damaged, so \
                                     Hedgewren doesn't use it. You can begin with a new one, and the \
                                     damaged file stays next to it."
                .to_owned(),
            Some(Error::OtherAccount) => {
                "Windows doesn't open the file with your bookmarks and settings. That happens \
                 when another account made it, or when someone reset your Windows password. You \
                 can begin with a new one, and this file stays next to it."
                    .to_owned()
            }
            Some(Error::File(error)) => {
                format!("Hedgewren can't read the file with your bookmarks and settings: {error}")
            }
        };
        ui.label(text);
        if ui.button("Begin with a new file").clicked() {
            memory.start_over();
        }
    }

    fn settings(&mut self, ui: &mut Ui, memory: &mut Memory, updates: &Updates) {
        // Without a line around them, choices that aren't selected are hard to see.
        let choice = &mut ui.visuals_mut().widgets.inactive;
        choice.bg_stroke = Stroke::new(2.0, faded());
        choice.bg_fill = paper();
        ui.label(look::title("Settings", 1.0).color(ink()));
        ui.add_space(14.0);
        ui.label(look::heading("Look"));
        ui.label(
            "Choose the picture of the start page, the colours of the window, and day or night.",
        );
        ui.add_space(2.0);
        if ui.button("Customise").clicked() {
            self.forget(ui);
            self.show_settings(false);
            self.customises = true;
            return;
        }

        ui.add_space(18.0);
        ui.label(look::heading("Search with"));
        let mut search = memory.contents().search;
        ui.horizontal_wrapped(|ui| {
            for choice in Search::ALL {
                ui.radio_value(&mut search, choice, choice.name());
                ui.add_space(10.0);
            }
        });
        if search != memory.contents().search {
            memory.set_search(search);
        }

        ui.add_space(18.0);
        ui.label(look::heading("Protection"));
        let mut preset = memory.contents().preset;
        ui.radio_value(&mut preset, Preset::Standard, "Standard");
        ui.label(
            "Blocks ads and trackers, keeps websites apart and forgets them when it closes. You \
             can turn on faster scripts for a site you trust, with the lightning bolt.",
        );
        ui.radio_value(&mut preset, Preset::Strict, "Strict");
        ui.label(
            "Also keeps faster scripts off on every site, and rounds the size of the page, so \
             that the size of your window says less about you. Pages get a margin, and open ones \
             that use faster scripts load again.",
        );
        if preset != memory.contents().preset {
            memory.set_preset(preset);
        }
        self.fast_sites(ui, memory);

        ui.add_space(18.0);
        ui.label(look::heading("Updates"));
        show_updates(ui, memory, updates);

        ui.add_space(18.0);
        ui.label(look::heading("Passphrase"));
        ui.label(PROTECTION);
        ui.label(
            "It can't keep them from a harmful program on this computer. If you forget the \
             passphrase, nobody can bring them back.",
        );
        ui.add_space(6.0);
        let has_passphrase = memory.has_passphrase();
        if has_passphrase {
            field(ui, "Current passphrase", &mut self.current);
        }
        let name = if has_passphrase { "New passphrase" } else { "Passphrase" };
        field(ui, name, &mut self.new);
        let enter = field(ui, "The same again", &mut self.again);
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
        ui.label(RichText::new(self.answer).color(ink()));
        // The text above says already what happens without protection.
        if let Some(problem) = memory.problem().filter(|why| !matches!(why, Error::Unprotected)) {
            ui.label(not_saved(problem));
        }

        ui.add_space(18.0);
        ui.label(look::heading("About"));
        ui.label(
            "Hedgewren forgets when it closes. History, cookies and site data are deleted, and \
             only your spaces, bookmarks and settings stay.",
        );
        ui.label(
            "This is an early version. It can't stop every harmful page from breaking out yet, so \
             don't use it for banking or important accounts.",
        );
        ui.label(
            "It blocks ads and trackers with EasyList and EasyPrivacy by the EasyList authors \
             (easylist.to), used under CC BY-SA 3.0.",
        );
        ui.add_space(18.0);
        if ui.button("Done").clicked() {
            self.forget(ui);
            self.show_settings(false);
        }
    }

    /// Where faster scripts are on.
    fn fast_sites(&self, ui: &mut Ui, memory: &mut Memory) {
        let sites = memory.contents().fast_sites().to_vec();
        if sites.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.label("Faster scripts are on for these sites:");
        for site in sites {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&site).color(ink()));
                let button = ui.button("Turn off and reload");
                let name = format!("Turn off and reload {site}");
                button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
                if button.clicked() {
                    memory.set_fast_scripts(&site, false);
                }
            });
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

    /// Wipes what was typed. egui keeps its own copies, to undo typing.
    fn forget(&mut self, ui: &Ui) {
        for name in ["Passphrase", "Current passphrase", "New passphrase", "The same again"] {
            ui.data_mut(|data| data.remove::<TextEditState>(Id::new(name)));
        }
        self.show_settings(self.settings);
    }
}

fn show_updates(ui: &mut Ui, memory: &mut Memory, updates: &Updates) {
    ui.label(format!("This is Hedgewren {VERSION}."));
    if !updates.is_possible() {
        ui.label(
            "This copy doesn't update itself. Look for a new version now and then, because updates \
             close security holes: github.com/adi2322222222/cadence-browser/releases",
        );
        return;
    }
    let mut allowed = memory.contents().updates;
    check(ui, &mut allowed, "Look for a new version once a day");
    if allowed != memory.contents().updates {
        memory.set_updates(allowed);
    }
    ui.label(
        "Hedgewren asks GitHub, where its versions are kept. GitHub sees your internet address, and \
         the question says nothing else about you. Updates close security holes that others know \
         about, so leave this on unless you update by hand.",
    );
    if allowed && updates.ready().is_none() {
        ui.add_enabled_ui(!updates.is_checking(), |ui| {
            if ui.button("Look now").clicked() {
                updates.check_now();
            }
        });
    }
    let news = if let Some(update) = updates.ready() {
        format!("Hedgewren {} is ready. It is installed when you close the window.", update.version)
    } else if updates.is_checking() {
        "Looking for a new version.".to_owned()
    } else if let Some(problem) = updates.problem() {
        format!("The last check didn't work. {problem}")
    } else if let Some(last) = updates.last_check() {
        format!("You have the newest version. Hedgewren looked {}.", ago(last))
    } else {
        return;
    };
    ui.label(RichText::new(news).color(ink()));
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

fn column(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let side = ((ui.available_width() - WIDTH) / 2.0).clamp(24.0, 160.0);
    ui.horizontal(|ui| {
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.set_max_width(WIDTH.min(ui.available_width() - 24.0));
            contents(ui);
        });
    });
}

/// A small text on the scenery. Without something behind it, the dots would make it hard to read.
fn note(ui: &mut Ui, text: impl FnOnce(&mut Ui) -> egui::Response) {
    let frame = Frame::new().fill(ground()).corner_radius(4);
    frame.inner_margin(Margin::symmetric(10, 6)).show(ui, text);
}

/// A small button on the scenery, with an icon that is `room` wide behind its name. Returns whether
/// someone clicked it.
fn chip(ui: &mut Ui, name: &str, help: &str, icon: Icon, room: f32) -> bool {
    let font = FontId::proportional(12.5);
    let text = ui.painter().layout_no_wrap(name.to_owned(), font, ink());
    let size = text.size() + vec2(20.0 + room, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name}. {help}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let fill = if response.hovered() { shade() } else { ground() };
    ui.painter().rect_filled(rect, 4.0, fill);
    focus_ring(ui, &response, rect);
    ui.painter().galley(rect.min + vec2(10.0, 6.0), text, ink());
    let center = pos2(rect.right() - 6.0 - room / 2.0, rect.center().y);
    dots::draw(ui.painter(), center, ink(), icon);
    response.on_hover_text(help).clicked()
}

/// The time of day. The window is drawn again when it changes, and not before.
fn time(ui: &Ui) -> String {
    let now = jiff::ZonedDateTime::now();
    let left = 60 - now.second().unsigned_abs().min(59);
    ui.ctx().request_repaint_after(Duration::from_secs(left.into()));
    now.strftime("%H:%M").to_string()
}

/// A field for a passphrase, with its name in front. Returns whether someone pressed Enter in it.
fn field(ui: &mut Ui, name: &str, text: &mut String) -> bool {
    ui.horizontal(|ui| {
        let label = ui.allocate_ui_with_layout(
            vec2(150.0, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(150.0);
                ui.label(name)
            },
        );
        let border = Stroke::new(2.0, faded());
        let frame = Frame::new().fill(paper()).stroke(border).corner_radius(5);
        let frame = frame.inner_margin(Margin::symmetric(10, 6));
        let field = TextEdit::singleline(text)
            .id(Id::new(name))
            .password(true)
            .text_color(ink())
            .frame(frame)
            .desired_width(300.0);
        let response = ui.add(field).labelled_by(label.inner.id);
        response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
    })
    .inner
}

fn not_saved(problem: &Error) -> String {
    match problem {
        Error::Unprotected => {
            "Hedgewren forgets your bookmarks and settings when it closes, because \
                               nothing protects their file here. Set a passphrase in the settings \
                               to keep them."
                .to_owned()
        }
        problem => format!("Your last change isn't saved. {problem}"),
    }
}

fn blocked(session: &RequestLog) -> Option<String> {
    match session.blocked {
        0 => None,
        1 => Some("1 ad or tracker blocked since you opened Hedgewren".to_owned()),
        count => Some(format!("{count} ads and trackers blocked since you opened Hedgewren")),
    }
}
