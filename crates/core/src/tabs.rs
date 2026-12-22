/// Open tabs in order, one of which is in front.
///
/// It is empty only after the last tab was closed.
#[derive(Debug)]
pub struct Tabs<T> {
    items: Vec<T>,
    front: usize,
}

impl<T> Tabs<T> {
    pub fn new(first: T) -> Self {
        Self { items: vec![first], front: 0 }
    }

    /// Adds a tab next to the one in front and brings it to the front.
    pub fn open(&mut self, item: T) {
        let index = (self.front + 1).min(self.items.len());
        self.items.insert(index, item);
        self.front = index;
    }

    /// Adds a tab after all others and brings it to the front.
    pub fn open_last(&mut self, item: T) {
        self.front = self.items.len();
        self.items.push(item);
    }

    /// Closes a tab. If it was in front, the tab after it takes its place.
    pub fn close(&mut self, index: usize) -> Option<T> {
        if index >= self.items.len() {
            return None;
        }
        let closed = self.items.remove(index);
        if index < self.front || self.front == self.items.len() {
            self.front = self.front.saturating_sub(1);
        }
        Some(closed)
    }

    /// Brings a tab to the front. Does nothing if there is no such tab.
    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.front = index;
        }
    }

    pub fn select_next(&mut self) {
        self.select((self.front + 1) % self.items.len().max(1));
    }

    pub fn select_previous(&mut self) {
        self.select((self.front + self.items.len()).saturating_sub(1) % self.items.len().max(1));
    }

    pub fn front_index(&self) -> usize {
        self.front
    }

    pub fn front(&self) -> Option<&T> {
        self.items.get(self.front)
    }

    pub fn front_mut(&mut self) -> Option<&mut T> {
        self.items.get_mut(self.front)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.items.iter_mut()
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
        tabs.select(tabs.iter().position(|name| *name == front).unwrap());
        tabs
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
        tabs.select_next();
        tabs.select_previous();
        tabs.open('b');
        assert_eq!(tabs.front(), Some(&'b'));
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let mut tabs = tabs("abc", 'c');
        tabs.select_next();
        assert_eq!(tabs.front(), Some(&'a'));
        tabs.select_previous();
        assert_eq!(tabs.front(), Some(&'c'));
    }
}
