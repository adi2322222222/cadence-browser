/// Open tabs in order, one of which is in front.
///
/// Every tab is in a space, which has a number. The person sees one space at a time, and going to
/// another one brings back the tab they saw there last. Places count the tabs of all spaces.
///
/// It is empty only after the last tab was closed.
#[derive(Debug)]
pub struct Tabs<T> {
    items: Vec<Item<T>>,
    front: usize,
    /// The space of the tab in front. It stays the same when there is no tab left.
    space: u32,
    /// Goes up whenever another tab comes to the front.
    clock: u64,
}

#[derive(Debug)]
struct Item<T> {
    tab: T,
    space: u32,
    /// What the clock said when this tab came to the front the last time.
    seen: u64,
}

impl<T> Tabs<T> {
    /// Puts the first tab in the space 0.
    pub fn new(first: T) -> Self {
        let mut tabs = Self { items: Vec::new(), front: 0, space: 0, clock: 0 };
        tabs.open(first);
        tabs
    }

    /// Adds a tab next to the one in front and brings it to the front.
    pub fn open(&mut self, tab: T) {
        self.insert((self.front + 1).min(self.items.len()), tab);
    }

    /// Adds a tab after all others and brings it to the front.
    pub fn open_last(&mut self, tab: T) {
        self.insert(self.items.len(), tab);
    }

    /// Adds a tab next to the one at `index`, in the same space, and leaves the one in front there.
    pub fn open_behind(&mut self, index: usize, tab: T) {
        let space = self.items.get(index).map_or(self.space, |item| item.space);
        let place = (index + 1).min(self.items.len());
        self.items.insert(place, Item { tab, space, seen: 0 });
        if place <= self.front && self.items.len() > 1 {
            self.front += 1;
        }
    }

    fn insert(&mut self, index: usize, tab: T) {
        self.items.insert(index, Item { tab, space: self.space, seen: 0 });
        self.select(index);
    }

    /// Adds a tab to a space, after all others. The one in front stays there.
    pub fn add_to_space(&mut self, space: u32, tab: T) {
        self.items.push(Item { tab, space, seen: 0 });
    }

    /// Closes a tab. If it was in front, the tab after it in the same space takes its place. If the
    /// space has no other tab, the one that was in front last does, wherever it is.
    pub fn close(&mut self, index: usize) -> Option<T> {
        if index >= self.items.len() {
            return None;
        }
        let closed = self.items.remove(index);
        if index < self.front {
            self.front -= 1;
        } else if index == self.front {
            let is_near = |other: &usize| self.items[*other].space == closed.space;
            let next = (index..self.items.len())
                .find(is_near)
                .or_else(|| (0..index).rev().find(is_near))
                .or_else(|| self.last_seen(|_| true));
            self.front = 0;
            self.select(next.unwrap_or(0));
        }
        Some(closed.tab)
    }

    /// Brings a tab to the front. Does nothing if there is no such tab.
    pub fn select(&mut self, index: usize) {
        if let Some(item) = self.items.get_mut(index) {
            self.clock += 1;
            item.seen = self.clock;
            self.space = item.space;
            self.front = index;
        }
    }

    /// Closes the empty tabs, except for the one in front.
    pub fn close_empty(&mut self, is_empty: impl Fn(&T) -> bool) {
        for index in (0..self.items.len()).rev() {
            if index != self.front && is_empty(&self.items[index].tab) {
                self.close(index);
            }
        }
    }

    /// The space that a tab is in.
    pub fn space_of(&self, index: usize) -> Option<u32> {
        self.items.get(index).map(|item| item.space)
    }

    /// The places of the tabs in this space.
    pub fn places(&self) -> impl Iterator<Item = usize> {
        let items = self.items.iter().enumerate();
        items.filter(|(_, item)| item.space == self.space).map(|(index, _)| index)
    }

    pub fn space(&self) -> u32 {
        self.space
    }

    /// Goes to another space, with a new tab if it has none.
    pub fn go_to_space(&mut self, space: u32, new: impl FnOnce() -> T) {
        match self.last_seen(|item| item.space == space) {
            Some(index) => self.select(index),
            None => {
                self.space = space;
                self.open_last(new());
            }
        }
    }

    /// Moves the tabs of spaces that are gone to the first space that is there. Returns whether
    /// there were any.
    pub fn keep_spaces(&mut self, spaces: &[u32]) -> bool {
        let Some(&first) = spaces.first() else { return false };
        let numbers = self.items.iter_mut().map(|item| &mut item.space).chain([&mut self.space]);
        let mut moved = false;
        for space in numbers.filter(|space| !spaces.contains(space)) {
            *space = first;
            moved = true;
        }
        moved
    }

    fn last_seen(&self, filter: impl Fn(&Item<T>) -> bool) -> Option<usize> {
        let items = self.items.iter().enumerate().filter(|(_, item)| filter(item));
        items.max_by_key(|(_, item)| item.seen).map(|(index, _)| index)
    }

