//! What a tab without a page shows: the start page and the settings. The browser draws both
//! itself, so they load nothing.

use egui::text_edit::TextEditState;
use egui::{
    Align, Button, CentralPanel, FontId, Frame, Id, Key, Layout, Margin, Panel, RichText,
    ScrollArea, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};
use hedgewren_core::Search;
use hedgewren_vault::Error;
use zeroize::Zeroizing;

use crate::chrome::{Action, AddressField, Sources};
use crate::look::{self, FADED, INK, MINT, PAPER};
use crate::memory::{Memory, Preset};
use crate::picture::{self, Gallery};
use crate::tab::RequestLog;
use crate::updates::{Updates, VERSION};

const WIDTH: f32 = 620.0;
/// How wide the address is.
const FIELD_WIDTH: f32 = 560.0;
/// Below this height, nobody can see what a picture shows.
const SMALLEST_PICTURE: f32 = 140.0;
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
    gallery: Gallery,
    /// Where the picture ends, if there is room for one.
    picture_bottom: Option<f32>,
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    /// What came of the last button.
    answer: &'static str,
}

impl StartPage {
    pub fn show_settings(&mut self, settings: bool) {
        let gallery = std::mem::take(&mut self.gallery);
        *self = Self { settings, gallery, ..Self::default() };
    }

    /// Called when the window shows something else.
    pub fn put_away(&mut self) {
        self.gallery.put_away();
        self.picture_bottom = None;
    }

    pub fn has_picture(&self) -> bool {
        self.picture_bottom.is_some()
    }

    /// Draws the picture behind everything else that `show` puts there.
    pub fn show_picture(&mut self, root: &Ui, memory: &Memory) {
        let area = root.available_rect_before_wrap();
        root.painter().rect_filled(area, 0.0, MINT);
        let below = if memory.is_open() { 200.0 } else { 440.0 };
        let height = (area.height() * 0.74).min(area.height() - below);
        if self.shows_settings(memory) || height < SMALLEST_PICTURE {
            self.put_away();
            return;
        }
        self.gallery.show(root.painter(), area.with_max_y(area.min.y + height));
        self.picture_bottom = Some(area.min.y + height);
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
            self.bottom(root);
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

    /// A picture, and below it the name, the address, and at most one line about what was blocked.
    fn start(
        &mut self,
        ui: &mut Ui,
        session: &RequestLog,
        memory: &mut Memory,
        address: &mut AddressField,
        actions: &mut Vec<Action>,
    ) {
        let above = match self.picture_bottom {
            Some(bottom) => bottom - ui.cursor().min.y - 14.0,
            None => ui.available_height() * 0.2,
        };
        ui.add_space(above.max(12.0));
        let width = FIELD_WIDTH.min(ui.available_width() - 48.0);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let name = RichText::new("Hedgewren").font(FontId::new(34.0, look::strong()));
                ui.label(name.color(INK));
                ui.add_space(8.0);
                address.show(ui, None, memory.contents().search, actions);
                if let Some(blocked) = blocked(session) {
                    ui.label(RichText::new(blocked).color(FADED));
                }
                if let Some(problem) = memory.problem().filter(|_| memory.is_open()) {
                    ui.label(not_saved(problem));
                }
                if !memory.is_open() {
                    ui.add_space(20.0);
                    let layout = Layout::top_down(Align::Min);
                    ui.with_layout(layout, |ui| self.closed(ui, memory));
                }
            });
        });
    }

    /// What the picture shows, and a warning that stays until someone outside has checked the
    /// browser.
    fn bottom(&mut self, root: &mut Ui) {
        let frame = Frame::new().fill(MINT).inner_margin(Margin::symmetric(16, 10));
        let panel = Panel::bottom("bottom").frame(frame).show_separator_line(false);
        panel.resizable(false).show(root, |ui| {
            let warning = "Early version. Don't use it for banking or important accounts yet.";
            let warning = RichText::new(warning).small().color(FADED);
            if !self.has_picture() {
                ui.label(warning);
            } else if ui.available_width() < WIDTH {
                ui.vertical_centered(|ui| {
                    ui.label(warning);
                    self.caption(ui);
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(warning);
                    let layout = Layout::right_to_left(Align::Center);
                    ui.with_layout(layout, |ui| self.caption(ui));
                });
            }
        });
    }

    /// Says what the picture shows, and changes it.
    fn caption(&mut self, ui: &mut Ui) {
        let name = self.gallery.name();
        let text = RichText::new(name).small().color(FADED);
        let button = ui.add(Button::new(text).frame_when_inactive(false));
        let label = format!("{name}. Show another picture");
        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        let credit = format!("Photo by {}. Click for another picture.", self.gallery.author());
        if button.on_hover_text(credit).clicked() {
            self.gallery.next();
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
                ui.label(RichText::new(self.answer).color(INK));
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
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, FADED);
        ui.label(RichText::new("Settings").heading().color(INK));
        ui.add_space(18.0);
        ui.label(RichText::new("Search with").family(look::strong()).color(INK));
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
        ui.label(RichText::new("Protection").family(look::strong()).color(INK));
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
        ui.label(RichText::new("Updates").family(look::strong()).color(INK));
        show_updates(ui, memory, updates);

        ui.add_space(18.0);
        ui.label(RichText::new("Passphrase").family(look::strong()).color(INK));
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
        ui.label(RichText::new(self.answer).color(INK));
        // The text above says already what happens without protection.
        if let Some(problem) = memory.problem().filter(|why| !matches!(why, Error::Unprotected)) {
            ui.label(not_saved(problem));
        }

        ui.add_space(18.0);
        ui.label(RichText::new("About").family(look::strong()).color(INK));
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
        ui.label(format!(
            "The pictures on the start page were redrawn from photos on Flickr, used under CC BY 2.0 \
             (creativecommons.org/licenses/by/2.0): {}.",
            picture::credits(),
        ));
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
                ui.label(RichText::new(&site).color(INK));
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
        ui.label("This copy can't update itself, because no setup program installed it.");
        return;
    }
    let mut allowed = memory.contents().updates;
    ui.checkbox(&mut allowed, "Look for a new version once a day");
    if allowed != memory.contents().updates {
        memory.set_updates(allowed);
    }
    ui.label(
        "Hedgewren asks GitHub, where its versions are kept. GitHub sees your internet address, and \
         the question says nothing else about you. Updates close security holes that others know \
         about, so leave this on unless you update by hand.",
    );
    let news = if let Some(update) = updates.ready() {
        format!("Hedgewren {} is ready. It is installed when you close the window.", update.version)
    } else if let Some(problem) = updates.problem() {
        format!("The last check didn't work. {problem}")
    } else {
        return;
    };
    ui.label(RichText::new(news).color(INK));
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
        let border = Stroke::new(1.0, FADED);
        let frame = Frame::new().fill(PAPER).stroke(border).corner_radius(5);
        let frame = frame.inner_margin(Margin::symmetric(10, 6));
        let field = TextEdit::singleline(text)
            .id(Id::new(name))
            .password(true)
            .text_color(INK)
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
