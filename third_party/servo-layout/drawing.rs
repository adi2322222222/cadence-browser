/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 18: inline `<svg>` elements in the colours that the page asks for.
//!
//! Servo hands the source of an inline drawing to `resvg`, which draws it like a file of its own. So
//! the drawing knew nothing about the page around it: an icon with `stroke="currentColor"` was black,
//! also on a dark page, and so was one that gets its colour from a style sheet. This writes a source
//! that has what the style sheets say in it, and does that again when something changes.
//!
//! Servo's own source comes from the script. It isn't used, because it misses what changes deep inside
//! a drawing, and because `resvg` refuses all of it for one name that XML doesn't know.

use std::borrow::Cow;
use std::sync::Arc;

use app_units::Au;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cssparser::Parser;
use layout_api::{
    DangerousStyleElement, LayoutElement, LayoutElementType,
    LayoutImageDestination, LayoutNode, LayoutNodeType,
};
use malloc_size_of_derive::MallocSizeOf;
use net_traits::image_cache::{Image, PendingImageId, RasterizationResult, VectorImage};
use net_traits::request::InternalRequest;
use parking_lot::Mutex;
use pixels::{
    ImageMetadata, PixelFormat, RasterImage, SnapshotAlphaMode, SnapshotPixelFormat,
};
use rustc_hash::{FxHashMap, FxHashSet};
use script::layout_dom::{ServoLayoutElement, ServoLayoutNode};
use servo_url::ServoUrl;
use style::color::{AbsoluteColor, ColorSpace};
use style::context::SharedStyleContext;
use style::custom_properties::Name;
use style::Atom;
use style::dom::{NodeInfo, OpaqueNode, TDocument, TElement, TNode};
use style::parser::ParserContext;
use style::properties::{ComputedValues, LonghandId, PropertyDeclarationId};
use style::stylesheets::Origin;
use style::values::AtomIdent;
use style::values::computed::basic_shape::ClipPath;
use style::values::computed::{Display, SVGPaint, Size, Visibility};
use style::values::generics::svg::GenericSVGPaintKind;
use style::values::specified::Color;
use style_traits::{ParsingMode, ToCss};
use web_atoms::{LocalName, local_name, ns};
use webrender_api::ImageKey;
use webrender_api::units::{DeviceIntSize, LayoutSize};

use crate::context::{ImageResolver, LayoutContext};
use crate::display_list::empty_box;
use crate::dom::NodeExt;

/// The image cache draws these at once instead of loading them like a file (`image_cache.rs`).
const STYLED: &str = "data:image/svg+xml;hedgewren;base64,";

/// `var()` can lead to another `var()`. This is how often it may do that.
const MOST_VARIABLES: usize = 16;

/// How many names a page can want that aren't there.
const MOST_LATE: usize = 4096;

/// How many parts of other drawings one can show, and how long the source of each can be.
const MOST_COPIES: usize = 64;
const LONGEST_COPY: usize = 1024 * 1024;

/// How many points a picture inside of a drawing can have, and how long all of a page may be. Each
/// is a part of the source, which is read again whenever the drawing changes.
const MOST_POINTS: u64 = 1024 * 1024;
const MOST_PICTURE_BYTES: usize = 16 * 1024 * 1024;

/// How many boxes of the page a drawing can have in it. Each is a picture too.
const MOST_BOXES: usize = 32;

/// The pictures of other files that drawings show, each as an address that holds all of it.
/// `resvg` loads nothing by itself.
#[derive(Default)]
pub(crate) struct Pictures {
    known: FxHashMap<ServoUrl, Arc<str>>,
    bytes: usize,
}

/// The drawing of one `<svg>` element. The box and what is on the screen share it, so that new
/// colours need no new layout.
#[derive(Debug, Default, MallocSizeOf)]
pub(crate) struct Drawing(Mutex<Shown>);

#[derive(Debug, Default, MallocSizeOf)]
struct Shown {
    #[ignore_malloc_size_of = "The image cache counts it"]
    source: Option<ServoUrl>,
    #[ignore_malloc_size_of = "Has no memory of its own"]
    id: Option<PendingImageId>,
    metadata: Option<ImageMetadata>,
    size: Option<DeviceIntSize>,
    #[ignore_malloc_size_of = "Has no memory of its own"]
    image: Option<ImageKey>,
}

/// What drawings want to show from others that aren't on the page yet, and which ones want it. Many
/// websites load one file with all of their icons, and a script puts it into the page later.
#[derive(Default)]
pub(crate) struct Late(FxHashMap<Atom, FxHashSet<OpaqueNode>>);

