//! The page of the settings with everything that takes RAM and processor time. The numbers come from
//! `meter.rs`.

use egui::{Align, Layout, Rect, RichText, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};

use crate::chrome::Action;
use crate::dots::{self, draw};
use crate::look::{self, faded, ink};
use crate::meter::{Key, Meter, Place, Role, Row, Split, percent, ram};
use crate::parts;
use crate::sidebar::icon;

/// Where the name begins, behind the icon.
const NAME: f32 = 36.0;
/// Room for the numbers and the arrow, from the right edge on.
const RAM: f32 = 66.0;
const CPU: f32 = 56.0;
const ARROW: f32 = 26.0;
/// How wide the bars are.
const BAR: f32 = 96.0;
/// The least room for a name. If there isn't more, the bars stay away.
const LEAST: f32 = 150.0;
/// How high a line in an open row is.
const LINE: f32 = 24.0;
/// How wide the names of the parts are.
const PARTS: f32 = 262.0;

const EXPLAINED: &str = if cfg!(windows) {
    "RAM is what only this window and its pages use, the same number as in the Task Manager. CPU is \
     their share of all processors together. Hedgewren measures both every 2 seconds, and only \
     while this page is open. The numbers stay on this computer."
} else {
    "RAM is what only this window and its pages use. CPU is their share of all processors together. \
     Hedgewren measures both every 2 seconds, and only while this page is open. The numbers stay on \
     this computer."
};

/// Returns what the person wants to do with a tab.
pub fn show(ui: &mut Ui, meter: &Meter) -> Option<Action> {
    meter.look();
    parts::heading(ui, "RAM and CPU");
    let (memory, work) = meter.total();
    if memory == 0 {
        ui.label("Hedgewren measures it now.");
        return None;
    }
    let work = work.map_or_else(String::new, |work| format!(" and {} of the CPU", percent(work)));
    ui.label(format!("Everything together takes {} of RAM{work}.", ram(memory)));
    match meter.asleep {
        0 => {}
        1 => drop(ui.label("1 tab is asleep. It takes nothing until you go there.")),
        count => drop(
            ui.label(format!("{count} tabs are asleep. They take nothing until you go there.")),
        ),
    }

    let mut action = None;
    let top = ui.cursor().top();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        names(ui);
        let most = meter.rows().iter().map(|row| row.memory).max().unwrap_or_default();
        for row in meter.rows() {
            let is_open = meter.open.get() == Some(row.key);
            if head(ui, row, most, is_open) {
                meter.open.set((!is_open).then_some(row.key));
                ui.ctx().request_repaint();
            }
            if is_open && let Some(wish) = more(ui, row, meter.split(row).as_ref()) {
                action = Some(wish);
            }
        }
    });
    // Nothing moves away from under the pointer.
    let list = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
    meter.is_held.set(ui.rect_contains_pointer(list));

    ui.add_space(8.0);
    ui.label(RichText::new(EXPLAINED).font(look::small()).color(faded()));
    action
}

/// The columns of a row, from the left to the right.
struct Columns {
    name: Rect,
    bar: Option<Rect>,
    ram: Rect,
    cpu: Rect,
    arrow: Rect,
}

fn columns(row: Rect) -> Columns {
    let arrow = row.with_min_x(row.right() - ARROW);
    let cpu = Rect::from_x_y_ranges(arrow.left() - CPU..=arrow.left(), row.y_range());
    let ram = Rect::from_x_y_ranges(cpu.left() - RAM..=cpu.left(), row.y_range());
    let left = row.left() + NAME;
    let bar = Rect::from_x_y_ranges(ram.left() - BAR..=ram.left(), row.y_range());
    let has_bar = bar.left() - left >= LEAST;
    let name = Rect::from_x_y_ranges(
        left..=(if has_bar { bar.left() } else { ram.left() }) - 12.0,
        row.y_range(),
    );
    Columns { name, bar: has_bar.then_some(bar), ram, cpu, arrow }
}

/// What the numbers in the rows mean.
fn names(ui: &mut Ui) {
    let size = vec2(ui.available_width(), LINE);
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    let Columns { ram, cpu, .. } = columns(row);
    for (place, name) in [(ram, "RAM"), (cpu, "CPU")] {
        ends(ui, place, name, look::small(), faded());
    }
}

/// Writes something that ends at the right edge of `place`.
fn ends(ui: &Ui, place: Rect, text: &str, font: egui::FontId, color: egui::Color32) {
    let left = place.right() - parts::width(ui, text, font.clone());
    // Rounding must not cut off the last letter.
    parts::text(ui, place.with_min_x(left).with_max_x(place.right() + 1.0), text, font, color);
}

