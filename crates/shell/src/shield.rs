//! What the window shows about the protection: the shield next to the address, and its page in the
//! settings. `rules.rs` is what it does.

use egui::{Align, Button, Layout, RichText, Ui, WidgetInfo, WidgetType, pos2, vec2};
use hedgewren_core::{Preset, Unwanted};

use crate::chrome::Action;
use crate::dots::{self, draw};
use crate::familiar::DAYS;
use crate::look::{self, CONTROL, accent, faded, shade};
use crate::memory::Memory;
use crate::parts::{BUTTON, check, focus_ring, option, popup, segments, touched};
use crate::tab::RequestLog;

const PRESETS: [(Preset, &str); 2] = [(Preset::Standard, "Standard"), (Preset::Strict, "Strict")];

const STANDARD: &str = "Blocks ads, trackers and tracking pixels, trackers of social networks, \
                        cryptominers and scripts that recognise your computer. Pages work as usual.";
const STRICT: &str = "Also blocks social buttons, cookie banners, chats and newsletters. Websites \
                      don't hear where you come from, drawings come out a little different for each \
                      of them, and pages have a size that many people share. Pages load faster, but \
                      a few need the shield turned off.";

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
pub fn button(
    ui: &mut Ui,
    is_short: bool,
    site: Option<&str>,
    requests: &RequestLog,
    memory: &Memory,
    actions: &mut Vec<Action>,
) {
    let is_off = site.is_some_and(|site| is_off(memory, site));
    let count = format!("{} blocked", requests.blocked);
    let label = if is_off { "The shield is off" } else { &count };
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
    let response = response.on_hover_text("What Hedgewren blocked on this page");
    popup(&response, ui).show(|ui| choices(ui, site, requests, memory, actions));
}

fn is_off(memory: &Memory, site: &str) -> bool {
    memory.contents().open_sites().iter().any(|other| other == site)
}

fn choices(
    ui: &mut Ui,
    site: Option<&str>,
    requests: &RequestLog,
    memory: &Memory,
    actions: &mut Vec<Action>,
) {
    let is_off = site.is_some_and(|site| is_off(memory, site));
    let place = site.unwrap_or("this page");
    let state = if is_off { "off" } else { "on" };
    ui.label(look::heading(format!("The shield is {state} for {place}")));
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
    }
    let Some(site) = site else { return };
    if !memory.is_open() {
        return;
    }
    if !is_off {
        ui.add_space(6.0);
        let mut preset = memory.contents().preset;
        segments(ui, &mut preset, &PRESETS);
        if preset != memory.contents().preset {
            actions.push(Action::Protect(preset));
        }
        ui.label(RichText::new("This counts for all websites.").font(look::small()));
    }
    ui.add_space(6.0);
    let text = if is_off { "Turn on and reload" } else { "Turn off here and reload" };
    if ui.button(text).clicked() {
        actions.push(Action::Shield { site: site.to_owned(), is_off: !is_off });
        ui.close();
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

/// The page in the settings.
pub fn settings(ui: &mut Ui, memory: &mut Memory, session: &RequestLog) {
    for ((preset, name), meaning) in PRESETS.into_iter().zip([STANDARD, STRICT]) {
        if option(ui, preset == memory.contents().preset, name, meaning) {
            memory.set_preset(preset);
        }
    }
    ui.label("Pages that are open change once they load again.");

    if session.blocked > 0 {
        ui.add_space(8.0);
        ui.label(look::heading("Blocked since you opened Hedgewren"));
        reasons(ui, session);
    }

    ui.add_space(8.0);
    ui.label(look::heading("Where the shield is off"));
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

    ui.add_space(8.0);
    ui.label(look::heading("Faster scripts"));
    ui.label(
        "They make heavy pages about twice as fast, and attacks easier. The lightning bolt next to \
         the address turns them on or off for a website.",
    );
    let mut often = memory.contents().has_fast_scripts();
    let label = format!("Turn them on once I use a website on {DAYS} different days");
    if check(ui, &mut often, &label) {
        memory.set_fast_scripts_often(often);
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
}

/// A website, and what can be done about it. Returns whether someone did.
fn site_row(ui: &mut Ui, site: &str, what: &str) -> bool {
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
}
