//! Colours and lettering.
//!
//! The browser's own parts are pale green, a colour pages rarely use, so that nobody mistakes
//! something a page draws for something the browser says. Dark gold means one thing only: blocked.

use std::sync::Arc;

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily, VariationCoords};
use egui::style::WidgetVisuals;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Stroke, TextStyle, vec2,
};

/// Behind everything that isn't a page.
pub const MINT: Color32 = Color32::from_rgb(0xDF, 0xF1, 0xE3);
/// Bookmarks, buttons, and what is under the pointer.
pub const SHADE: Color32 = Color32::from_rgb(0xC9, 0xE2, 0xD1);
/// Fields, menus and the tab in front.
pub const PAPER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// Text.
pub const INK: Color32 = Color32::from_rgb(0x0F, 0x26, 0x21);
/// Quiet text, and requests that went out.
pub const FADED: Color32 = Color32::from_rgb(0x4A, 0x63, 0x5B);
/// Requests that were blocked.
pub const BRASS: Color32 = Color32::from_rgb(0x7A, 0x52, 0x00);

/// Atkinson Hyperlegible was made so that letters such as I, l and 1 can't be confused, which
/// is what someone needs to notice a fake address.
const LETTERS: &[u8] = include_bytes!("../fonts/AtkinsonHyperlegibleNext.ttf");

/// Fonts that come with Windows, for page titles in scripts that ours doesn't have.
const SYSTEM_FONTS: [&str; 6] = [
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\malgun.ttf",
    r"C:\Windows\Fonts\Nirmala.ttc",
    r"C:\Windows\Fonts\LeelawUI.ttf",
    r"C:\Windows\Fonts\seguisym.ttf",
];

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    for (name, weight) in [("regular", 400.0), ("strong", 680.0)] {
        let coords = VariationCoords::new([(b"wght", weight)]);
        let data =
            FontData::from_static(LETTERS).tweak(FontTweak { coords, ..FontTweak::default() });
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
    }
    for (family, name) in [
        (FontFamily::Proportional, "regular"),
        (FontFamily::Monospace, "regular"),
        (strong(), "strong"),
    ] {
        fonts.families.insert(family, vec![name.to_owned()]);
    }
    ctx.set_fonts(fonts);

    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
            (TextStyle::Heading, FontId::new(22.0, strong())),
        ]
        .into();
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.interact_size.y = 30.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = MINT;
        visuals.window_fill = PAPER;
        visuals.window_stroke = Stroke::new(1.0, SHADE);
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.menu_corner_radius = CornerRadius::same(6);
        visuals.extreme_bg_color = PAPER;
        visuals.selection.bg_fill = Color32::from_rgb(0x9F, 0xD3, 0xB4);
        visuals.selection.stroke = Stroke::new(1.0, INK);
        visuals.hyperlink_color = FADED;
        visuals.weak_text_color = Some(FADED);
        // A blinking cursor would redraw the window for as long as it is open.
        visuals.text_cursor.blink = false;
        visuals.text_cursor.stroke = Stroke::new(1.5, INK);
        let widgets = &mut visuals.widgets;
        widget(&mut widgets.noninteractive, MINT, Stroke::new(1.0, SHADE));
        widget(&mut widgets.inactive, SHADE, Stroke::NONE);
        widget(&mut widgets.open, SHADE, Stroke::NONE);
        widget(&mut widgets.hovered, SHADE, Stroke::new(1.0, FADED));
        widget(&mut widgets.active, MINT, Stroke::new(1.0, INK));
    });
}

fn widget(visuals: &mut WidgetVisuals, fill: Color32, border: Stroke) {
    visuals.bg_fill = fill;
    visuals.weak_bg_fill = fill;
    visuals.bg_stroke = border;
    visuals.fg_stroke = Stroke::new(1.0, INK);
    visuals.corner_radius = CornerRadius::same(5);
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
            let families = [FontFamily::Proportional, strong()]
                .map(|family| InsertFontFamily { family, priority: FontPriority::Lowest });
            ctx.add_font(FontInsert::new(path, FontData::from_owned(data), families.into()));
        }
        ctx.request_repaint();
    }
}