impl Late {
    fn add(&mut self, name: Atom, node: OpaqueNode) {
        if self.0.len() < MOST_LATE || self.0.contains_key(&name) {
            self.0.entry(name).or_default().insert(node);
        }
    }

    /// Marks the drawings that get what they want now, so that the layout looks at them again. It
    /// has to start at `root` then instead of `dirty_root`.
    #[expect(unsafe_code)]
    pub(crate) fn mark<'dom>(
        &mut self,
        root: ServoLayoutNode<'dom>,
        dirty_root: ServoLayoutNode<'dom>,
    ) -> bool {
        let mut waiting = FxHashSet::default();
        self.0.retain(|name, nodes| {
            let is_there = !nodes.is_empty() && find(root, name).is_some();
            if is_there {
                waiting.extend(nodes.drain());
            }
            !is_there
        });
        if waiting.is_empty() {
            return false;
        }
        let mut marked = vec![dirty_root];
        let mut coming = vec![root];
        while let Some(node) = coming.pop() {
            if is_drawing(&node) {
                if waiting.contains(&node.opaque()) {
                    marked.push(node);
                }
                continue;
            }
            let is_shown = node.as_element().is_some_and(|element| {
                element.style_data().is_some() &&
                    !element.element_data().styles.is_display_none()
            });
            if is_shown {
                coming.extend(node.flat_tree_children());
            }
        }
        for node in marked {
            let mut above = Some(node);
            while let Some(node) = above {
                // SAFETY: Styling is over, so no other thread looks at this at the same time.
                unsafe {
                    if let Some(element) = node.as_element() {
                        element.dangerous_style_element().set_dirty_descendants();
                    }
                    above = node.dangerous_flat_tree_parent();
                }
            }
        }
        true
    }
}

/// What has to happen after the style of a drawing has changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    Nothing,
    Repaint,
    /// The new drawing isn't ready, or it has another size.
    Rebuild,
}

impl Drawing {
    pub(crate) fn new(source: Option<ServoUrl>, image: Option<&VectorImage>) -> Self {
        Self(Mutex::new(Shown {
            source,
            id: image.map(|image| image.id),
            metadata: image.map(|image| image.metadata),
            ..Default::default()
        }))
    }

    pub(crate) fn image(&self) -> Option<ImageKey> {
        self.0.lock().image
    }

    /// Which drawing the image cache has to draw. The box can have been made for an older one.
    pub(crate) fn id(&self) -> Option<PendingImageId> {
        self.0.lock().id
    }

    pub(crate) fn show(&self, size: DeviceIntSize, image: Option<ImageKey>) {
        let mut shown = self.0.lock();
        shown.size = Some(size);
        shown.image = image;
    }

    /// Looks at the style of the element and everything in it again.
    pub(crate) fn update(&self, node: ServoLayoutNode<'_>, context: &LayoutContext) -> Change {
        let Some(data) = node.as_svg() else {
            return Change::Rebuild;
        };
        let source = styled_source(node, context);
        let mut shown = self.0.lock();
        if shown.source == source {
            return Change::Nothing;
        }
        let (Some(source), Some(size), Some(_)) = (source, shown.size, shown.image) else {
            return Change::Rebuild;
        };
        let resolver = &context.image_resolver;
        let Some(drawing) = get(resolver, node, &source) else {
            return Change::Rebuild;
        };
        if data.view_box_ratio.is_none() && Some(drawing.metadata) != shown.metadata {
            return Change::Rebuild;
        }
        match resolver
            .image_cache
            .rasterize_vector_image(drawing.id, size, Some(data.svg_id))
        {
            RasterizationResult::Image(image) if image.id.is_some() => {
                shown.source = Some(source);
                shown.id = Some(drawing.id);
                shown.image = image.id;
                Change::Repaint
            },
            _ => Change::Rebuild,
        }
    }
}

pub(crate) fn is_drawing(node: &ServoLayoutNode<'_>) -> bool {
    node.type_id() == Some(LayoutNodeType::Element(LayoutElementType::SVGSVGElement))
}

/// The drawing that belongs to a source from [`styled_source`].
pub(crate) fn get(
    resolver: &ImageResolver,
    node: ServoLayoutNode<'_>,
    source: &ServoUrl,
) -> Option<VectorImage> {
    // This goes past the list of images in the layout, because nobody takes these out of it.
    match resolver.get_or_request_drawing(
        node.opaque(),
        source.clone(),
        LayoutImageDestination::BoxTreeConstruction,
        InternalRequest::Yes,
    ) {
        Some(Image::Vector(image)) => Some(image),
        _ => None,
    }
}

