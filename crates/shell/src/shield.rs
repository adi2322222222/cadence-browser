//! What the window shows about the protection: the shield next to the address, and its page in the
//! settings. `rules.rs` is what it does.

use egui::{Align, Button, Layout, RichText, Ui, WidgetInfo, WidgetType, pos2, vec2};
use hedgewren_core::{Preset, Unwanted, site};

use crate::chrome::Action;
use crate::dots::{self, draw};
use crate::look::{self, CONTROL, accent, faded, shade};
use crate::memory::Memory;
use crate::parts::{self, BUTTON, check, focus_ring, option, popup, segments, touched};
use crate::tab::{RequestLog, Tab};

const ALWAYS_STRICT: &str = "In a hidden window, Thornwall is always strict.";
const PRESETS: [(Preset, &str); 2] = [(Preset::Standard, "Standard"), (Preset::Strict, "Strict")];

const STANDARD: &str = "Blocks ads, trackers and tracking pixels, trackers of social networks, \
                        cryptominers and scripts that recognise your computer. Pages work as usual.";
const STRICT: &str = "Also blocks social buttons, cookie banners, chats and newsletters. Websites \
                      don't hear where you come from. Pages load faster, but a few need the shield \
                      turned off. A hidden window also gives pages a size that many people share.";

/// What people call it.
pub fn name(why: Unwanted) -> &'static str {
    match why {
        Unwanted::Ad => "Ads",
        Unwanted::Tracker => "Cross-site trackers",
        Unwanted::Content => "Tracking content",
        Unwanted::Social => "Social networks",
        Unwanted::Miner => "Cryptominers",
        Unwanted::Fingerprinter => "Fingerprinters",
        Unwanted::Harmful => "Harmful websites",
        Unwanted::Nuisance => "Banners and chats",
        Unwanted::AtHome => "Visits to your own network",
        Unwanted::Escape => "New sites after a script of an agent",
    }
}

/// The shield, with how much it blocked on this page. A click shows more. `is_short` is for places
/// where a big number wouldn't fit otherwise.
pub fn button(ui: &mut Ui, is_short: bool, tab: &Tab, memory: &Memory, actions: &mut Vec<Action>) {
    let requests = tab.requests();
    let address = tab.address();
    let site = address.as_ref().and_then(site);
    let is_off = site.is_some_and(|site| is_off(memory, site));
    let count = format!("{} blocked", requests.blocked);
    let label = if is_off { "Thornwall is off" } else { &count };
    let text = match (is_off, is_short) {
        (true, _) => "Off".to_owned(),
        (false, true) => requests.blocked.to_string(),
        (false, false) => count.clone(),
    };
    let color = if requests.blocked > 0 && !is_off { accent() } else { faded() };
    let galley = ui.painter().layout_no_wrap(text, look::row(), color);
    let size = vec2(28.0 + galley.size().x + 8.0, BUTTON);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if let Some(fill) = touched(&response, shade()) {
        ui.painter().rect_filled(rect, CONTROL, fill);
    }
    focus_ring(ui, &response, rect);
    let icon = if is_off { dots::SHIELD_OFF } else { dots::SHIELD };
    draw(ui.painter(), pos2(rect.left() + 15.0, rect.center().y), color, icon);
    let corner = pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(corner, galley, color);
    let response = response.on_hover_text("What Thornwall blocked on this page");
    popup(&response, ui).show(|ui| choices(ui, site, tab, memory, actions));
}

fn is_off(memory: &Memory, site: &str) -> bool {
    memory.contents().open_sites().iter().any(|other| other == site)
}

fn choices(ui: &mut Ui, site: Option<&str>, tab: &Tab, memory: &Memory, actions: &mut Vec<Action>) {
    let requests = tab.requests();
    let is_off = site.is_some_and(|site| is_off(memory, site));
    let place = site.unwrap_or("this page");
    let state = if is_off { "off" } else { "on" };
    ui.label(look::heading(format!("Thornwall is {state} for {place}")));
    if is_off {
        ui.label(
            "Ads and trackers load here like in a browser without protection. Websites are still \
             kept apart.",
        );
    } else if requests.blocked == 0 {
        ui.label(format!(
            "This page asked for {} addresses. None of them is on the block lists.",
            requests.total
        ));
    } else {
        ui.label(format!(
            "This page asked for {} addresses. Hedgewren never contacted {} of them:",
            requests.total, requests.blocked
        ));
        reasons(ui, requests);
        if let Some(names) = list(tab.kept_out(), 4) {
            ui.label(format!("Thornwall turned away {names}."));
        }
    }
    if let Some(names) = list(&tab.others(), 6) {
        ui.add_space(6.0);
        ui.label(look::heading("Who else heard about this page"));
        ui.label(RichText::new(names).font(look::small()));
    }
    if !memory.is_open() {
        return;
    }
    if !memory.tally().is_empty() {
        ui.add_space(6.0);
        if ui.button("Everything it blocked").clicked() {
            actions.push(Action::Thornwall);
            ui.close();
        }
    }
    let Some(site) = site else { return };
    if !is_off {
        ui.add_space(6.0);
        if memory.is_hidden() {
            ui.label(RichText::new(ALWAYS_STRICT).font(look::small()));
        } else {
            let mut preset = memory.contents().preset;
            segments(ui, &mut preset, &PRESETS);
            if preset != memory.contents().preset {
                actions.push(Action::Protect(preset));
            }
            ui.label(RichText::new("This counts for all websites.").font(look::small()));
        }
    }
    ui.add_space(6.0);
    let text = if is_off { "Turn on and reload" } else { "Turn off here and reload" };
    if ui.button(text).clicked() {
        actions.push(Action::Shield { site: site.to_owned(), is_off: !is_off });
        ui.close();
    }
}

