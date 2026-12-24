//! The page with everything that someone visited.

use egui::{
    Align, CentralPanel, Frame, Id, Key, Layout, Margin, Panel, Rect, ScrollArea, Sense, Stroke,
    TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::site;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use crate::chrome::Action;
use crate::dots;
use crate::history::{History, Visit};
use crate::keeper::Keeper;
use crate::look::{self, CONTROL, LINE, faded, ink, paper};
use crate::memory::Memory;
use crate::mode::Mode;
use crate::parts::{self, ROW_HEIGHT, deletes, field_menu, focus_ring, icon_button, row, text};
use crate::sidebar::icon;

/// How wide the list is at most. Titles are longer than lines of text.
const PAGE: f32 = 760.0;
const EDGE: f32 = 24.0;
/// Room for the time at the end of a row, and for the cross that comes in its place.
const TIME: f32 = 58.0;
const SEARCH: &str = "Search your history";

pub struct HistoryPage {
    history: History,
    search: String,
    rows: Vec<Row>,
    /// The day on which the rows were made. After midnight, they have other names.
    today: Date,
    /// Whether the person has to confirm that they want to delete everything.
    asks: bool,
    has_asked_for_keyboard: bool,
}

/// All of them have the same height, so that only the ones on the screen have to be drawn.
#[derive(Debug, PartialEq)]
enum Row {
    Day(String),
    /// The number of a visit, and its time.
    Visit(usize, String),
}

impl HistoryPage {
    pub fn new(keeper: &Keeper) -> Self {
        let mut page = Self {
            history: keeper.history(),
            search: String::new(),
            rows: Vec::new(),
            today: Date::default(),
            asks: false,
            has_asked_for_keyboard: false,
        };
        page.find();
        page
    }

    fn find(&mut self) {
        let now = ZonedDateTime::now();
        self.today = now.date();
        self.rows = rows(self.history.visits(), &self.search, now.date(), now.time_zone());
    }

    /// Returns whether the person wants to close it.
    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &Memory,
        keeper: &Keeper,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) -> bool {
        if self.today != ZonedDateTime::now().date() {
            self.find();
        }
        let mut leaves = false;
        let width = (root.available_width() - 2.0 * EDGE).min(PAGE);
        let side = ((root.available_width() - width) / 2.0).max(0.0);
        let edges = Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 10 });
        let top = Panel::top("history title").frame(edges).show_separator_line(false);
        top.resizable(false).show(root, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(side);
                let size = vec2(width, 0.0);
                ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                    ui.horizontal(|ui| {
                        ui.label(look::title("History", 2.0).color(ink()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            leaves = icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked();
                        });
                    });
                    ui.label(how_long(memory));
                    if let Some(problem) = keeper.problem() {
                        ui.label(format!("The last change isn't saved. {problem}"));
                    }
                    if self.history.is_empty() {
                        ui.label("There is nothing here yet.");
                        return;
                    }
                    self.search_field(ui);
                    let question = "This deletes the whole list, and nobody can bring it back.";
                    if deletes(ui, &mut self.asks, "Delete everything", question) {
                        keeper.forget_history();
                        self.history = History::default();
                        self.find();
                    }
                    if self.rows.is_empty() && !self.history.is_empty() {
                        ui.label("No page has these words in its title or address.");
                    }
                });
            });
        });

        CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
            let mut deleted = None;
            let area = ScrollArea::vertical().id_salt("history").auto_shrink(false);
            ui.spacing_mut().item_spacing.y = 2.0;
            area.show_rows(ui, ROW_HEIGHT, self.rows.len(), |ui, range| {
                for row in &self.rows[range] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(side);
                        ui.allocate_ui(vec2(width, ROW_HEIGHT), |ui| match row {
                            Row::Day(name) => {
                                let size = vec2(width, ROW_HEIGHT);
                                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                let font = look::bold(look::body());
                                text(ui, rect.with_min_x(rect.left() + 8.0), name, font, ink());
                            }
                            Row::Visit(index, time) => {
                                let visit = &self.history.visits()[*index];
                                letters.load_for(ui.ctx(), &visit.title);
                                if show_visit(ui, visit, time, actions) {
                                    deleted = Some(visit.address.clone());
                                }
                            }
                        });
                    });
                }
            });
            if let Some(address) = deleted {
                keeper.forget_visit(&address);
                self.history.forget(&address);
                self.find();
                ui.ctx().request_repaint();
            }
        });
        // In the field, this key only leaves the field.
        let is_typing = root.memory(|memory| memory.focused().is_some());
        leaves || !is_typing && root.input(|input| input.key_pressed(Key::Escape))
    }

    fn search_field(&mut self, ui: &mut Ui) {
        let border = Stroke::new(LINE, faded());
        let frame = Frame::new().fill(paper()).stroke(border).corner_radius(CONTROL);
        ui.visuals_mut().weak_text_color = Some(faded());
        let field = TextEdit::singleline(&mut self.search)
            .id(Id::new(SEARCH))
            .hint_text(SEARCH)
            .text_color(ink())
            .frame(frame.inner_margin(Margin::symmetric(10, 7)))
            .desired_width(f32::INFINITY);
        let response = ui.add(field);
        response.widget_info(|| WidgetInfo::text_edit(true, "", &self.search, SEARCH));
        if !std::mem::replace(&mut self.has_asked_for_keyboard, true) {
            response.request_focus();
        }
        if field_menu(ui, &response, &mut self.search, false) || response.changed() {
            self.find();
        }
    }
}