/// The source of a drawing together with what the style sheets of the page say about it.
pub(crate) fn styled_source(node: ServoLayoutNode<'_>, context: &LayoutContext) -> Option<ServoUrl> {
    let source = Writer::new(node, context).write();
    ServoUrl::parse(&format!("{STYLED}{}", BASE64.encode(source))).ok()
}

/// Something that style sheets say about a part of a drawing, and what `resvg` calls it.
struct Property {
    id: LonghandId,
    name: &'static str,
    is_inherited: bool,
    is_font: bool,
    value: fn(&ComputedValues) -> Option<String>,
}

const fn property(
    id: LonghandId,
    name: &'static str,
    value: fn(&ComputedValues) -> Option<String>,
) -> Property {
    Property {
        id,
        name,
        is_inherited: true,
        is_font: false,
        value,
    }
}

const fn own(
    id: LonghandId,
    name: &'static str,
    value: fn(&ComputedValues) -> Option<String>,
) -> Property {
    Property {
        is_inherited: false,
        ..property(id, name, value)
    }
}

const fn font(
    id: LonghandId,
    name: &'static str,
    value: fn(&ComputedValues) -> Option<String>,
) -> Property {
    Property {
        is_font: true,
        ..property(id, name, value)
    }
}

const PROPERTIES: &[Property] = &[
    property(LonghandId::Color, "color", |style| {
        Some(color(*style.get_color()))
    }),
    property(LonghandId::Fill, "fill", |style| {
        paint(style.get_fill(), style)
    }),
    property(LonghandId::FillOpacity, "fill-opacity", |style| {
        Some(style.get_fill_opacity().to_css_string())
    }),
    property(LonghandId::FillRule, "fill-rule", |style| {
        Some(style.get_fill_rule().to_css_string())
    }),
    property(LonghandId::Stroke, "stroke", |style| {
        paint(style.get_stroke(), style)
    }),
    property(LonghandId::StrokeWidth, "stroke-width", |style| {
        Some(style.get_stroke_width().to_css_string())
    }),
    property(LonghandId::StrokeOpacity, "stroke-opacity", |style| {
        Some(style.get_stroke_opacity().to_css_string())
    }),
    property(LonghandId::StrokeLinecap, "stroke-linecap", |style| {
        Some(style.get_stroke_linecap().to_css_string())
    }),
    property(LonghandId::StrokeLinejoin, "stroke-linejoin", |style| {
        Some(style.get_stroke_linejoin().to_css_string())
    }),
    property(LonghandId::StrokeMiterlimit, "stroke-miterlimit", |style| {
        Some(style.get_stroke_miterlimit().to_css_string())
    }),
    property(LonghandId::StrokeDasharray, "stroke-dasharray", |style| {
        Some(style.get_stroke_dasharray().to_css_string())
    }),
    property(LonghandId::StrokeDashoffset, "stroke-dashoffset", |style| {
        Some(style.get_stroke_dashoffset().to_css_string())
    }),
    property(LonghandId::Visibility, "visibility", |style| {
        Some(match style.get_visibility() {
            Visibility::Visible => "visible".into(),
            _ => "hidden".into(),
        })
    }),
    font(LonghandId::FontFamily, "font-family", |style| {
        Some(style.get_font_family().to_css_string())
    }),
    font(LonghandId::FontSize, "font-size", |style| {
        let size = style.get_font().font_size.computed_size();
        Some(format!("{}px", size.px()))
    }),
    font(LonghandId::FontWeight, "font-weight", |style| {
        Some(style.get_font_weight().to_css_string())
    }),
    font(LonghandId::FontStyle, "font-style", |style| {
        Some(style.get_font_style().to_css_string())
    }),
    own(LonghandId::Opacity, "opacity", |style| {
        Some(style.get_opacity().to_string())
    }),
    own(LonghandId::Display, "display", |style| {
        (*style.get_display() == Display::None).then(|| "none".into())
    }),
];

/// These can say `var(--name)` or name a colour in a way that `resvg` doesn't know.
const COLORS: &[&str] = &["fill", "stroke", "color", "stop-color", "flood-color"];

/// Leaves out what isn't allowed in XML.
fn escape(value: &str, source: &mut String) {
    for letter in value.chars() {
        match letter {
            '&' => source.push_str("&amp;"),
            '"' => source.push_str("&quot;"),
            '<' => source.push_str("&lt;"),
            '>' => source.push_str("&gt;"),
            '\t' | '\n' | '\r' => source.push(letter),
            '\0'..' ' | '\u{fffe}' | '\u{ffff}' => {},
            _ => source.push(letter),
        }
    }
}