/// The first `most` of these names, and how many more there are.
fn list(names: &[&str], most: usize) -> Option<String> {
    let shown = &names[..names.len().min(most)];
    match names.len() - shown.len() {
        0 => {
            let (last, others) = shown.split_last()?;
            let others = others.join(", ");
            Some(if others.is_empty() {
                (*last).to_owned()
            } else {
                format!("{others} and {last}")
            })
        }
        more => Some(format!("{} and {more} more", shown.join(", "))),
    }
}

/// What was blocked and how often, below each other.
fn reasons(ui: &mut Ui, requests: &RequestLog) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.spacing_mut().item_spacing.y = 4.0;
        for (why, count) in requests.reasons() {
            ui.horizontal(|ui| {
                ui.label(name(why));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(count.to_string()).color(accent()));
                });
            });
        }
    });
}

/// The page in the settings. Returns whether someone wants to see what was blocked.
pub fn settings(ui: &mut Ui, memory: &mut Memory) -> bool {
    if memory.is_hidden() {
        ui.label(ALWAYS_STRICT);
        ui.label(STRICT);
    } else {
        for ((preset, name), meaning) in PRESETS.into_iter().zip([STANDARD, STRICT]) {
            if option(ui, preset == memory.contents().preset, name, meaning) {
                memory.set_preset(preset);
            }
        }
    }
    ui.label("Pages that are open change once they load again.");

    ui.add_space(4.0);
    let wants_page = ui.button("Everything it blocked").clicked();

    ui.add_space(8.0);
    parts::heading(ui, "Where Thornwall is off");
    let sites = memory.contents().open_sites().to_vec();
    if sites.is_empty() {
        ui.label(
            "Nowhere. If a page doesn't work, click the shield next to its address and turn it off \
             there.",
        );
    }
    for site in sites {
        if site_row(ui, &site, "Turn on") {
            memory.set_open(&site, false);
        }
    }

    if memory.is_hidden() {
        return wants_page;
    }
    ui.add_space(8.0);
    parts::heading(ui, "Faster scripts");
    ui.label(
        "They make heavy pages about twice as fast, and attacks easier. The lightning bolt next to \
         the address turns them on or off for a website.",
    );
    let mut again = memory.contents().has_fast_scripts();
    if check(ui, &mut again, "Turn them on when I come back to a website") {
        memory.set_fast_scripts_again(again);
    }
    if again {
        ui.label(
            "hCaptcha, which checks for websites whether you are a person, gets a part of them \
             everywhere. Without it, signing in to some websites fails.",
        );
    }
    let sites = memory.fast_sites();
    ui.label(if sites.is_empty() {
        "They are off everywhere for now."
    } else {
        "They are on for these websites:"
    });
    for site in sites {
        if site_row(ui, &site, "Turn off and reload") {
            memory.set_fast_scripts(&site, false);
        }
    }
    wants_page
}

/// A website, and what can be done about it. Returns whether someone did.
pub fn site_row(ui: &mut Ui, site: &str, what: &str) -> bool {
    let row = ui.horizontal(|ui| {
        ui.label(site);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = ui.add(Button::new(what));
            let name = format!("{what} for {site}");
            button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
            button.clicked()
        })
    });
    row.inner.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_a_name() {
        let mut names: Vec<_> = Unwanted::ALL.into_iter().map(name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Unwanted::ALL.len());
    }

    #[test]
    fn long_lists_get_short() {
        assert_eq!(list(&[], 2), None);
        assert_eq!(list(&["a"], 2).unwrap(), "a");
        assert_eq!(list(&["a", "b"], 2).unwrap(), "a and b");
        assert_eq!(list(&["a", "b", "c"], 3).unwrap(), "a, b and c");
        assert_eq!(list(&["a", "b", "c", "d"], 2).unwrap(), "a, b and 2 more");
    }
}
