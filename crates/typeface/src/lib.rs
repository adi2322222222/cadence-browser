//! Measures fonts the way Windows does, without using Windows. It also knows which fonts every Windows
//! has.
//!
//! Engine patch 7 needs this. Servo asks DirectWrite, the part of Windows that knows fonts. In the
//! container of a page process, DirectWrite needs up to half a second for each new font, because it
//! can't reach the Windows service that remembers what it found out before. This crate only reads
//! the few numbers that Servo needs. `tests/like_windows.rs` compares them with DirectWrite's.
//!
//! All lengths are in the units of the font.

mod everywhere;

use skrifa::GlyphId;
use skrifa::font::Font;
use skrifa::raw::model::glyph::GlyphSourceOrder;

pub use everywhere::{is_added, is_everywhere};

/// The numbers that are the same for the whole font.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measures {
    pub units_per_em: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub x_height: f32,
    pub underline_position: f32,
    pub underline_thickness: f32,
    pub strikethrough_position: f32,
    pub strikethrough_thickness: f32,
}

impl Measures {
    pub fn of(font: &Font) -> Self {
        let metrics = font.metrics();
        let style = font.style_metrics();
        let units_per_em = f32::from(metrics.units_per_em);
        let hhea = metrics.hhea_line.unwrap_or_default();
        let (hhea_ascent, hhea_descent, hhea_gap) =
            (hhea.ascender.to_f32(), hhea.descender.to_f32().abs(), hhea.line_gap.to_f32());

        let (ascent, descent, line_gap) = match (metrics.typo_line, metrics.win_line) {
            (Some(typo), _) if metrics.use_typo_metrics => {
                (typo.ascender.to_f32(), -typo.descender.to_f32(), typo.line_gap.to_f32())
            }
            (_, Some(win)) => {
                let (ascent, descent) = (win.ascender.to_f32(), win.descender.to_f32().abs());
                // What the other table wants for a line, minus what this one already gives it.
                let gap = hhea_ascent + hhea_descent + hhea_gap - ascent - descent;
                (ascent, descent, gap.max(0.))
            }
            _ => (hhea_ascent, hhea_descent, hhea_gap),
        };
        let underline = style.underline.unwrap_or_default();
        let strikethrough = style.strike_through.unwrap_or_default();
        let thickness = |wanted| if wanted == 0. { (units_per_em / 14.).round() } else { wanted };
        Self {
            units_per_em,
            ascent,
            descent,
            line_gap,
            x_height: match metrics.x_height.unwrap_or_default().to_f32() {
                0. => height_of(font, 'x').unwrap_or(units_per_em / 2.),
                height => height,
            },
            underline_position: underline.position.to_f32(),
            underline_thickness: thickness(underline.thickness.to_f32()),
            strikethrough_position: strikethrough.position.to_f32(),
            strikethrough_thickness: thickness(strikethrough.thickness.to_f32()),
        }
    }
}

/// How high capital letters are. Many old fonts don't say it, so the letter H is measured then.
pub fn height_of_capitals(font: &Font) -> f32 {
    match font.metrics().cap_height.unwrap_or_default().to_f32() {
        0. => height_of(font, 'H').unwrap_or_else(|| Measures::of(font).ascent),
        height => height,
    }
}

fn height_of(font: &Font, letter: char) -> Option<f32> {
    // A font of symbols has something else in the place of the letter.
    let glyph = glyph(font, letter).filter(|_| !font.charmap().unicode_is_symbol())?;
    let [_, bottom, _, height] = bounds(font, glyph, false)?;
    Some(bottom + height)
}

/// The glyph for a character. `None` if the font has none.
pub fn glyph(font: &Font, character: char) -> Option<u32> {
    font.charmap().map_unicode(character).map(GlyphId::to_u32).filter(|glyph| *glyph != 0)
}

/// How far the text moves on after a glyph.
///
/// `made_bold` is for a font without a bold version, whose glyphs are made thicker.
pub fn advance(font: &Font, glyph: u32, made_bold: bool) -> Option<f32> {
    let advance =
        (glyph < font.num_glyphs()).then(|| font.glyph_metrics().h_advance(GlyphId::new(glyph)))?;
    let grows = made_bold && advance != 0. && ink(font, glyph).is_some();
    Some(if grows { advance + bold_extra(font) } else { advance })
}

/// The left, bottom, width and height of what a glyph draws. `None` if it draws nothing.
pub fn bounds(font: &Font, glyph: u32, made_bold: bool) -> Option<[f32; 4]> {
    let [left, bottom, width, height] = ink(font, glyph)?;
    let extra = if made_bold { bold_extra(font) } else { 0. };
    Some([left, bottom, width + extra, height + extra])
}

/// How much wider and higher a glyph gets when it is made bold.
fn bold_extra(font: &Font) -> f32 {
    (f32::from(font.units_per_em()) / 50.).ceil()
}

fn ink(font: &Font, glyph: u32) -> Option<[f32; 4]> {
    // Windows measures the outline, also for a glyph in color. The newer emoji font gives all its
    // color glyphs the same box, which says nothing about one of them.
    let metrics = font.glyph_metrics().with_extents_source_order(GlyphSourceOrder::OUTLINES);
    let ink = metrics.extents(GlyphId::new(glyph))?;
    let is_visible = ink.width != 0. || ink.height != 0.;
    is_visible.then_some([ink.x_bearing, ink.y_bearing - ink.height, ink.width, ink.height])
}