/// The part of another drawing on the page that has this name.
fn find<'dom>(root: ServoLayoutNode<'dom>, name: &Atom) -> Option<ServoLayoutNode<'dom>> {
    // SAFETY: This only reads, and nobody changes the page while the layout is at work.
    #[expect(unsafe_code)]
    let document = unsafe { root.dangerous_style_node() }.owner_doc();
    let element = document.elements_with_id(AtomIdent::cast(name)).ok()?.first()?;
    let node = element.layout_element().as_node();
    let mut above = Some(node);
    while let Some(next) = above {
        if is_drawing(&next) {
            return Some(node);
        }
        // SAFETY: As above.
        #[expect(unsafe_code)]
        let parent = unsafe { next.dangerous_dom_parent() };
        above = parent;
    }
    None
}

/// The first frame of a picture, as a PNG in an address.
fn as_address(image: &RasterImage) -> Option<String> {
    let (width, height) = (image.metadata.width, image.metadata.height);
    if u64::from(width) * u64::from(height) > MOST_POINTS ||
        !matches!(image.format, PixelFormat::RGBA8 | PixelFormat::BGRA8)
    {
        return None;
    }
    let mut points = image.as_snapshot();
    points.transform(
        SnapshotAlphaMode::Transparent {
            premultiplied: false,
        },
        SnapshotPixelFormat::RGBA,
    );
    png_as_address(width, height, points.as_raw_bytes())
}

fn png_as_address(width: u32, height: u32, points: &[u8]) -> Option<String> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(points).ok()?;
    writer.finish().ok()?;
    Some(format!("data:image/png;base64,{}", BASE64.encode(file)))
}

fn color(color: AbsoluteColor) -> String {
    let color = color.to_color_space(ColorSpace::Srgb);
    let part = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "rgba({}, {}, {}, {})",
        part(color.components.0),
        part(color.components.1),
        part(color.components.2),
        color.alpha.clamp(0., 1.)
    )
}

fn paint(paint: &SVGPaint, style: &ComputedValues) -> Option<String> {
    match &paint.kind {
        GenericSVGPaintKind::None => Some("none".into()),
        GenericSVGPaintKind::Color(paint) => Some(color(style.resolve_color(paint))),
        GenericSVGPaintKind::PaintServer(server) => {
            // Only something in the same drawing can be used, and the page calls it by its whole
            // address.
            let address = server.to_css_string();
            let (_, name) = address.trim_end_matches(['"', ')']).rsplit_once('#')?;
            Some(format!("url(#{name})"))
        },
        GenericSVGPaintKind::ContextFill => Some("context-fill".into()),
        GenericSVGPaintKind::ContextStroke => Some("context-stroke".into()),
    }
}

/// Hedgewren patch 33: the rule and the path of a `clip-path: path(…)`.
fn path_of_clip(node: ServoLayoutNode<'_>) -> Option<(String, String)> {
    let element = node.as_element()?;
    element.style_data()?;
    let style = element.element_data().styles.get_primary().cloned()?;
    let clip = &style.get_svg().clip_path;
    if !matches!(clip, ClipPath::Shape(..)) {
        return None;
    }
    let clip = clip.to_css_string();
    let (rule, rest) = clip.strip_prefix("path(")?.split_once('"')?;
    let (path, _) = rest.split_once('"')?;
    let rule = if rule.contains("evenodd") { "evenodd" } else { "nonzero" };
    Some((rule.into(), path.into()))
}

/// An empty box of the page that is in a drawing, as a picture.
struct PageBox {
    address: String,
    width: f32,
    height: f32,
}

/// Draws the box in a `<foreignObject>`, or `None` if there is more in it than one empty box. Words on
/// a page need a layout, which a drawing doesn't have, and a box without its words could cover others.
fn page_box(node: ServoLayoutNode<'_>) -> Option<PageBox> {
    let object = node.as_element()?;
    let is_space = |node: &ServoLayoutNode<'_>| {
        node.as_element().is_none() &&
            (!node.is_text_node() || node.text_content().trim().is_empty())
    };
    let mut children = node.dom_children().filter(|child| !is_space(child));
    let (inside, None) = (children.next()?, children.next()) else {
        return None;
    };
    if !inside.dom_children().all(|child| is_space(&child)) {
        return None;
    }
    let element = inside.as_element()?;
    // SAFETY: This only reads the name of the element.
    #[expect(unsafe_code)]
    let is_html = *unsafe { element.dangerous_style_element() }.namespace() == ns!(html);
    // These show something of their own.
    if !is_html || !["div", "span", "p", "section"].contains(&&**element.local_name()) {
        return None;
    }
    element.style_data()?;
    let style = element.element_data().styles.get_primary().cloned()?;
    if *style.get_display() == Display::None ||
        *style.get_visibility() != Visibility::Visible ||
        !style.get_box().transform.0.is_empty()
    {
        return None;
    }
    let length = |name: LocalName| {
        let value = object.attribute_as_str(&ns!(), &name)?.trim();
        let length: f32 = value.strip_suffix("px").unwrap_or(value).parse().ok()?;
        (length.is_finite() && length > 0.).then_some(length)
    };
    let (width, height) = (length(local_name!("width"))?, length(local_name!("height"))?);
    let used = |size: &Size, whole: f32| match size {
        Size::LengthPercentage(length) => {
            Some(length.0.to_used_value(Au::from_f32_px(whole)).to_f32_px())
        },
        _ => None,
    };
    let width = used(style.get_width(), width).unwrap_or(width);
    let height = used(style.get_height(), height)?;
    let picture = empty_box::draw(&style, LayoutSize::new(width, height))?;
    Some(PageBox {
        address: png_as_address(picture.width, picture.height, &picture.points)?,
        width,
        height,
    })
}

