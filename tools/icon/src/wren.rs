//! The shapes of the icon: a wren that sings on a hedge, in front of the rising sun. Everything is in
//! a square of 256 by 256, and y goes down.

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Error, Options, Tree};

pub const WIDE: f64 = 256.0;
/// The middle and the radius of the round picture.
pub const DISC: [f64; 3] = [128.0, 128.0, 122.0];

/// The wren with its beak open and both legs.
const LARGE: &str = "\
    M141.1 216.8C141.8 216.1 141.8 215.8 141.8 214.5C141.7 212.7 139.8 182.5 139.6 180.6\
    L139.5 179.4L140.9 178.4C146.8 174.3 154.4 166.5 159.3 159.7\
    C165.3 151.3 180.8 118.7 184.1 107.6C185.7 102.3 185.5 102.4 193.6 101.7\
    C199.8 101.2 213.6 98.4 214.1 97.7C214.4 97.1 213.5 96.7 201.9 93\
    C184.8 87.5 185.3 88.4 196.6 82.7C204.4 78.8 224.8 66.4 224.8 65.6\
    C224.8 64.9 224 65 203.1 68.1C177.6 71.9 179.5 71.9 175.9 68.8\
    C165.1 59.4 149.9 59 137 67.6C132.6 70.5 129.6 73.3 122.1 81.4\
    C113.5 90.7 108.7 94.8 98.6 101.7C88.7 108.3 83.5 109.1 78.6 104.7\
    C76 102.3 75 100.4 64.6 78.1C54.5 56.4 54.2 55.9 52.9 55.6C52 55.4 37.7 60.8 36.7 61.6\
    C35.6 62.7 35.5 62.1 45 94.5C55.7 131.3 55.6 130.9 57.1 146.4\
    C57.9 154.4 58 154.6 60.5 160.1C61.6 162.4 63.3 166.3 64.3 168.7\
    C71.2 186.1 82.7 193.5 102 192.9C106.7 192.8 106.7 192.8 106.6 193.3\
    C105.8 196.8 103 212.2 103 213C103 215.1 105.4 216.3 107 214.8\
    C107.7 214.1 107.8 213.8 110.3 203.2C111.6 197.3 112.8 192.2 112.9 192\
    C113 191.7 114.1 191.3 116.2 190.7C121 189.3 124.2 188.1 129.2 185.6\
    C131.7 184.3 133.7 183.4 133.7 183.6C133.7 184.2 136.8 215.2 136.9 215.7\
    C137.3 217.5 139.8 218.2 141.1 216.8Z";
/// The same, but with thicker legs and a larger beak.
const MIDDLE: &str = "\
    M141.5 218.2C143.4 217 143.4 218.1 141.6 196L140.2 178.9L140.8 178.5\
    C147.9 173.6 156.4 164.4 161.4 156.5C168.3 145.6 180.3 120.8 183.7 110.4\
    C185.6 104.8 184.2 105.4 202.1 102.4C209.8 101.1 216.1 100 216.2 99.9\
    C216.7 99.4 214.9 98.6 204.1 94.4C191.1 89.3 191.4 89.5 191.2 88.7\
    C190.9 87.8 192 87 210.5 74.9C220.5 68.4 228.7 62.8 228.9 62.6\
    C229.5 61.7 228.3 61.8 204.7 65.5C175.8 70.1 178 70 173.6 66.9\
    C163.8 60 151.6 59.5 140 65.5C134.4 68.4 130.1 72 122.2 80.4\
    C113.1 90.1 109.7 93.2 100.8 99.9C88.8 108.9 82.8 109.7 77.4 103.1\
    C75.6 100.8 74.8 99.1 65.5 77.2C56.8 56.6 56.4 55.9 55.1 55.6\
    C54.4 55.4 34.8 60.8 33.8 61.4C32.3 62.4 31.8 60.6 42.1 96.1\
    C53.1 134.6 53.4 135.4 55 148.1C55.4 151 56.1 152.6 58.6 156\
    C61.2 159.5 62 161.2 64 167.3C69.8 184.8 81.5 193 100.6 193\
    C103.5 193 104.5 193.1 104.5 193.3C104.5 193.5 103.8 198 103 203.3\
    C101.4 213.7 101.4 214 102.5 215.4C104.2 217.4 107.6 217 108.7 214.6\
    C109 214 109.7 210.2 110.7 203.2C111.6 197.5 112.4 192.6 112.5 192.3\
    C112.6 191.8 113.1 191.6 115.6 190.9C121 189.4 125.5 187.6 130.5 185\
    C131.8 184.3 132.9 183.8 132.9 183.8C132.9 183.9 133.6 191.1 134.3 199.9\
    C135.6 216.9 135.6 217 137 218.1C138.3 219 140.1 219 141.5 218.2Z";
