//! Colours and lettering.
//!
//! The person chooses the colours, but the browser's own parts always share them with the picture on
//! the start page, and the accent means one thing only: blocked. See `inks.rs` for the colours, and
//! `dots.rs` for corners and icons.

use std::cell::Cell;
use std::sync::{Arc, LazyLock};

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily, VariationCoords};
use egui::style::WidgetVisuals;
use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, FontTweak, RichText, Shadow,
    Stroke, TextStyle, Theme, Visuals, vec2,
};

use crate::dots::Steps;
use crate::inks::{Colours, Inks};
use crate::motion::Witness;

thread_local! {
    /// The colours of the window. Everything that draws one is on the same thread.
    static NOW: Cell<Colours> = Cell::new(*FIRST);
}

static FIRST: LazyLock<Colours> = LazyLock::new(|| Inks::default().colours(false));

/// The colours of the window.
pub fn colours() -> Colours {
    NOW.get()
}

/// Behind everything that isn't a page.
pub fn ground() -> Color32 {
    colours().ground
}

/// Bookmarks, buttons, and what is under the pointer.
pub fn shade() -> Color32 {
    colours().shade
}

/// Fields, menus and the tab in front.
pub fn paper() -> Color32 {
    colours().paper
}

/// Text.
pub fn ink() -> Color32 {
    colours().ink
}

/// Quiet text, and requests that went out.
pub fn faded() -> Color32 {
    colours().faded
}

/// A button that can't be used now, and the dots of the other folios.
pub fn resting() -> Color32 {
    colours().resting()
}

/// Behind selected text, and the front of a folio.
pub fn picked() -> Color32 {
    colours().picked
}

/// Requests that were blocked.
pub fn accent() -> Color32 {
    colours().accent
}

/// Atkinson Hyperlegible was made so that letters such as I, l and 1 can't be confused, which
/// is what someone needs to notice a fake address.
const LETTERS: &[u8] = include_bytes!("../fonts/AtkinsonHyperlegibleNext.ttf");

/// Redaction is printed in dots, like the pictures. Its letters are harder to tell apart, so it is
/// never for anything that a website chooses.
const PRINTED: &[u8] = include_bytes!("../fonts/Redaction35-Bold.ttf");
/// The size at which one of its dots is as wide as one unit of egui.
const PRINTED_DOT: f32 = 1000.0 / 35.0;

/// Fonts that come with Windows, for page titles in scripts that ours doesn't have.
const SYSTEM_FONTS: [&str; 6] = [
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\malgun.ttf",
    r"C:\Windows\Fonts\Nirmala.ttc",
    r"C:\Windows\Fonts\LeelawUI.ttf",
    r"C:\Windows\Fonts\seguisym.ttf",
];

/// How round corners are. All of them are whole dots: 2, 4 and 6.
pub const CONTROL: u8 = 4;
/// For what holds something else: tabs, menus and the address.
pub const CARD: u8 = 8;
/// For what lies on a picture.
pub const LARGE: u8 = 12;
/// How wide the lines around things are, which is one dot.
pub const LINE: f32 = 2.0;

/// Letters for short texts next to something else.
pub fn small() -> FontId {
    FontId::proportional(12.5)
}

/// Letters for what stands in a row with others, such as tabs.
pub fn row() -> FontId {
    FontId::proportional(13.5)
}

/// Letters for everything that someone reads.
pub fn body() -> FontId {
    FontId::proportional(14.5)
}

/// The same letters, but bold.
pub fn bold(font: FontId) -> FontId {
    FontId { family: strong(), ..font }
}

fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

fn printed() -> FontFamily {
    FontFamily::Name("printed".into())
}

/// A title in printed letters, whose dots are `dot` wide.
pub fn title(text: impl Into<String>, dot: f32) -> RichText {
    RichText::new(text).font(FontId::new(PRINTED_DOT * dot, printed()))
}

/// The letters of a title, for the name of a space. No website can choose that one.
pub fn printed_name() -> FontId {
    FontId::new(PRINTED_DOT, printed())
}

/// The name of what is below it.
pub fn heading(text: impl Into<String>) -> RichText {
    RichText::new(text).font(bold(body())).color(ink())
}