struct Writer<'dom, 'a> {
    root: ServoLayoutNode<'dom>,
    context: &'a SharedStyleContext<'a>,
    resolver: &'a ImageResolver,
    late: &'a Mutex<Late>,
    source: String,
    /// The names of everything in the drawing, and of what a `<use>` in it shows.
    names: FxHashSet<Atom>,
    wanted: Vec<Atom>,
    /// How many boxes of the page are in the drawing.
    boxes: usize,
}

enum Step<'dom> {
    Start(ServoLayoutNode<'dom>, Inherited),
    End(LocalName),
}

/// Whether `fill` and `stroke` come from a `currentColor`. An element with a `color` of its own means
/// that one then, but `resvg` takes the colour from where the word is.
type Inherited = [bool; 2];

type Attribute<'source> = (&'source str, Cow<'source, str>);

impl<'dom, 'a> Writer<'dom, 'a> {
    fn new(root: ServoLayoutNode<'dom>, context: &'a LayoutContext<'a>) -> Self {
        Self {
            root,
            context: &context.style_context,
            resolver: &context.image_resolver,
            late: &context.image_resolver.late,
            source: String::new(),
            names: FxHashSet::default(),
            wanted: Vec::new(),
            boxes: 0,
        }
    }

    /// Writes the drawing, and what it shows from other drawings of the page.
    fn write(mut self) -> String {
        self.write_part(self.root, /* is_copy = */ false);
        // A copy can want others.
        let mut copies = 0;
        let mut index = 0;
        while let Some(name) = self.wanted.get(index).cloned() {
            index += 1;
            if copies == MOST_COPIES || self.names.contains(&name) {
                continue;
            }
            if let Some(node) = find(self.root, &name) {
                copies += 1;
                self.write_part(node, /* is_copy = */ true);
            } else {
                self.late.lock().add(name.clone(), self.root.opaque());
            }
            self.names.insert(name);
        }
        self.source.push_str("</svg>");
        self.source
    }

    fn write_part(&mut self, part: ServoLayoutNode<'dom>, is_copy: bool) {
        let start = self.source.len();
        let mut steps = vec![Step::Start(part, [false; 2])];
        while let Some(step) = steps.pop() {
            if is_copy && self.source.len() - start > LONGEST_COPY {
                self.source.truncate(start);
                return;
            }
            match step {
                Step::Start(node, _) if node.is_text_node() => {
                    escape(&node.text_content(), &mut self.source);
                },
                Step::Start(node, inherited) => {
                    let Some(element) = node.as_element() else {
                        continue;
                    };
                    if is_page_part(&element) &&
                        self.boxes < MOST_BOXES &&
                        let Some(page_box) = page_box(node)
                    {
                        self.boxes += 1;
                        self.write_tag(node, &element, is_copy, inherited, Some(page_box));
                        self.source.push_str("</image>");
                        continue;
                    }
                    if !is_drawn(&element) {
                        continue;
                    }
                    let inherited = self.write_tag(node, &element, is_copy, inherited, None);
                    // Everything else goes in front of the end of the drawing.
                    if node != self.root {
                        steps.push(Step::End(element.local_name().clone()));
                    }
                    let first = steps.len();
                    steps.extend(node.dom_children().map(|child| Step::Start(child, inherited)));
                    steps[first..].reverse();
                },
                Step::End(name) => {
                    self.source.push_str("</");
                    self.source.push_str(&name);
                    self.source.push('>');
                },
            }
        }
        // Colours, gradients and clips can name a part of another drawing too. It doesn't matter
        // whether an attribute or a style sheet said so, so this reads what was written.
        for after in self.source[start..].split("url(").skip(1) {
            let after = after.trim_start_matches(' ').trim_start_matches("&quot;");
            if let Some(name) = after.trim_start_matches('\'').strip_prefix('#') {
                let end = name.find([')', '&', '\'']).unwrap_or(name.len());
                self.wanted.push(Atom::from(&name[..end]));
            }
        }
    }