/// With a closed beak and one leg, because of an open one only single dots would be left.
const SMALL: &str = "\
    M123.8 210.7C125.2 210.3 127.3 208.2 127.7 206.8C127.9 206.1 128 202.2 128 192.5\
    L128 179.1L130.9 177.5C147.5 168.3 155.8 157.6 165.5 133.2\
    C168.3 126.4 170.2 121.9 173.3 115.2C174.8 111.9 176.5 108 177 106.6\
    C178.2 103.7 178.3 103.5 179.5 103.1C180 102.9 180.7 102.4 181 102.1\
    C181.3 101.8 191.2 94.8 203 86.5C216.6 76.9 224.4 71.3 224.5 71\
    C224.6 70.3 224.9 70.4 199.8 69.5C172.9 68.6 174.7 68.8 170 65.3\
    C159.2 57.1 145.9 57 134.4 64.8C130.2 67.6 127.9 69.7 121.5 76.9\
    C114 85.3 110.9 88.2 104.9 92.3C91.7 101.3 86.2 102.9 82.4 99.1\
    C80.1 96.8 80.2 97.2 72.3 72.5C65.5 51.2 65.5 51 64.2 51C62.1 51 38.9 56.2 38.5 56.7\
    C37.8 57.6 37.4 56.1 46.3 89.1C56.9 128.7 56.3 126.1 57.2 136.9L57.7 142.8L59.1 146.2\
    C60.7 150.1 61 151.4 61.7 155.7C64.3 171 74.3 181.4 89.6 185\
    C96.8 186.6 107.9 186.2 114.8 184.2L116 183.8L116 194.8C116 207.4 116 207.2 117.9 209.1\
    C119.6 210.9 121.5 211.4 123.8 210.7Z";
/// Without legs, for the title bar.
const TINY: &str = "\
    M104.6 189.5C120 188.1 134.9 180.7 146.3 168.8C152.7 162.1 156.4 156.1 162 143.2\
    C163.1 140.7 164.9 136.5 166 133.9C167.1 131.3 169.8 125.6 171.9 121.2\
    C174 116.9 175.9 112.8 176.1 112.1C176.6 110.9 178.4 108.9 180.4 107.4\
    C180.8 107.1 190.9 100.9 202.8 93.6C217.9 84.4 224.4 80.3 224.5 80\
    C224.6 79.4 226.4 79.6 200.6 76.9C174.3 74.1 176.7 74.6 172.6 70.7\
    C165.4 63.9 158.9 61.1 150 61.1C137.7 61.1 129.8 66.1 116.8 82\
    C104.8 96.6 89.7 107.3 84.1 105.1C80.9 103.9 80.7 103.5 73.8 76.2\
    C67.4 51.5 67.6 52 66.2 52C64.2 52 36.9 58.2 36.5 58.7C35.8 59.6 35.3 57.3 44.7 97\
    C52.8 130.9 54.2 137.1 55 143C55.4 145.8 55.7 146.4 57.6 148.4\
    C60 151 60.6 152.6 61.2 157.4C63.9 178.5 81.6 191.6 104.6 189.5Z";

/// The wing is a leaf of the hedge.
const LEAF: &str = "M152 116C126 96 82 108 54 158C50 165 48 171 47 176C96 182 140 164 152 116Z";
const RIB: &str = "M150 118C122 130 86 146 46 177L49 178.5C88 150 124 134 151 121Z";
/// The white stripe over the eye, by which someone knows a wren.
const STRIPE: &str = "M187 78.3C170 65.6 144.6 63.5 125.6 84.7C144.6 73 165.8 72 184.9 83.6Z";
const MIDDLE_STRIPE: &str = "M192 76C172 58 144 55 122 80C144 71 166 72 187 87Z";
const HEDGE: &str = "M-10 206C40 188 90 194 134 198C180 202 220 196 266 184V266H-10Z";
/// In a small icon the hedge is straight, or it would have steps.
const FLAT_HEDGE: &str = "M-10 197H266V266H-10Z";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Sun,
    Bird,
    Wing,
    Rib,
    Stripe,
    Hedge,
}

const PARTS: [Part; 6] = [Part::Sun, Part::Bird, Part::Wing, Part::Rib, Part::Stripe, Part::Hedge];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Large,
    Middle { has_wing: bool },
    Small,
    Tiny,
}

/// Which part is at each place, in rows of `size`.
pub fn parts(shape: Shape, size: u32) -> Result<Vec<Part>, Error> {
    let tree = Tree::from_str(&svg(shape), &Options::default())?;
    let mut picture = Pixmap::new(size, size).expect("a size that isn't 0");
    let scale = size as f32 / WIDE as f32;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut picture.as_mut());
    // The amount of red says which part it is.
    Ok(picture.pixels().iter().map(|pixel| PARTS[usize::from(pixel.red())]).collect())
}

fn svg(shape: Shape) -> String {
    let (bird, stripe, hedge) = match shape {
        Shape::Large => (LARGE, STRIPE, HEDGE),
        Shape::Middle { .. } => (MIDDLE, MIDDLE_STRIPE, HEDGE),
        Shape::Small => (SMALL, "", FLAT_HEDGE),
        Shape::Tiny => (TINY, "", FLAT_HEDGE),
    };
    let leaf = match shape {
        Shape::Large | Shape::Middle { has_wing: true } => LEAF,
        _ => "",
    };
    let rib = if shape == Shape::Large { RIB } else { "" };
    let [_, on_bird, on_wing, on_rib, on_stripe, on_hedge] =
        PARTS.map(|part| format!("fill=\"#{:02x}0000\"", part as usize));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" shape-rendering="crispEdges">
<clipPath id="bird" shape-rendering="crispEdges"><path d="{bird}"/></clipPath>
<rect width="256" height="256" fill="#000000"/>
<path d="{bird}" {on_bird}/>
<g clip-path="url(#bird)"><path d="{leaf}" {on_wing}/><path d="{rib}" {on_rib}/><path d="{stripe}" {on_stripe}/></g>
<path d="{hedge}" {on_hedge}/>
</svg>"##
    )
}
