//! Whose pictures and fonts the painter holds.
//!
//! All tabs share one painter, which tells everything that it holds apart by numbers. Servo counts
//! them up. So a hacked page could guess the number of a picture in another tab and swap it, or a
//! font, and then a text there says something else.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Picture,
    Font,
    /// A font in one size.
    FontSize,
}

/// Something that a painter holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Drawing {
    pub kind: Kind,
    pub painter: u32,
    pub number: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// Somebody got the number, and has not used it.
    Nobody,
    /// All pages may show it, and none may change it.
    Browser,
    PageProcess(u64),
}

static OWNERS: LazyLock<Mutex<HashMap<Drawing, Owner>>> = LazyLock::new(Mutex::default);

fn owners() -> MutexGuard<'static, HashMap<Drawing, Owner>> {
    OWNERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the number for something new. Nobody can guess it, and nobody can use a number that
/// didn't come from here.
pub fn new_number(kind: Kind, painter: u32) -> u32 {
    let mut owners = owners();
    loop {
        // The first part of such a name is nothing but chance.
        let (number, ..) = Uuid::new_v4().as_fields();
        if let Entry::Vacant(entry) = owners.entry(Drawing { kind, painter, number }) {
            entry.insert(Owner::Nobody);
            return number;
        }
    }
}

/// Notes that this is a font of the computer. All pages use the same one.
pub fn share_font(font: Drawing) {
    owners().insert(font, Owner::Browser);
}

/// Notes that `size` is a size of `font`, so that nobody may change it either if all pages use the
/// font.
pub fn share_size(size: Drawing, font: Drawing) {
    let mut owners = owners();
    if owners.get(&font) == Some(&Owner::Browser) {
        owners.insert(size, Owner::Browser);
    }
}

/// What one page process gave to the painter and didn't take back.
pub struct Drawings(u64);

impl Drawings {
    #[expect(clippy::new_without_default, reason = "each one is somebody else's")]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    fn owner(&self) -> Owner {
        Owner::PageProcess(self.0)
    }

    /// Whether the process may give this to the painter. From then on, it belongs to the process.
    pub fn add(&self, drawing: Drawing) -> bool {
        match owners().get_mut(&drawing) {
            Some(owner) if *owner == Owner::Nobody => {
                *owner = self.owner();
                true
            }
            owner => owner.is_some_and(|owner| *owner == self.owner()),
        }
    }

    /// Whether the process may change this.
    pub fn has(&self, drawing: Drawing) -> bool {
        owners().get(&drawing) == Some(&self.owner())
    }

    /// Whether the process may take this back. Then it belongs to nobody, and is gone.
    pub fn remove(&self, drawing: Drawing) -> bool {
        let mut owners = owners();
        let has = owners.get(&drawing) == Some(&self.owner());
        if has {
            owners.remove(&drawing);
        }
        has
    }

    /// Removes and returns everything that is left.
    pub fn take(&self) -> Vec<Drawing> {
        let owner = self.owner();
        owners().extract_if(|_, other| *other == owner).map(|(drawing, _)| drawing).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(kind: Kind) -> Drawing {
        Drawing { kind, painter: 1, number: new_number(kind, 1) }
    }

    #[test]
    fn a_process_changes_only_its_own_drawings() {
        let (bank, hacked) = (Drawings::new(), Drawings::new());
        let picture = new(Kind::Picture);
        assert!(!bank.has(picture));
        assert!(bank.add(picture) && bank.add(picture) && bank.has(picture));
        assert!(!hacked.add(picture) && !hacked.has(picture) && !hacked.remove(picture));
        assert!(bank.remove(picture));
        assert!(!bank.has(picture) && !bank.remove(picture) && !hacked.add(picture));
    }

    #[test]
    fn nobody_claims_a_number_before_it_is_given_out() {
        let made_up = Drawing { kind: Kind::Font, painter: 2, number: 1 };
        assert!(!Drawings::new().add(made_up));
        // The same number for a font is a different thing.
        let picture = new(Kind::Picture);
        assert!(!Drawings::new().add(Drawing { kind: Kind::Font, ..picture }));
        assert!(!Drawings::new().add(Drawing { painter: 9, ..picture }));
    }

    #[test]
    fn numbers_are_not_counted_up() {
        let numbers = [(); 4].map(|()| new_number(Kind::Picture, 3));
        assert!(numbers.windows(2).any(|pair| pair[0].abs_diff(pair[1]) > 1000), "{numbers:?}");
    }

    #[test]
    fn nobody_changes_the_fonts_of_the_computer() {
        let page = Drawings::new();
        let [font, size, own_font, own_size] =
            [Kind::Font, Kind::FontSize, Kind::Font, Kind::FontSize].map(new);
        share_font(font);
        share_size(size, font);
        assert!(!page.add(font) && !page.add(size) && !page.remove(size));
        assert!(page.add(own_font));
        share_size(own_size, own_font);
        assert!(page.add(own_size));
    }

    #[test]
    fn a_process_leaves_nothing_behind() {
        let (gone, other) = (Drawings::new(), Drawings::new());
        let [first, second, theirs] = [Kind::Picture, Kind::Font, Kind::Picture].map(new);
        assert!(gone.add(first) && gone.add(second) && other.add(theirs));
        let mut left = gone.take();
        left.sort_by_key(|drawing| drawing.kind != Kind::Picture);
        assert_eq!(left, [first, second]);
        assert!(gone.take().is_empty() && other.has(theirs));
    }
}