    fn write_tag(
        &mut self,
        node: ServoLayoutNode<'dom>,
        element: &ServoLayoutElement<'dom>,
        is_copy: bool,
        inherited: Inherited,
        page_box: Option<PageBox>,
    ) -> Inherited {
        let mut names: Vec<LocalName> = Vec::new();
        // SAFETY: This only reads the names of the attributes.
        #[expect(unsafe_code)]
        unsafe { element.dangerous_style_element() }.each_attr_name(|name| {
            if is_useful(name) && !names.contains(name) {
                names.push(name.0.clone());
            }
        });
        let mut attributes: Vec<Attribute<'_>> = Vec::with_capacity(names.len() + 4);
        for name in &names {
            let mut value = element.attribute_as_str(&ns!(), name);
            // Many websites still use the older `xlink:href`.
            if value.is_none() && *name == local_name!("href") {
                value = element.attribute_as_str(&ns!(xlink), name);
            }
            let Some(value) = value else {
                continue;
            };
            if *name == local_name!("href") &&
                &**element.local_name() == "image" &&
                let Some(picture) = self.picture(value)
            {
                attributes.push((name, picture.to_string().into()));
                continue;
            }
            let part = || value.trim().strip_prefix('#').map(Atom::from);
            match *name {
                local_name!("id") => _ = self.names.insert(Atom::from(value)),
                local_name!("href") if *element.local_name() == local_name!("use") => {
                    self.wanted.extend(part());
                },
                // A gradient or a pattern can take over another one.
                local_name!("href")
                    if matches!(
                        &**element.local_name(),
                        "linearGradient" | "radialGradient" | "pattern"
                    ) =>
                {
                    self.wanted.extend(part());
                },
                _ => {},
            }
            attributes.push((name, value.into()));
        }
        if let Some(value) = element.attribute_as_str(&ns!(xml), &local_name!("space")) {
            attributes.push(("xml:space", value.into()));
        }
        // What the page says about the place that a copy comes from doesn't count here.
        let styled = (!is_copy).then_some(node);
        let inherited = self.style(styled, node == self.root, inherited, &mut attributes);
        // Hedgewren patch 33
        if node != self.root && let Some((rule, path)) = styled.and_then(path_of_clip) {
            self.write_clip(&rule, &path, &mut attributes);
        }

        let mut name = &**element.local_name();
        if let Some(PageBox {
            address,
            width,
            height,
        }) = page_box
        {
            name = "image";
            attributes.retain(|(name, _)| !["width", "height", "href"].contains(name));
            attributes.extend([
                ("width", width.to_string().into()),
                ("height", height.to_string().into()),
                ("preserveAspectRatio", "none".into()),
                ("href", address.into()),
            ]);
        }

        self.source.push('<');
        self.source.push_str(name);
        for (name, value) in attributes {
            self.source.push(' ');
            self.source.push_str(name);
            self.source.push_str("=\"");
            escape(&value, &mut self.source);
            self.source.push('"');
        }
        self.source.push('>');
        inherited
    }

    /// Hedgewren patch 33: `resvg` only cuts to a `<clipPath>`, not to a `path()` of a style sheet.
    /// The path counts from the corner of the drawing, and not from the one of the element.
    fn write_clip(&mut self, rule: &str, path: &str, attributes: &mut Vec<Attribute<'_>>) {
        let name = format!("hedgewren-clip-{}", self.names.len());
        self.source.push_str("<clipPath id=\"");
        self.source.push_str(&name);
        self.source.push_str("\"><path clip-rule=\"");
        self.source.push_str(rule);
        self.source.push_str("\" d=\"");
        escape(path, &mut self.source);
        self.source.push_str("\"/></clipPath>");
        let words = format!("clip-path:url(#{name}) !important;");
        self.names.insert(Atom::from(name));
        match attributes.iter_mut().find(|(name, _)| *name == "style") {
            Some((_, value)) => *value = format!("{words}{value}").into(),
            None => attributes.push(("style", words.into())),
        }
    }