/// When the pages on the list go away.
fn how_long(memory: &Memory) -> &'static str {
    match memory.mode() {
        Mode::Everyday if memory.lasts() => {
            "Pages stay here for 90 days. Settings has a choice that deletes them every time."
        }
        Mode::Everyday => {
            "This list is gone when you close Hedgewren, because nothing protects its file here. \
             Set a passphrase in the settings to keep it."
        }
        Mode::ShortMemory | Mode::CleanSlate => {
            "Hedgewren deletes this list when you close it. You can change that in Settings, under \
             Privacy."
        }
    }
}

/// The visits that have all words of `search`, the latest first, with a heading for each day.
fn rows(visits: &[Visit], search: &str, today: Date, zone: &TimeZone) -> Vec<Row> {
    let search = search.to_lowercase();
    let words: Vec<_> = search.split_whitespace().collect();
    let mut rows = Vec::new();
    let mut day = None;
    for (index, visit) in visits.iter().enumerate().rev() {
        if !words.is_empty() {
            let text = format!("{} {}", visit.title, visit.address).to_lowercase();
            if !words.iter().all(|word| text.contains(word)) {
                continue;
            }
        }
        let time =
            i64::try_from(visit.time).ok().and_then(|time| Timestamp::from_second(time).ok());
        let time = time.unwrap_or_default().to_zoned_datetime(zone.clone());
        let date = time.date();
        if day.replace(date) != Some(date) {
            rows.push(Row::Day(name_of(date, today)));
        }
        rows.push(Row::Visit(index, time.strftime("%H:%M").to_string()));
    }
    rows
}

fn name_of(day: Date, today: Date) -> String {
    if day == today {
        "Today".to_owned()
    } else if today.checked_sub(1.day()).ok() == Some(day) {
        "Yesterday".to_owned()
    } else {
        day.strftime("%A, %-d %B").to_string()
    }
}

/// Shows one visit. Returns whether the person wants to delete it.
fn show_visit(ui: &mut Ui, visit: &Visit, time: &str, actions: &mut Vec<Action>) -> bool {
    let address = visit.address.as_str();
    let name = if visit.title.is_empty() { address } else { &visit.title };
    let (rect, response) = row(ui, false, 0.0);
    let label = format!("{name}, {address}, {time}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, &label));

    let center = pos2(rect.right() - 17.0, rect.center().y);
    let cross_rect = Rect::from_center_size(center, vec2(20.0, 20.0));
    let cross = ui.interact(cross_rect, response.id.with("delete"), Sense::click());
    cross.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Delete {name}")));

    let site = site(&visit.address);
    icon(ui, pos2(rect.left() + 18.0, rect.center().y), None, site);
    let place = rect.with_min_x(rect.left() + 36.0).with_max_x(rect.right() - TIME);
    // The address gets what the title leaves, but always enough to see whose page it is.
    let least = parts::width(ui, site.unwrap_or_default(), look::small()) + 12.0;
    let room = place.with_max_x((place.right() - least).max(place.center().x));
    let end = text(ui, room, name, look::row(), ink());
    if !visit.title.is_empty() {
        let address = address.split_once("://").map_or(address, |(_, address)| address);
        let address = address.strip_suffix('/').unwrap_or(address);
        text(ui, place.with_min_x(end + 10.0), address, look::small(), faded());
    }
    if response.hovered() || cross.hovered() || response.has_focus() || cross.has_focus() {
        if cross.hovered() {
            ui.painter().rect_filled(cross_rect, CONTROL, paper());
        }
        focus_ring(ui, &cross, cross_rect);
        dots::draw(ui.painter(), center, ink(), dots::CROSS);
    } else {
        let width = parts::width(ui, time, look::small());
        let place = rect.with_min_x(rect.right() - 10.0 - width);
        text(ui, place, time, look::small(), faded());
    }

    if response.clicked() {
        actions.push(Action::Open(visit.address.clone()));
    } else if response.middle_clicked() {
        actions.push(Action::OpenInNewTab(visit.address.clone()));
    }
    response.on_hover_text(format!("{name}\n{}", visit.address));
    cross.on_hover_text("Delete this page from the history").clicked()
}

#[cfg(test)]
mod tests {
    use hedgewren_core::Url;
    use jiff::civil::date;

    use super::*;

    #[test]
    fn days_and_words_decide_what_is_shown() {
        let zone = TimeZone::fixed(jiff::tz::offset(1));
        let visit = |day: i8, hour: i8, title: &str| {
            let time =
                date(2026, 12, day).at(hour, 5, 0, 0).to_zoned_datetime(zone.clone()).unwrap();
            let address = Url::parse("https://example.org/Fish").unwrap();
            let time = time.timestamp().as_second().unsigned_abs();
            Visit { time, ..Visit::new(address, title).unwrap() }
        };
        let visits =
            [visit(3, 23, "Carp"), visit(22, 0, "Eel"), visit(23, 0, "Cod"), visit(23, 9, "")];
        let find = |search| rows(&visits, search, date(2026, 12, 23), &zone);
        let day = |name: &str| Row::Day(name.to_owned());
        let time = |index, time: &str| Row::Visit(index, time.to_owned());
        assert_eq!(
            find(""),
            [
                day("Today"),
                time(3, "09:05"),
                time(2, "00:05"),
                day("Yesterday"),
                time(1, "00:05"),
                day("Thursday, 3 December"),
                time(0, "23:05"),
            ]
        );
        assert_eq!(find(" fish  EEL "), [day("Yesterday"), time(1, "00:05")]);
        assert_eq!(find("fish").len(), 7);
        assert_eq!(find("eel cod"), []);
    }
}
