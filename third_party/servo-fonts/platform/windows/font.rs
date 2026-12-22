/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Cadence patch 7: this file is ours from top to bottom. Servo's version measures fonts with
// DirectWrite, which is slow in the container of a page process.

use std::sync::Arc;

use app_units::Au;
use cadence_typeface::Measures;
use euclid::default::{Point2D, Rect, Size2D};
use fonts_traits::{FontData, FontDataAndIndex, LocalFontIdentifier, SkrifaFont};
use skrifa::Tag;
use skrifa::font::{Blob, Font};
use webrender_api::{FontInstanceFlags, FontVariation};

use crate::font::{FontTableMethods, FractionalPixel};
use crate::{FontIdentifier, FontMetrics, GlyphId, PlatformFontMethods};

#[derive(Debug)]
pub struct FontTable {
    data: FontDataAndIndex,
    tag: Tag,
}

impl FontTableMethods for FontTable {
    fn buffer(&self) -> &[u8] {
        self.data
            .font_ref()
            .ok()
            .and_then(|font| font.table_data(self.tag))
            .map(|table| table.as_bytes())
            .unwrap_or_default()
    }
}

pub struct PlatformFont {
    font: Font,
    data: FontDataAndIndex,
    size: Au,
    synthetic_bold: bool,
    variations: Vec<FontVariation>,
}

impl std::fmt::Debug for PlatformFont {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter
            .debug_struct("PlatformFont")
            .field("size", &self.size)
            .field("synthetic_bold", &self.synthetic_bold)
            .field("variations", &self.variations)
            .finish_non_exhaustive()
    }
}

fn blob(data: &FontDataAndIndex) -> Blob {
    Blob::Shared(Arc::new(data.data.clone()))
}

impl PlatformFont {
    fn new(data: FontDataAndIndex, size: Option<Au>) -> Result<Self, &'static str> {
        let font = Font::new(blob(&data), data.index).ok_or("Could not read font")?;
        Ok(Self {
            font,
            data,
            size: size.unwrap_or(Au::from_px(16)),
            synthetic_bold: false,
            variations: vec![],
        })
    }

    /// Pixels per unit of the font.
    fn scale(&self) -> f32 {
        self.size.to_f32_px() / f32::from(self.font.units_per_em())
    }

    fn bold_extra(&self) -> f32 {
        if self.synthetic_bold {
            cadence_typeface::bold_extra(&self.font)
        } else {
            0.
        }
    }
}

impl PlatformFontMethods for PlatformFont {
    fn new_from_data(
        _font_identifier: FontIdentifier,
        data: &FontData,
        pt_size: Option<Au>,
    ) -> Result<Self, &'static str> {
        let data = data.clone();
        Self::new(FontDataAndIndex { data, index: 0 }, pt_size)
    }

    fn new_from_local_font_identifier(
        font_identifier: LocalFontIdentifier,
        pt_size: Option<Au>,
    ) -> Result<PlatformFont, &'static str> {
        let data = font_identifier
            .font_data_and_index()
            .ok_or("Could not open font file")?;
        Self::new(data, pt_size)
    }

    fn create_skrifa_font(&self) -> Option<Arc<SkrifaFont>> {
        SkrifaFont::new(blob(&self.data), self.data.index)
    }

    fn copy_with_variations(mut self, variations: &[FontVariation]) -> Result<Self, &'static str> {
        // WebRender gets a value for every axis, so that it draws what we measure.
        self.variations = self
            .font
            .axes()
            .iter()
            .map(|axis| {
                let tag = u32::from_be_bytes(axis.tag().to_be_bytes());
                let wanted = variations.iter().rev().find(|wanted| wanted.tag == tag);
                let value = wanted.map_or(axis.default_value(), |wanted| {
                    wanted.value.max(axis.min_value()).min(axis.max_value())
                });
                FontVariation { tag, value }
            })
            .collect();
        let settings = self
            .variations
            .iter()
            .map(|variation| (Tag::from_u32(variation.tag), variation.value));
        self.font = self.font.instance_builder().variations(settings).build();
        Ok(self)
    }

    fn copy_with_synthetic_bold(mut self) -> Result<Self, &'static str> {
        self.synthetic_bold = true;
        Ok(self)
    }

    fn glyph_index(&self, codepoint: char) -> Option<GlyphId> {
        cadence_typeface::glyph(&self.font, codepoint)
    }

    fn glyph_h_advance(&self, glyph: GlyphId) -> Option<FractionalPixel> {
        let advance = cadence_typeface::advance(&self.font, glyph)?;
        Some(((advance + self.bold_extra()) * self.scale()) as FractionalPixel)
    }

    fn metrics(&self) -> FontMetrics {
        let measures = Measures::of(&self.font);
        let au = |units: f32| Au::from_f32_px(units * self.scale());
        let advance = |character| {
            self.glyph_index(character)
                .and_then(|glyph| self.glyph_h_advance(glyph))
                .map(Au::from_f64_px)
        };
        FontMetrics {
            underline_size: au(measures.underline_thickness),
            underline_offset: au(measures.underline_position),
            strikeout_size: au(measures.strikethrough_thickness),
            strikeout_offset: au(measures.strikethrough_position),
            leading: au(measures.line_gap),
            x_height: au(measures.x_height),
            em_size: self.size,
            ascent: au(measures.ascent),
            descent: au(measures.descent),
            // As in Servo's version. It takes them from the font only on other systems.
            max_advance: Au(0),
            average_advance: Au(0),
            line_gap: au(measures.ascent + measures.descent + measures.line_gap),
            zero_horizontal_advance: advance('0'),
            ic_horizontal_advance: advance('\u{6C34}'),
            space_advance: advance(' ').unwrap_or_default(),
        }
    }

    fn table_for_tag(&self, tag: Tag) -> Option<FontTable> {
        self.data.font_ref().ok()?.table_data(tag)?;
        Some(FontTable { data: self.data.clone(), tag })
    }

    fn webrender_font_instance_flags(&self) -> FontInstanceFlags {
        let mut flags = FontInstanceFlags::SUBPIXEL_POSITION;
        // TODO: Add support for synthetic italics.
        // <https://github.com/servo/servo/issues/39637>
        if self.synthetic_bold {
            flags |= FontInstanceFlags::SYNTHETIC_BOLD;
        }
        flags
    }

    fn typographic_bounds(&self, glyph: GlyphId) -> Rect<f32> {
        let Some([left, bottom, width, height]) = cadence_typeface::bounds(&self.font, glyph)
        else {
            return Rect::zero();
        };
        let size = Size2D::new(width + self.bold_extra(), height + self.bold_extra());
        Rect::new(Point2D::new(left, bottom), size) * self.scale()
    }

    fn variations(&self) -> &[FontVariation] {
        &self.variations
    }
}
