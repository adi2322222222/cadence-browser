//! Which page a click belongs to, when some frames let the pointer through.
//!
//! The painter lists everything under the pointer, from top to bottom. A page puts two marks around
//! a frame with `pointer-events: none`, and what lies between them doesn't count.

/// A frame begins here that the pointer goes through. The same number is in the display list of
/// `servo-layout` (`over_frames.rs`).
const START: u16 = 1;
/// And here it ends.
const END: u16 = 2;

/// Something under the pointer: its page, and what that page wrote on it.
pub type Under<P> = (P, (u64, u16));

/// Leaves out the frames that the pointer goes through. A page can only hide its own frames: the end
/// has to come from the same page as the start.
pub fn without_open_frames<P: Copy + Eq, T>(
    items: Vec<T>,
    under: impl Fn(&T) -> Under<P>,
) -> Vec<T> {
    let mut wanted = None;
    let mut stays = Vec::with_capacity(items.len());
    for item in items {
        let (page, (name, mark)) = under(&item);
        match wanted {
            Some(end) if end == (page, name) && mark == END => wanted = None,
            Some(_) => {}
            None if mark == START => wanted = Some((page, name)),
            None if mark == END => {}
            None => stays.push(item),
        }
    }
    stays
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(items: &[Under<char>]) -> String {
        let left = without_open_frames(items.to_vec(), |item| *item);
        left.into_iter().map(|(page, _)| page).collect()
    }

    #[test]
    fn the_pointer_goes_through_open_frames_to_what_is_below() {
        let plain = |page| (page, (0, 0));
        assert_eq!(left(&[plain('b'), plain('a')]), "ba");
        // An open frame with a frame of its own, over another frame.
        let items = [
            ('a', (7, START)),
            plain('c'),
            ('b', (9, START)),
            plain('d'),
            ('b', (9, END)),
            plain('b'),
            ('a', (7, END)),
            plain('e'),
            plain('a'),
        ];
        assert_eq!(left(&items), "ea");
    }

    #[test]
    fn a_page_cannot_hide_what_belongs_to_another_page() {
        let items =
            [('a', (3, START)), ('b', (3, END)), ('b', (0, 0)), ('a', (3, END)), ('a', (0, 0))];
        assert_eq!(left(&items), "a");
    }
}