    /// The picture of another file that an `<image>` shows, once it has arrived. The layout asks
    /// for it as for a background, and draws the box again when it is there.
    fn picture(&self, address: &str) -> Option<Arc<str>> {
        // Nothing, or a name in this drawing, would be the address of the page itself.
        let address = address.trim();
        if address.is_empty() || address.starts_with('#') {
            return None;
        }
        let url = ServoUrl::parse_with_base(Some(&self.resolver.url), address).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        if let Some(known) = self.resolver.pictures.lock().known.get(&url) {
            return Some(known.clone());
        }
        let Some(Image::Raster(image)) = self.resolver.get_or_request_drawing(
            self.root.opaque(),
            url.clone(),
            LayoutImageDestination::BoxTreeConstruction,
            InternalRequest::No,
        ) else {
            return None;
        };
        let picture: Arc<str> = as_address(&image)?.into();
        let mut pictures = self.resolver.pictures.lock();
        if pictures.bytes + picture.len() > MOST_PICTURE_BYTES {
            *pictures = Pictures::default();
        }
        pictures.bytes += picture.len();
        pictures.known.insert(url, picture.clone());
        Some(picture)
    }

    fn style(
        &self,
        node: Option<ServoLayoutNode<'dom>>,
        is_root: bool,
        mut inherited: Inherited,
        attributes: &mut Vec<Attribute<'_>>,
    ) -> Inherited {
        let own_style = node.and_then(|node| {
            let element = node.as_element()?;
            element.style_data()?;
            element.element_data().styles.get_primary().cloned()
        });
        let is_on_page = own_style.is_some();
        let style = own_style.unwrap_or_else(|| self.root.style(self.context));
        let mut words = String::new();

        // `resvg` knows neither variables nor all the ways to name a colour.
        for (name, value) in attributes.iter_mut() {
            if COLORS.contains(name) &&
                value.contains('(') &&
                !["url(", "rgb", "hsl"].iter().any(|known| value.starts_with(known)) &&
                let Some(known) = self.read_color(value, &style)
            {
                *value = known.into();
            }
        }

        if is_on_page {
            let is_set = self.set_by_style_sheets(&style);
            let has_color = is_set[0];
            let usual = self.context.stylist.device().default_computed_values();
            let needs_font = is_root && has_text(self.root);
            for (property, is_set) in PROPERTIES.iter().zip(is_set) {
                // An element of the page already gets the ones that nobody inherits.
                if is_root && (!property.is_inherited || property.is_font && !needs_font) {
                    continue;
                }
                let attribute = attributes.iter().find(|(name, _)| *name == property.name);
                let inherited = match property.id {
                    LonghandId::Fill => Some((&mut inherited[0], style.get_fill())),
                    LonghandId::Stroke => Some((&mut inherited[1], style.get_stroke())),
                    _ => None,
                };
                if let Some((inherited, paint)) = inherited {
                    if is_set || is_root && attribute.is_none() {
                        *inherited = matches!(
                            &paint.kind,
                            GenericSVGPaintKind::Color(color) if color.is_currentcolor()
                        );
                    } else if let Some((_, value)) = attribute {
                        *inherited = value.trim().eq_ignore_ascii_case("currentcolor");
                    } else if *inherited && has_color {
                        words.push_str(property.name);
                        words.push(':');
                        words.push_str(&color(*style.get_color()));
                        words.push_str(" !important;");
                        continue;
                    }
                }
                let is_said = is_set ||
                    is_root &&
                        attribute.is_none() &&
                        // `resvg` starts with another font than a page.
                        (property.is_font || (property.value)(&style) != (property.value)(usual));
                if is_said && let Some(value) = (property.value)(&style) {
                    words.push_str(property.name);
                    words.push(':');
                    words.push_str(&value);
                    words.push_str(" !important;");
                }
            }
        }

        if is_root {
            let mut set = |name: &'static str, value: Cow<'static, str>| {
                attributes.retain(|(other, _)| *other != name);
                attributes.push((name, value));
            };
            // Without this, a drawing that has another shape than its place gets stretched, and
            // one without a `viewBox` has the wrong size.
            if let Some((width, height)) = size(&style) {
                set("width", width.to_string().into());
                set("height", height.to_string().into());
            }
            set("xmlns", "http://www.w3.org/2000/svg".into());
        }

        if !words.is_empty() {
            match attributes.iter_mut().find(|(name, _)| *name == "style") {
                // For `resvg`, the first one that is important counts.
                Some((_, value)) => *value = format!("{words}{value}").into(),
                None => attributes.push(("style", words.into())),
            }
        }
        inherited
    }

    /// Which of [`PROPERTIES`] a style sheet, the `style` attribute or an animation says something
    /// about. The others come from the attributes of the drawing, which Servo doesn't look at.
    fn set_by_style_sheets(&self, style: &ComputedValues) -> [bool; PROPERTIES.len()] {
        let mut is_set = [false; PROPERTIES.len()];
        let Some(rules) = &style.rules else {
            return is_set;
        };
        for rule in rules.self_and_ancestors() {
            let Some(source) = rule.style_source() else {
                continue;
            };
            let block = source.read(rule.cascade_level().guard(&self.context.guards));
            for (is_set, property) in is_set.iter_mut().zip(PROPERTIES) {
                *is_set |= block.contains(PropertyDeclarationId::Longhand(property.id));
            }
        }
        is_set
    }

