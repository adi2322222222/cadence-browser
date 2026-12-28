//! The wren: a round bird in one piece, with its tail up. Everything is in a square of 512 by 512.

/// The colours of one icon, each from light to dark.
pub struct Inks {
    /// The tail, the back and the head.
    pub back: [&'static str; 3],
    pub wing: [&'static str; 2],
}

pub const HEDGEWREN: Inks =
    Inks { back: ["#9BEF6B", "#22BF70", "#067A5E"], wing: ["#0C9F73", "#04473F"] };
pub const DEV: Inks =
    Inks { back: ["#FF9AD0", "#B14BE0", "#6A22B8"], wing: ["#7B34D6", "#2F0E70"] };

/// What changes with the size, so that a small icon isn't just a shrunk one.
pub struct Look {
    /// The middle of the eye and its radius.
    pub eye: [f64; 3],
    pub has_light: bool,
    /// How much wider the stripe over the eye is, above and below.
    pub brow: [f64; 2],
    /// How much larger the beak is.
    pub beak: f64,
}

/// The icon as an SVG.
pub fn drawing(inks: &Inks, look: &Look) -> String {
    let [back0, back1, back2] = inks.back;
    let [wing0, wing1] = inks.wing;
    let [x, y, radius] = look.eye;
    let light = if look.has_light {
        let (x, y, radius) = (x + radius / 3.0, y - radius * 0.36, radius / 3.0);
        format!(r##"<circle cx="{x:.1}" cy="{y:.1}" r="{radius:.1}" fill="#fff"/>"##)
    } else {
        String::new()
    };
    let [above, below] = look.brow;
    let (top, bottom) = (106.0 - above, 156.0 + below);
    let (upper, lower) = (154.0 - look.beak, 243.0 + look.beak);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
<defs>
<linearGradient id="back" gradientUnits="userSpaceOnUse" x1="70" y1="30" x2="390" y2="400"><stop stop-color="{back0}"/><stop offset=".45" stop-color="{back1}"/><stop offset="1" stop-color="{back2}"/></linearGradient>
<linearGradient id="wing" gradientUnits="userSpaceOnUse" x1="30" y1="250" x2="300" y2="470"><stop stop-color="{wing0}"/><stop offset="1" stop-color="{wing1}"/></linearGradient>
<linearGradient id="breast" gradientUnits="userSpaceOnUse" x1="430" y1="210" x2="230" y2="505"><stop stop-color="#FFF3CC"/><stop offset="1" stop-color="#FFBE3D"/></linearGradient>
<linearGradient id="beak" gradientUnits="userSpaceOnUse" x1="440" y1="175" x2="500" y2="230"><stop stop-color="#FFC845"/><stop offset="1" stop-color="#FF8A1F"/></linearGradient>
<filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="13"/></filter>
<clipPath id="bird"><path d="M14 284C14 190 34 98 84 20Q92 10 97 22C100 104 122 176 156 200Q177 215 184 192A131 131 0 0 1 436 196C443 226 466 238 466 284A226 226 0 0 1 14 284Z"/></clipPath>
<clipPath id="belly"><path d="M470 226C398 226 336 246 320 310C300 390 200 440 40 440L60 530H530V226Z"/></clipPath>
</defs>
<path d="M415 {upper:.1}Q466 170 504 199Q511 205 503 211Q470 229 420 {lower:.1}Z" fill="url(#beak)"/>
<g clip-path="url(#bird)">
<rect width="512" height="512" fill="url(#back)"/>
<g clip-path="url(#belly)">
<rect width="512" height="512" fill="url(#breast)"/>
<path d="M0 262C70 344 204 348 332 264C348 404 244 498 110 498C40 440 0 340 0 262Z" fill="#B45309" opacity=".5" filter="url(#soft)"/>
</g>
<path d="M0 246C66 330 200 338 328 264C340 396 226 494 84 468C30 430 0 340 0 246Z" fill="url(#wing)"/>
</g>
<path d="M427 208C390 {top:.1} 262 {top_back:.1} 200 208C264 {bottom_back:.1} 364 {bottom:.1} 427 208Z" fill="#fff"/>
<circle cx="{x:.1}" cy="{y:.1}" r="{radius:.1}" fill="#14161A"/>{light}
</svg>
"##,
        top_back = top - 12.0,
        bottom_back = bottom - 6.0,
    )
}
