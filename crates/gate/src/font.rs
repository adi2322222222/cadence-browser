//! Fonts of websites, before the painter gets them.
//!
//! The painter works in the browser process and hands fonts to Windows, which reads them with old and
//! complicated code. The page process has cleaned a font by then. But a page that was taken over sends
//! what it wants, so the browser cleans it once more.

/// The biggest font that a website may use. The biggest ones hold all characters of Chinese and have
/// about 20 million bytes.
const MOST_BYTES: usize = 40_000_000;

/// Returns a copy of the font that has nothing in it but what a font needs, or `None` if something
/// about it is wrong.
///
/// Page processes send the fonts already unpacked. So this takes no packed ones and no collections,
/// and none of the code that unpacks them ever sees something from a page.
pub fn clean_font(font: &[u8]) -> Option<Vec<u8>> {
    if font.len() > MOST_BYTES {
        return None;
    }
    // The page process shares this memory and can still change it. Nobody can change the copy.
    let font = font.to_vec();
    let is_plain = matches!(font.get(..4)?, b"\0\x01\0\0" | b"OTTO" | b"true");
    if is_plain { fontsan::process(&font).ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: &[u8] = include_bytes!("../../shell/fonts/AtkinsonHyperlegibleNext.ttf");

    #[test]
    fn a_clean_font_stays_as_it_is() {
        let clean = clean_font(FONT).expect("a good font");
        assert_eq!(clean_font(&clean).as_ref(), Some(&clean));
    }

    #[test]
    fn a_broken_font_gets_no_further() {
        // Where the first table starts, and how long it is.
        for place in [20, 24] {
            let mut font = FONT.to_vec();
            font[place..place + 4].copy_from_slice(&[0x7f, 0xff, 0xff, 0xf0]);
            assert!(clean_font(&font).is_none(), "{place}");
        }
        for length in [0, 3, 4, 12, 200, FONT.len() / 2] {
            assert!(clean_font(&FONT[..length]).is_none(), "{length}");
        }
    }

    #[test]
    fn packed_fonts_and_collections_are_refused() {
        for start in [b"wOFF", b"wOF2", b"ttcf"] {
            let mut font = FONT.to_vec();
            font[..4].copy_from_slice(start);
            assert!(clean_font(&font).is_none());
        }
    }

    /// What passes once passes again unchanged, whatever a page put into the font.
    #[test]
    fn nothing_is_left_to_clean() {
        let mut chance: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |end: usize| {
            chance ^= chance << 13;
            chance ^= chance >> 7;
            chance ^= chance << 17;
            chance as usize % end
        };
        let mut passed = 0;
        for _ in 0..300 {
            let mut font = FONT.to_vec();
            for _ in 0..=next(4) {
                let place = next(font.len());
                font[place] = next(256) as u8;
            }
            let Some(clean) = clean_font(&font) else {
                continue;
            };
            passed += 1;
            assert_eq!(clean_font(&clean), Some(clean));
        }
        assert!(passed > 0);
    }
}