/// One tab with its numbers. Returns whether someone wants to see more of it, or less.
fn head(ui: &mut Ui, row: &Row, most: u64, is_open: bool) -> bool {
    let (rect, response) = parts::row(ui, is_open, 0.0);
    let work = row.work.map(percent);
    response.widget_info(|| {
        let work = work.as_ref().map_or_else(String::new, |work| format!(", {work} of the CPU"));
        let label = format!("{}: {} of RAM{work}", row.name, ram(row.memory));
        WidgetInfo::selected(WidgetType::CollapsingHeader, true, is_open, label)
    });
    let columns = columns(rect);
    let center = pos2(rect.left() + 19.0, rect.center().y);
    match row.key {
        Key::Browser => draw(ui.painter(), center, ink(), dots::WREN),
        Key::Closed => draw(ui.painter(), center, ink(), dots::CROSS),
        Key::Page(_) => {
            let site = row.members.first().map(|member| member.name.as_str());
            icon(ui, center, row.icon.as_ref(), site);
        }
    }
    parts::text(ui, columns.name, &row.name, look::row(), ink());
    if let Some(bar) = columns.bar {
        dots::bar(ui.painter(), bar.shrink2(vec2(0.0, 12.0)), row.memory, most, faded());
    }
    ends(ui, columns.ram, &ram(row.memory), look::bold(look::row()), ink());
    ends(ui, columns.cpu, work.as_deref().unwrap_or("…"), look::row(), ink());
    let arrow = if is_open { dots::SMALL_DOWN } else { dots::SMALL_RIGHT };
    draw(ui.painter(), columns.arrow.center(), ink(), arrow);
    response.clicked()
}

/// What is in an open row.
fn more(ui: &mut Ui, row: &Row, split: Option<&Split>) -> Option<Action> {
    let mut action = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(NAME);
        let size = vec2(ui.available_width() - ARROW, 0.0);
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            ui.add_space(6.0);
            uses(ui, row, split);
            websites(ui, row);
            if !row.shares_with.is_empty() {
                let others = row.shares_with.join(", ");
                ui.add_space(6.0);
                ui.label(format!(
                    "These tabs run in the same program and count here too: {others}"
                ));
            }
            if let Place::Clean(name) = row.place {
                ui.label(if name.is_some() {
                    "An agent opened this page beside your tabs."
                } else {
                    "An agent only reads this page. It closes by itself."
                });
            }
            if row.key == Key::Closed {
                ui.label("They are on their way out. Each one goes as soon as its scripts end.");
            }
            ui.add_space(6.0);
            action = to_do(ui, row.place);
            ui.add_space(8.0);
        });
    });
    action
}

/// The buttons for what someone can do about it.
fn to_do(ui: &mut Ui, place: Place) -> Option<Action> {
    let choices = match place {
        Place::Nowhere | Place::Clean(None) => return None,
        Place::Tab(index) => [
            ("Go to the tab", Action::SelectTab(index)),
            ("Close the tab", Action::CloseTab(index)),
        ],
        Place::Clean(Some(id)) => {
            [("Watch", Action::Watch(Some(id))), ("Close the page", Action::CloseCleanPage(id))]
        }
    };
    let press = |ui: &mut Ui| {
        let pressed = choices
            .into_iter()
            .filter_map(|(name, action)| ui.button(name).clicked().then_some(action));
        pressed.last()
    };
    ui.horizontal(press).inner
}

/// What the row uses its RAM for.
fn uses(ui: &mut Ui, row: &Row, split: Option<&Split>) {
    let Some(split) = split else {
        ui.label("Hedgewren asks the page what it uses the RAM for.");
        return;
    };
    let most = split.parts.iter().map(|(_, size)| *size).max().unwrap_or_default();
    for (name, size) in &split.parts {
        line(ui, name, *size, Some(most));
    }
    if split.is_busy {
        ui.label(if split.parts.is_empty() {
            "The page doesn't say what it uses the RAM for, because its scripts work without a break."
        } else {
            "Some scripts of this page work without a break, so what they use is missing here."
        });
        return;
    }
    let rest = if row.key == Key::Browser {
        "Everything else is the graphics, the threads and the program itself."
    } else {
        "Everything else is the engine, which every page needs, and RAM that is free again but not \
         given back yet."
    };
    ui.label(RichText::new(rest).font(look::small()).color(faded()));
}

/// The programs behind the row, if there is more than one.
fn websites(ui: &mut Ui, row: &Row) {
    if row.members.len() < 2 {
        return;
    }
    for (role, name) in [
        (Role::Front, ""),
        (
            Role::Inside,
            if row.key == Key::Browser { "" } else { "Other websites inside this page" },
        ),
        (Role::Earlier, "Pages from before, so that going back is fast"),
    ] {
        let mut members = row.members.iter().filter(|member| member.role == role).peekable();
        if members.peek().is_none() {
            continue;
        }
        ui.add_space(if name.is_empty() { 6.0 } else { 2.0 });
        if !name.is_empty() {
            ui.label(RichText::new(name).font(look::small()).color(faded()));
        }
        for member in members {
            let is_page = role == Role::Front && row.key != Key::Browser;
            let name =
                if is_page { format!("{} itself", member.name) } else { member.name.clone() };
            line(ui, &name, member.memory, None);
        }
    }
}

/// A name with its RAM, and with a bar if it is a part of `most`.
fn line(ui: &mut Ui, name: &str, size: u64, most: Option<u64>) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
    let number = ram(size);
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{name}: {number}")));
    let end = rect.left() + PARTS.min(rect.width() - RAM);
    parts::text(ui, rect.with_max_x(end), name, look::row(), ink());
    let numbers = Rect::from_x_y_ranges(end..=end + RAM, rect.y_range());
    ends(ui, numbers, &number, look::row(), ink());
    let bar = Rect::from_x_y_ranges(numbers.right() + 16.0..=rect.right(), rect.y_range());
    if let Some(most) = most.filter(|_| bar.width() > 40.0) {
        dots::bar(ui.painter(), bar.shrink2(vec2(0.0, 8.0)), size, most, faded());
    }
}
