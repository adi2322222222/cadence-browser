//! The page of the shield, which is called Thornwall: what it blocked in all this time.
//!
//! Every number here is a request that never left the computer. Nothing is an estimate, such as time
//! or money that someone saved.

use egui::{
    Align, CentralPanel, Frame, Key, Layout, Margin, Rect, RichText, ScrollArea, Sense, Ui,
    WidgetInfo, WidgetType, vec2,
};
use hedgewren_core::Preset;

use crate::chrome::Action;
use crate::dots;
use crate::look::{self, accent, faded, ink};
use crate::memory::Memory;
use crate::parts::{self, deletes, icon_button};
use crate::shield;

/// How wide the page is at most.
const PAGE: f32 = 760.0;
/// The most room that a line of text gets.
const TEXT: f32 = 560.0;
const EDGE: f32 = 24.0;
/// How high the branch is.
const BRANCH: f32 = 36.0;
/// How high a row with a number is.
const ROW: f32 = 24.0;
/// How wide the names and the numbers before the bars are.
const NAMES: f32 = 184.0;
const NUMBERS: f32 = 84.0;
/// How many companies the page shows.
const MOST_COMPANIES: usize = 12;

#[derive(Default)]
pub struct ThornwallPage {
    /// Whether the person has to confirm that they want to begin at zero.
    asks: bool,
}

impl ThornwallPage {
    /// Returns whether the person wants to close it.
    pub fn show(&mut self, root: &mut Ui, memory: &mut Memory, actions: &mut Vec<Action>) -> bool {
        let mut leaves = false;
        let width = (root.available_width() - 2.0 * EDGE).min(PAGE);
        let side = ((root.available_width() - width) / 2.0).max(0.0);
        CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
            ScrollArea::vertical().id_salt("thornwall").auto_shrink(false).show(ui, |ui| {
                let edges = Margin { left: 0, right: 0, top: 10, bottom: 24 };
                Frame::new().inner_margin(edges).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(side);
                        let layout = Layout::top_down(Align::Min);
                        ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                            leaves = self.contents(ui, memory, actions);
                        });
                    });
                });
            });
        });
        leaves || root.input(|input| input.key_pressed(Key::Escape))
    }

    fn contents(&mut self, ui: &mut Ui, memory: &mut Memory, actions: &mut Vec<Action>) -> bool {
        let mut leaves = false;
        ui.horizontal(|ui| {
            ui.label(look::title("Thornwall", 2.0).color(ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                leaves = icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked();
            });
        });
        let tally = memory.tally();
        let total = tally.total();
        branch(ui, total);
        if total == 0 {
            words(
                ui,
                "Nothing yet. Open a page, and Thornwall stops its ads and trackers before they \
                 load. This page counts them.",
            );
        } else {
            let since = tally.since().map(|day| day.strftime("%-d %B %Y").to_string());
            let since = since.map_or_else(String::new, |day| format!(" since {day}"));
            let pages = match tally.pages {
                1 => "1 page".to_owned(),
                pages => format!("{} pages", number(pages)),
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(number(total)).font(look::bold(look::body())).color(accent()),
                );
                ui.label(format!("requests never left this computer{since}, on {pages}."));
            });

            ui.add_space(8.0);
            ui.label(look::heading("What they were for"));
            let reasons = tally.reasons();
            let most = reasons.first().map_or(0, |(_, count)| *count);
            rows(ui, reasons.iter().map(|(why, count)| (shield::name(*why), *count)), most, "");

            let companies = tally.companies();
            if !companies.is_empty() {
                ui.add_space(8.0);
                ui.label(look::heading("Who was turned away"));
                words(
                    ui,
                    "On how many pages each of them was turned away. Only well-known companies have \
                     a name here.",
                );
                let companies = companies.into_iter().take(MOST_COMPANIES);
                rows(ui, companies, tally.pages, " pages");
            }
        }

        ui.add_space(8.0);
        ui.label(look::heading("What it doesn't stop"));
        words(
            ui,
            "Trackers that no list knows yet, and what a website passes on by itself. The shield \
             next to the address shows which other websites heard about a page.",
        );
        ui.add_space(8.0);
        ui.label(look::heading("Where these numbers are"));
        words(
            ui,
            if memory.lasts() {
                "In your encrypted file on this computer, and nowhere else. They don't say which \
                 pages you opened."
            } else {
                "Only in this window. They are gone when you close Hedgewren."
            },
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let name = match memory.contents().preset {
                Preset::Standard => "Standard",
                Preset::Strict => "Strict",
            };
            if ui.button("Choose what it blocks").on_hover_text(format!("Now: {name}")).clicked() {
                actions.push(Action::Protection);
            }
        });
        if total > 0
            && deletes(
                ui,
                &mut self.asks,
                "Begin at zero",
                "This deletes all numbers on this page.",
            )
        {
            memory.forget_tally();
        }
        leaves
    }
}

