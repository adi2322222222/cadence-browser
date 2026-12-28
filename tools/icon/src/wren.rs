//! The shape of the wren: one circle, from which only the tail and the beak come out. Everything is
//! in a square of 512 by 512, and y goes down.

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Error, Options, Tree};

pub const WIDE: f64 = 512.0;
/// The middle and the radius of the body, and of the head.
pub const BODY: [f64; 3] = [240.0, 284.0, 225.0];
pub const HEAD: [f64; 3] = [309.0, 228.0, 131.0];

/// The tail up to its end and back down to the neck. A small icon has a wider one, or it would be
/// nothing but its line.
const TAIL: &str = "C14 190 34 98 84 20Q92 10 97 22C100 104 122 176 156 200Q177 215 184 192";
const WIDE_TAIL: &str =
    "C14 184 28 92 80 16Q92 0 106 14Q112 22 112 36C116 116 132 180 160 202Q178 214 184 192";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Back,
    Wing,
    Breast,
    Beak,
    /// The white stripe over the eye, by which someone knows a wren.
    Stripe,
    Eye,
    /// The light in the eye.
    Light,
    /// The dark line around the bird.
    Line,
}

/// How many parts `print` draws. The others are single dots, which `print.rs` sets.
pub const DRAWN: [Part; 5] = [Part::Back, Part::Wing, Part::Breast, Part::Beak, Part::Stripe];

/// What is larger in a small icon.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub has_wide_tail: bool,
    /// How much wider the stripe is, above and below.
    pub stripe: [f64; 2],
    pub beak: f64,
}

/// Which part is at each place, in rows of `size`.
pub fn parts(shape: &Shape, size: u32) -> Result<Vec<Option<Part>>, Error> {
    let tree = Tree::from_str(&svg(shape), &Options::default())?;
    let mut picture = Pixmap::new(size, size).expect("a size that isn't 0");
    let scale = size as f32 / WIDE as f32;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut picture.as_mut());
    // The amount of red says which part it is.
    let part = |red: u8| DRAWN.get(usize::from(red).checked_sub(1)?).copied();
    Ok(picture.pixels().iter().map(|pixel| part(pixel.red())).collect())
}

fn svg(shape: &Shape) -> String {
    let tail = if shape.has_wide_tail { WIDE_TAIL } else { TAIL };
    let [above, below] = shape.stripe;
    let (top, bottom) = (106.0 - above, 156.0 + below);
    let (top_back, bottom_back) = (top - 12.0, bottom - 6.0);
    let (upper, lower) = (154.0 - shape.beak, 243.0 + shape.beak);
    let [back, wing, breast, beak, stripe] =
        std::array::from_fn(|index| format!("fill=\"#{:02x}0000\"", index + 1));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" shape-rendering="crispEdges">
<clipPath id="bird" shape-rendering="crispEdges"><path d="M15 284{tail}A131 131 0 0 1 436 196C443 226 465 238 465 284A225 225 0 0 1 15 284Z"/></clipPath>
<path d="M415 {upper}Q466 170 504 199Q511 205 503 211Q470 229 420 {lower}Z" {beak}/>
<g clip-path="url(#bird)">
<rect width="512" height="512" {back}/>
<path d="M470 226C398 226 336 246 320 310C300 390 200 440 40 440L60 530H530V226Z" {breast}/>
<path d="M0 246C66 330 200 338 328 264C340 396 226 494 84 468C30 430 0 340 0 246Z" {wing}/>
<path d="M427 208C390 {top} 262 {top_back} 200 208C264 {bottom_back} 364 {bottom} 427 208Z" {stripe}/>
</g>
</svg>"##
    )
}
