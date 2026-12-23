//! What a tab without a page shows: the start page with the bookmarks, and the settings. The
//! browser draws both itself, so they load nothing.

use std::time::SystemTime;

use egui::text_edit::TextEditState;
use egui::{
    Align, CentralPanel, Color32, FontId, Frame, Id, Key, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{Search, site};
use hedgewren_vault::Error;
use zeroize::Zeroizing;

use crate::chrome::{Action, Sources, focus_ring, ticks};
use crate::look::{self, CHALK, DEEP, INK, LIFTED, MIST};
use crate::memory::{Bookmark, Memory, Preset};
use crate::tab::RequestLog;
use crate::updates::{Updates, VERSION};

const WIDTH: f32 = 620.0;
const ROW: f32 = 36.0;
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
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    /// What came of the last button.
    answer: &'static str,
}

impl StartPage {
    pub fn show_settings(&mut self, settings: bool) {
        *self = Self { settings, ..Self::default() };
    }

    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &mut Memory,
        sources: &Sources,
        actions: &mut Vec<Action>,
    ) {
        CentralPanel::default().frame(Frame::new().fill(DEEP)).show(root, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if self.settings && memory.is_open() {
                    ui.add_space(48.0);
                    column(ui, |ui| self.settings(ui, memory, sources.updates));
                } else {
                    self.start(ui, sources.session, memory, actions);
                }
                ui.add_space(24.0);
            });
        });
    }

    fn start(
        &mut self,
        ui: &mut Ui,
        session: &RequestLog,
        memory: &mut Memory,
        actions: &mut Vec<Action>,
    ) {
        let height = ui.ctx().content_rect().height();
        let few = memory.contents().bookmarks.len() < 4;
        ui.add_space((height * if few { 0.2 } else { 0.06 }).max(24.0));
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
        ticks(ui.painter(), row, session.latest(), 7.0);
        ui.add_space(28.0);

        column(ui, |ui| {
            ui.label(RichText::new(summary(session)).heading().color(CHALK));
            ui.add_space(14.0);
            if memory.is_open() {
                for bookmark in memory.contents().bookmarks.clone() {
                    show_bookmark(ui, &bookmark, memory, actions);
                }
                if let Some(problem) = memory.problem() {
                    ui.label(not_saved(problem));
                }
            } else {
                self.closed(ui, memory);
            }
            ui.add_space(14.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(
                "Hedgewren forgets when it closes. History, cookies and site data are deleted, and \
                 only your bookmarks and settings stay.",
            );
            ui.label(
                "This is an early version. It can't stop every harmful page from breaking out yet, \
                 so don't use it for banking or important accounts.",
            );
            if memory.is_open() {
                ui.add_space(4.0);
                if ui.button("Settings").clicked() {
                    self.show_settings(true);
                }
            }
            ui.add_space(18.0);
            let credit = "Blocks ads and trackers with EasyList and EasyPrivacy by the EasyList \
                          authors (easylist.to), used under CC BY-SA 3.0.";
            ui.label(RichText::new(credit).small().color(MIST));
        });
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
                ui.label(RichText::new(self.answer).color(CHALK));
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
        ui.label(RichText::new("Settings").heading().color(CHALK));
        ui.add_space(18.0);
        ui.label(RichText::new("Search with").family(look::strong()).color(CHALK));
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
        ui.label(RichText::new("Protection").family(look::strong()).color(CHALK));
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
        ui.label(RichText::new("Updates").family(look::strong()).color(CHALK));
        show_updates(ui, memory, updates);

        ui.add_space(18.0);
        ui.label(RichText::new("Passphrase").family(look::strong()).color(CHALK));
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
        ui.label(RichText::new(self.answer).color(CHALK));
        // The text above says already what happens without protection.
        if let Some(problem) = memory.problem().filter(|why| !matches!(why, Error::Unprotected)) {
            ui.label(not_saved(problem));
        }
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
                ui.label(RichText::new(&site).color(CHALK));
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
        *self = Self { settings: self.settings, ..Self::default() };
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
    ui.checkbox(&mut allowed, "Look for a new version once a day");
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
    ui.label(RichText::new(news).color(CHALK));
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
        let field = TextEdit::singleline(text)
            .id(Id::new(name))
            .password(true)
            .text_color(INK)
            .margin(vec2(10.0, 6.0))
            .desired_width(300.0);
        let response = ui.add(field).labelled_by(label.inner.id);
        response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
    })
    .inner
}

fn show_bookmark(ui: &mut Ui, bookmark: &Bookmark, memory: &mut Memory, actions: &mut Vec<Action>) {
    let name = if bookmark.name.is_empty() { bookmark.address.as_str() } else { &bookmark.name };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, name));
    let center = pos2(rect.right() - 18.0, rect.center().y);
    let remove_rect = egui::Rect::from_center_size(center, vec2(24.0, 24.0));
    let remove = ui.interact(remove_rect, response.id.with("remove"), Sense::click());
    remove.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Remove {name} from bookmarks"))
    });

    let active = response.hovered() || remove.hovered() || remove.has_focus();
    if active {
        ui.painter().rect_filled(rect, 5.0, LIFTED);
        let color = if remove.hovered() || remove.has_focus() { CHALK } else { MIST };
        for side in [-1.0, 1.0] {
            let corner = vec2(4.0, 4.0 * side);
            ui.painter().line_segment([center - corner, center + corner], Stroke::new(1.4, color));
        }
    }
    focus_ring(ui, &response, rect);
    focus_ring(ui, &remove, remove_rect);

    let site = site(&bookmark.address).unwrap_or_default();
    let quiet = Color32::PLACEHOLDER;
    let site = ui.painter().layout_no_wrap(site.to_owned(), FontId::proportional(13.5), quiet);
    let room = rect.width() - 24.0 - 40.0 - site.size().x - 12.0;
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::new(14.5, look::strong()),
        CHALK,
    );
    job.wrap.max_width = room.max(80.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let title = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let left = rect.left() + 12.0;
    let after = left + title.size().x + 12.0;
    let place = |height: f32| rect.center().y - height / 2.0;
    ui.painter().galley(pos2(left, place(title.size().y)), title, CHALK);
    ui.painter().galley(pos2(after, place(site.size().y)), site, MIST);

    if remove.clicked() {
        memory.toggle_bookmark("", &bookmark.address);
    } else if response.on_hover_text(bookmark.address.as_str()).clicked() {
        actions.push(Action::Open(bookmark.address.clone()));
    }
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

fn summary(session: &RequestLog) -> String {
    match (session.total, session.blocked) {
        (0, _) => "No website has heard from you yet.".to_owned(),
        (_, 0) => "No ads or trackers so far.".to_owned(),
        (total, 1) => format!("1 of {total} requests was for an ad or a tracker. It was blocked."),
        (total, blocked) => {
            format!("{blocked} of {total} requests were for ads or trackers. All were blocked.")
        }
    }
}
