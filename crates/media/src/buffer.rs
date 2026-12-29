//! The part of a file that arrived and wasn't read yet, for the readers that get a file bit by bit.

/// More than this at once isn't a header but an attack on our memory.
pub(crate) const MOST_HEADER: u64 = 64 << 20;

#[derive(Default)]
pub(crate) struct Buffer {
    data: Vec<u8>,
    /// How much of `data` is read already.
    read: usize,
    /// Where in the file the first unread byte stands.
    at: u64,
    /// What to throw away as it arrives.
    skip: u64,
}

impl Buffer {
    pub fn push(&mut self, mut bytes: &[u8]) {
        if self.skip > 0 && self.unread().is_empty() {
            let dropped = usize::try_from(self.skip).unwrap_or(usize::MAX).min(bytes.len());
            bytes = &bytes[dropped..];
            self.skip -= dropped as u64;
            self.at = self.at.saturating_add(dropped as u64);
        }
        if self.read > 0 && self.read * 2 >= self.data.len() {
            self.data.drain(..self.read);
            self.read = 0;
        }
        self.data.extend_from_slice(bytes);
    }

    pub fn unread(&self) -> &[u8] {
        &self.data[self.read..]
    }

    pub fn at(&self) -> u64 {
        self.at
    }

    /// Goes on `count` bytes later, even if they aren't here yet.
    pub fn skip(&mut self, count: u64) {
        let here = usize::try_from(count).unwrap_or(usize::MAX).min(self.unread().len());
        self.read += here;
        self.at = self.at.saturating_add(here as u64);
        self.skip = count - here as u64;
    }

    /// Something that has to be thrown away is still on its way.
    pub fn is_skipping(&self) -> bool {
        self.skip > 0
    }

    /// Forgets everything. The next bytes come from another place in the file.
    pub fn jump(&mut self, at: u64) {
        *self = Self { at, ..Self::default() };
    }

    pub fn len(&self) -> usize {
        self.data.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_what_has_not_arrived() {
        let mut buffer = Buffer::default();
        buffer.push(b"abcdef");
        buffer.skip(4);
        assert_eq!((buffer.unread(), buffer.at()), (&b"ef"[..], 4));
        buffer.skip(5);
        assert!(buffer.is_skipping());
        buffer.push(b"gh");
        assert!(buffer.is_skipping());
        buffer.push(b"ijk");
        assert_eq!((buffer.unread(), buffer.at(), buffer.is_skipping()), (&b"jk"[..], 9, false));
        buffer.jump(100);
        buffer.push(b"x");
        assert_eq!((buffer.unread(), buffer.at()), (&b"x"[..], 100));
    }
}