    fn read_color(&self, value: &str, style: &ComputedValues) -> Option<String> {
        let mut value = value.to_owned();
        for _ in 0..MOST_VARIABLES {
            let Some(start) = value.find("var(") else {
                break;
            };
            let inside = &value[start + 4..];
            let mut depth = 1;
            let end = inside.find(|letter| {
                depth += match letter {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                depth == 0
            })?;
            let (name, instead) = match inside[..end].split_once(',') {
                Some((name, instead)) => (name, Some(instead.trim())),
                None => (&inside[..end], None),
            };
            let name = Name::from(name.trim().strip_prefix("--")?);
            let known = style.computed_value_to_string(PropertyDeclarationId::Custom(&name));
            let known = match known.trim() {
                "" => instead?.to_owned(),
                known => known.to_owned(),
            };
            value.replace_range(start..start + 4 + end + 1, &known);
        }
        if value.trim() == "none" {
            return Some("none".into());
        }
        let device = self.context.stylist.device();
        let page = ServoUrl::parse("about:blank").ok()?.into_url().into();
        let parser = ParserContext::new(
            Origin::Author,
            &page,
            None,
            ParsingMode::DEFAULT,
            device.quirks_mode(),
            /* namespaces = */ Default::default(),
            None,
            None,
            /* attr_taint = */ Default::default(),
        );
        let known = Color::parse_and_compute(&parser, &mut Parser::new(&value), Some(device)).ok()?;
        Some(color(style.resolve_color(&known)))
    }
}

/// The font of the page only matters to a drawing with words in it.
fn has_text(drawing: ServoLayoutNode<'_>) -> bool {
    let mut coming = vec![drawing];
    while let Some(node) = coming.pop() {
        if node
            .as_element()
            .is_some_and(|element| *element.local_name() == local_name!("text"))
        {
            return true;
        }
        coming.extend(node.dom_children());
    }
    false
}

/// Whether `resvg` may see an attribute. One that XML doesn't know, such as `@click`, makes it refuse
/// the drawing. The others are left out, so that a drawing stays the same when a script changes them.
fn is_useful(name: &str) -> bool {
    let is_for_scripts = ["data-", "aria-", "on", "xmlns"]
        .iter()
        .any(|start| name.starts_with(start));
    is_name(name) && !is_for_scripts
}

fn is_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') &&
        name.chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter))
}

/// Whether this puts a part of a page into a drawing.
fn is_page_part(element: &ServoLayoutElement<'_>) -> bool {
    // SAFETY: This only reads the name of the element.
    #[expect(unsafe_code)]
    let is_svg = *unsafe { element.dangerous_style_element() }.namespace() == ns!(svg);
    is_svg && &**element.local_name() == "foreignObject"
}

/// Whether `resvg` may see an element. Some programs that make drawings leave notes of their own in
/// them, such as `<sodipodi:namedview>`.
fn is_drawn(element: &ServoLayoutElement<'_>) -> bool {
    // SAFETY: This only reads the name of the element.
    #[expect(unsafe_code)]
    let is_svg = *unsafe { element.dangerous_style_element() }.namespace() == ns!(svg);
    let is_note = ["script", "foreignObject", "metadata", "title", "desc"];
    is_svg && is_name(element.local_name()) && !is_note.contains(&&**element.local_name())
}

/// How big the drawing is, if its style says so without looking at anything else.
fn size(style: &ComputedValues) -> Option<(f32, f32)> {
    let length = |size: &Size| match size {
        Size::LengthPercentage(length) => length.0.to_length().map(|length| length.px()),
        _ => None,
    };
    let (mut width, mut height) = (
        length(style.get_width())?,
        length(style.get_height())?,
    );
    if *style.get_box_sizing() == style::computed_values::box_sizing::T::BorderBox {
        let padding = style.get_padding();
        let border = style.get_border();
        let part = |length: &style::values::computed::NonNegativeLengthPercentage| {
            length.0.to_length().map(|length| length.px())
        };
        width -= part(&padding.padding_left)? +
            part(&padding.padding_right)? +
            border.border_left_width.0.to_f32_px() +
            border.border_right_width.0.to_f32_px();
        height -= part(&padding.padding_top)? +
            part(&padding.padding_bottom)? +
            border.border_top_width.0.to_f32_px() +
            border.border_bottom_width.0.to_f32_px();
    }
    (width > 0. && height > 0.).then_some((width, height))
}