fn words(ui: &mut Ui, text: &str) {
    let width = ui.available_width().min(TEXT);
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| ui.label(text));
}

/// A branch across the page, with a thorn for so and so many requests.
fn branch(ui: &mut Ui, total: u64) {
    let size = vec2(ui.available_width(), BRANCH);
    let (place, response) = ui.allocate_exact_size(size, Sense::hover());
    let (each, thorns) = thorns(total, dots::most_thorns(place.width()));
    dots::branch(ui.painter(), place, thorns, faded(), accent());
    if thorns > 0 {
        let label = match each {
            1 => "One thorn for each blocked request".to_owned(),
            each => format!("One thorn for {} blocked requests", number(each)),
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, &label));
        ui.label(RichText::new(label).font(look::small()).color(faded()));
    }
}

/// How many requests a thorn stands for so that all of them have room, and how many thorns there
/// are.
fn thorns(total: u64, most: usize) -> (u64, usize) {
    let most = most.max(1) as u64;
    let steps = (0..18).flat_map(|power| [1, 2, 5].map(|step| step * 10_u64.pow(power)));
    let each = steps.into_iter().find(|each| total / each <= most).unwrap_or(u64::MAX);
    (each, (total / each) as usize)
}

/// Names with their numbers, and a bar for each that is as long as its part of `most`.
fn rows<'a>(ui: &mut Ui, rows: impl Iterator<Item = (&'a str, u64)>, most: u64, unit: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (name, count) in rows {
            let size = vec2(ui.available_width(), ROW);
            let (row, response) = ui.allocate_exact_size(size, Sense::hover());
            let count_text = number(count);
            let label = format!("{name}: {count_text}{unit}");
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
            parts::text(ui, row.with_max_x(row.left() + NAMES), name, look::body(), ink());
            let end = row.left() + NAMES + NUMBERS;
            let font = look::bold(look::body());
            let start = end - parts::width(ui, &count_text, font.clone());
            parts::text(ui, row.with_min_x(start), &count_text, font, accent());
            let bar = Rect::from_x_y_ranges(end + 16.0..=row.right(), row.y_range());
            if bar.width() > 40.0 {
                dots::bar(ui.painter(), bar.shrink2(vec2(0.0, 7.0)), count, most, accent());
            }
        }
    });
}

/// A number with a comma after every three digits, such as 12,408.
pub fn number(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_easy_to_read() {
        let numbers = [0, 12, 999, 1000, 12_408, 1_234_567];
        assert_eq!(numbers.map(number), ["0", "12", "999", "1,000", "12,408", "1,234,567"]);
    }

    #[test]
    fn all_thorns_have_room() {
        assert_eq!(thorns(0, 40), (1, 0));
        assert_eq!(thorns(40, 40), (1, 40));
        assert_eq!(thorns(41, 40), (2, 20));
        assert_eq!(thorns(12_408, 40), (500, 24));
        assert_eq!(thorns(u64::MAX, 40).1, 36);
        assert_eq!(thorns(5, 0), (5, 1));
    }
}