    pub fn front_index(&self) -> usize {
        self.front
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index).map(|item| &item.tab)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.items.get_mut(index).map(|item| &mut item.tab)
    }

    pub fn front(&self) -> Option<&T> {
        self.get(self.front)
    }

    pub fn front_mut(&mut self) -> Option<&mut T> {
        self.get_mut(self.front)
    }

    /// The tabs of all spaces.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().map(|item| &item.tab)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut().map(|item| &mut item.tab)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabs named a, b, c... with the given one in front.
    fn tabs(names: &str, front: char) -> Tabs<char> {
        let mut names = names.chars();
        let mut tabs = Tabs::new(names.next().unwrap());
        names.for_each(|name| tabs.open(name));
        let front = tabs.iter().position(|name| *name == front);
        tabs.select(front.unwrap());
        tabs
    }

    #[test]
    fn a_tab_can_open_behind_the_others() {
        let mut tabs = tabs("abc", 'b');
        tabs.open_behind(0, 'x');
        tabs.open_behind(3, 'y');
        assert_eq!(tabs.iter().collect::<String>(), "axbcy");
        assert_eq!(tabs.front(), Some(&'b'));
        tabs.go_to_space(7, || 'z');
        tabs.open_behind(0, 'w');
        assert_eq!(tabs.front(), Some(&'z'));
        assert_eq!(tabs.places().count(), 1);
    }

    #[test]
    fn new_tabs_open_in_the_right_place() {
        let mut tabs = tabs("abc", 'a');
        tabs.open('x');
        assert_eq!(tabs.iter().collect::<String>(), "axbc");
        assert_eq!(tabs.front(), Some(&'x'));
        tabs.open_last('y');
        assert_eq!(tabs.iter().collect::<String>(), "axbcy");
        assert_eq!(tabs.front(), Some(&'y'));
    }

    #[test]
    fn closing_keeps_the_right_tab_in_front() {
        for (front, close, expected) in
            [('b', 0, 'b'), ('b', 1, 'c'), ('b', 2, 'b'), ('c', 2, 'b'), ('a', 0, 'b')]
        {
            let mut tabs = tabs("abc", front);
            tabs.close(close);
            assert_eq!(tabs.front(), Some(&expected), "front {front}, closed {close}");
        }
    }

    #[test]
    fn closing_the_last_tab_leaves_none() {
        let mut tabs = tabs("a", 'a');
        assert_eq!(tabs.close(1), None);
        assert_eq!(tabs.close(0), Some('a'));
        assert!(tabs.is_empty());
        assert_eq!(tabs.front(), None);
        tabs.open('b');
        assert_eq!(tabs.front(), Some(&'b'));
    }

    /// The tabs a and b in the space 0, and x and y in the space 7. The last one is in front.
    fn two_spaces() -> Tabs<char> {
        let mut tabs = tabs("ab", 'b');
        tabs.go_to_space(7, || 'x');
        tabs.open_last('y');
        tabs
    }

    #[test]
    fn a_space_brings_back_its_tab() {
        let mut tabs = two_spaces();
        assert_eq!((tabs.space(), tabs.places().collect()), (7, vec![2, 3]));
        tabs.go_to_space(0, || unreachable!());
        assert_eq!(tabs.front(), Some(&'b'));
        tabs.open('c');
        assert_eq!(tabs.places().collect::<Vec<_>>(), [0, 1, 2]);
        tabs.go_to_space(7, || unreachable!());
        assert_eq!(tabs.front(), Some(&'y'));
    }

    #[test]
    fn empty_tabs_close_unless_one_is_in_front() {
        let mut tabs = tabs("a-b--c-", 'b');
        tabs.close_empty(|tab| *tab == '-');
        assert_eq!((tabs.iter().collect::<String>(), tabs.front()), ("abc".to_owned(), Some(&'b')));
        tabs.open('-');
        tabs.close_empty(|tab| *tab == '-');
        assert_eq!(
            (tabs.iter().collect::<String>(), tabs.front()),
            ("ab-c".to_owned(), Some(&'-'))
        );
    }

    #[test]
    fn closing_stays_in_the_space_as_long_as_it_has_tabs() {
        let mut tabs = two_spaces();
        tabs.go_to_space(0, || unreachable!());
        tabs.close(1);
        assert_eq!(tabs.front(), Some(&'a'));
        tabs.close(0);
        assert_eq!((tabs.front(), tabs.space()), (Some(&'y'), 7));
        tabs.close(1);
        tabs.close(0);
        assert!(tabs.is_empty());
        tabs.open_last('z');
        assert_eq!((tabs.front(), tabs.space()), (Some(&'z'), 7));
    }

    #[test]
    fn tabs_of_a_space_that_is_gone_move() {
        let mut tabs = two_spaces();
        assert!(!tabs.keep_spaces(&[0, 7]));
        assert!(tabs.keep_spaces(&[0]));
        assert_eq!((tabs.front(), tabs.space()), (Some(&'y'), 0));
        assert_eq!(tabs.places().count(), 4);
    }

    #[test]
    fn tabs_of_the_last_time_go_back_to_their_space() {
        let mut tabs = tabs("a", 'a');
        tabs.add_to_space(7, 'x');
        tabs.add_to_space(0, 'b');
        assert_eq!((tabs.front(), tabs.space()), (Some(&'a'), 0));
        assert_eq!(tabs.places().collect::<Vec<_>>(), [0, 2]);
        assert_eq!((tabs.space_of(1), tabs.space_of(3)), (Some(7), None));
        tabs.select(1);
        assert_eq!((tabs.front(), tabs.space()), (Some(&'x'), 7));
    }
}