/// Loads the letters, once for every window.
pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    for (name, weight) in [("regular", 400.0), ("strong", 680.0)] {
        let coords = VariationCoords::new([(b"wght", weight)]);
        let data =
            FontData::from_static(LETTERS).tweak(FontTweak { coords, ..FontTweak::default() });
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
    }
    fonts.font_data.insert("printed".to_owned(), Arc::new(FontData::from_static(PRINTED)));
    for (family, names) in [
        (FontFamily::Proportional, vec!["regular"]),
        (FontFamily::Monospace, vec!["regular"]),
        (strong(), vec!["strong"]),
        (printed(), vec!["printed", "strong"]),
    ] {
        fonts.families.insert(family, names.into_iter().map(str::to_owned).collect());
    }
    ctx.set_fonts(fonts);
    ctx.add_plugin(Steps);
    ctx.add_plugin(Witness);

    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, small()),
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Monospace, body()),
            (TextStyle::Heading, bold(body())),
        ]
        .into();
        // `motion.rs` moves things. egui would let them fade in, and nothing here is see-through.
        style.animation_time = 0.0;
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.interact_size.y = 30.0;
    });
    paint(ctx, colours());
}

/// Gives the whole window other colours.
pub fn set(ctx: &Context, inks: Inks, is_night: bool) {
    let new = inks.colours(is_night);
    if new != NOW.replace(new) {
        paint(ctx, new);
    }
}

fn paint(ctx: &Context, colours: Colours) {
    let Colours { is_night, ground, shade, paper, ink, faded, picked, .. } = colours;
    // This also decides how egui smooths letters.
    ctx.set_theme(if is_night { Theme::Dark } else { Theme::Light });
    ctx.all_styles_mut(|style| {
        style.visuals = if is_night { Visuals::dark() } else { Visuals::light() };
        let visuals = &mut style.visuals;
        visuals.panel_fill = ground;
        visuals.window_fill = paper;
        // Nothing in the pictures has a blurred shadow, so menus get a line.
        visuals.window_stroke = Stroke::new(LINE, faded);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_corner_radius = CARD.into();
        visuals.menu_corner_radius = CARD.into();
        visuals.extreme_bg_color = paper;
        visuals.selection.bg_fill = picked;
        visuals.selection.stroke = Stroke::new(1.0, ink);
        visuals.hyperlink_color = faded;
        visuals.weak_text_color = Some(faded);
        // A blinking cursor would redraw the window for as long as it is open.
        visuals.text_cursor.blink = false;
        visuals.text_cursor.stroke = Stroke::new(2.0, ink);
        let widgets = &mut visuals.widgets;
        widget(&mut widgets.noninteractive, ink, ground, Stroke::new(1.0, shade));
        widget(&mut widgets.inactive, ink, shade, Stroke::NONE);
        widget(&mut widgets.open, ink, shade, Stroke::NONE);
        widget(&mut widgets.hovered, ink, picked, Stroke::NONE);
        widget(&mut widgets.active, ink, picked, Stroke::new(2.0, ink));
    });
}

fn widget(visuals: &mut WidgetVisuals, ink: Color32, fill: Color32, border: Stroke) {
    visuals.bg_fill = fill;
    visuals.weak_bg_fill = fill;
    visuals.bg_stroke = border;
    visuals.fg_stroke = Stroke::new(1.0, ink);
    visuals.corner_radius = CONTROL.into();
    visuals.expansion = 0.0;
}

/// Loads one more of Windows' own fonts whenever a title has letters that we can't draw yet.
///
/// Those fonts take tens of megabytes of memory, so most people should never load them.
#[derive(Default)]
pub struct MoreLetters {
    tried: usize,
}

impl MoreLetters {
    pub fn load_for(&mut self, ctx: &Context, text: &str) {
        let Some(path) = SYSTEM_FONTS.get(self.tried) else { return };
        if ctx.fonts_mut(|fonts| fonts.has_glyphs(&FontId::default(), text)) {
            return;
        }
        self.tried += 1;
        if let Ok(data) = std::fs::read(path) {
            let families = [FontFamily::Proportional, strong(), printed()]
                .map(|family| InsertFontFamily { family, priority: FontPriority::Lowest });
            ctx.add_font(FontInsert::new(path, FontData::from_owned(data), families.into()));
        }
        ctx.request_repaint();
    }
}
