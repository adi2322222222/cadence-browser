//! The choices for the look of the window, next to the start page, where they show at once.

use egui::{
    Align2, Color32, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType, pos2, vec2,
};

use crate::birds;
use crate::inks::{Inks, TONES};
use crate::look::{self, CONTROL, LINE, faded, ink, shade};
use crate::memory::{Bar, Flock, Light, Look, Memory, Picture, Side, Title};
use crate::motion;
use crate::parts::{self, GAP, check, segments, side_panel};
use crate::scenery::{SCENES, SMALL, Scenery};

/// Returns whether the panel stays open.
pub fn show(root: &mut Ui, memory: &mut Memory, scenery: &mut Scenery) -> bool {
    let before = memory.contents().look.clone();
    let mut look = before.clone();
    let stays = side_panel(root, "Customise", |ui| choices(ui, &mut look, scenery));
    if look != before {
        memory.set_look(look);
        // What is left of the panel already has its old colours.
        root.ctx().request_repaint();
    }
    stays
}

/// Everything that can be chosen, in as many columns as there is room for.
pub fn choices(ui: &mut Ui, look: &mut Look, scenery: &mut Scenery) {
    let columns = ((ui.available_width() + GAP) / (SMALL.x + GAP)).max(1.0) as usize;
    // Everything ends where the pictures end.
    ui.set_max_width(columns as f32 * (SMALL.x + GAP) - GAP);
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    parts::heading(ui, "Picture");
    let shown = scenery.scene(look);
    let places: Vec<_> = (0..SCENES.len()).map(Some).chain([None]).collect();
    for row in places.chunks(columns) {
        ui.horizontal(|ui| {
            for scene in row {
                let name = scene.map_or("No picture", |scene| SCENES[scene].name);
                let (rect, response) = tile(ui, SMALL.y, *scene == shown, name);
                if let Some(scene) = *scene {
                    let (texture, part) = scenery.small(ui.ctx(), scene, look::colours());
                    ui.painter().image(texture, rect, part, Color32::WHITE);
                } else {
                    ui.painter().rect_filled(rect, 0.0, shade());
                    let font = look::small();
                    let center = rect.center();
                    ui.painter().text(center, Align2::CENTER_CENTER, "Nothing", font, ink());
                }
                if response.clicked() {
                    match *scene {
                        Some(scene) => {
                            let only_now = look.picture == Picture::Any;
                            *look = scenery.choose(look, scene, only_now);
                        }
                        None => look.picture = Picture::Nothing,
                    }
                    ui.ctx().request_repaint();
                }
            }
        });
    }
    let mut changes = look.picture == Picture::Any;
    if check(ui, &mut changes, "Another one every time") {
        let scene = scenery.scene(look).unwrap_or_default();
        *look = scenery.choose(look, scene, changes);
    }

    ui.add_space(8.0);
    parts::heading(ui, "Colours");
    let current = scenery.inks(look);
    for row in Inks::ALL.chunks(columns) {
        ui.horizontal(|ui| {
            for inks in row {
                let (rect, response) = tile(ui, 46.0, *inks == current, inks.name());
                swatch(ui, rect, *inks);
                if response.clicked() {
                    look.inks = Some(*inks);
                }
            }
        });
    }
    let mut follows = look.inks.is_none();
    if check(ui, &mut follows, "The ones that suit the picture") {
        look.inks = if follows { None } else { Some(current) };
    }

    ui.add_space(8.0);
    parts::heading(ui, "Light");
    let light = [(Light::Day, "Day"), (Light::Night, "Night"), (Light::Computer, "Automatic")];
    segments(ui, &mut look.light, &light);

    ui.add_space(8.0);
    parts::heading(ui, "Search bar");
    segments(ui, &mut look.bar, &[(Bar::Top, "On top"), (Bar::Sidebar, "In the sidebar")]);

    ui.add_space(8.0);
    parts::heading(ui, "Sidebar");
    let mut shows_sidebar = !look.hides_sidebar;
    if check(ui, &mut shows_sidebar, "Show the sidebar") {
        look.hides_sidebar = !shows_sidebar;
    }
    if look.hides_sidebar {
        let how =
            "F9 brings it back for as long as you need it, and so does the button at the top.";
        ui.label(RichText::new(how).small().color(faded()));
    }
    segments(ui, &mut look.side, &[(Side::Left, "Left"), (Side::Right, "Right")]);
    let mut shows_strip = !look.hides_strip;
    if look.picture != Picture::Nothing && check(ui, &mut shows_strip, "Picture at the top") {
        look.hides_strip = !shows_strip;
    }
    let mut shows_recent = !look.hides_recent;
    if check(ui, &mut shows_recent, "Icons of the websites you opened last") {
        look.hides_recent = !shows_recent;
    }

    ui.add_space(8.0);
    parts::heading(ui, "Movement");
    let mut moves = !motion::is_still(look);
    if check(ui, &mut moves, "Dots move when I do something") {
        look.is_still = !moves;
        look.moves_anyway = moves && motion::is_unwanted();
    }
    if !moves && !look.is_still {
        let why = "Animations are turned off in Windows, so nothing moves here either. Tick this \
                   if you want them in Hedgewren anyway.";
        ui.label(RichText::new(why).small().color(faded()));
    }

    ui.add_space(8.0);
    parts::heading(ui, "On the start page");
    let title = [(Title::Name, "Name"), (Title::Time, "Time"), (Title::Nothing, "Nothing")];
    segments(ui, &mut look.title, &title);

    ui.add_space(8.0);
    parts::heading(ui, "Birds on the start page");
    let flock = [
        (Flock::Both, "Both"),
        (Flock::Bluebird, birds::NAMES[0]),
        (Flock::BlueTit, birds::NAMES[1]),
        (Flock::Nobody, "None"),
    ];
    segments(ui, &mut look.birds, &flock);
    let who =
        format!("{} is the bluebird, and {} is the blue tit.", birds::NAMES[0], birds::NAMES[1]);
    ui.label(RichText::new(who).small().color(faded()));

    if *look != Look::default() {
        ui.add_space(8.0);
        if ui.button("Undo all changes").clicked() {
            *look = Look::default();
        }
    }
}

/// Something to choose that is drawn later. The one that counts has a line around it.
fn tile(ui: &mut Ui, height: f32, is_chosen: bool, name: &str) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(SMALL.x, height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, name));
    let line = if is_chosen {
        Some(Stroke::new(LINE, ink()))
    } else {
        (response.hovered() || response.has_focus()).then_some(Stroke::new(LINE, faded()))
    };
    if let Some(line) = line {
        ui.painter().rect_stroke(rect.expand(4.0), CONTROL, line, StrokeKind::Inside);
    }
    (rect, response.on_hover_text(name))
}

/// The name of a set in its own colours, over the row of its inks.
fn swatch(ui: &Ui, rect: Rect, inks: Inks) {
    let colours = inks.colours(look::colours().is_night);
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, colours.ground);
    let font = look::small();
    let place = pos2(rect.left() + 8.0, rect.top() + 16.0);
    painter.text(place, Align2::LEFT_CENTER, inks.name(), font, colours.ink);
    let width = rect.width() / colours.dots.len() as f32;
    for (index, color) in colours.dots.iter().enumerate() {
        let left = rect.left() + width * index as f32;
        let corner = Pos2::new(left, rect.bottom() - 14.0);
        painter.rect_filled(Rect::from_min_size(corner, vec2(width, 14.0)), 0.0, *color);
    }
    debug_assert!(colours.dots.len() > TONES);
}
