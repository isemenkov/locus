//! The typed password. It lives in one fixed buffer that never grows, so
//! no reallocation leaves a copy behind, and every byte it held is
//! overwritten with zeros when it is cleared, shortened or dropped.

use std::fmt;

/// Bytes a secret holds at most; input past it is ignored.
pub const CAPACITY: usize = 1024;

pub struct Secret {
    bytes: Box<[u8]>,
    len: usize,
}

impl Secret {
    #[must_use]
    pub fn new() -> Self {
        Self {
            bytes: vec![0; CAPACITY].into_boxed_slice(),
            len: 0,
        }
    }

    /// Appends `text` whole, or nothing when it would not fit; `false`
    /// then.
    pub fn push_str(&mut self, text: &str) -> bool {
        let end = self.len + text.len();
        if end > CAPACITY {
            return false;
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        true
    }

    /// Removes the last character; `false` when empty.
    pub fn pop(&mut self) -> bool {
        if self.len == 0 {
            return false;
        }
        let mut start = self.len - 1;
        while start > 0 && self.bytes[start] & 0xc0 == 0x80 {
            start -= 1;
        }
        wipe(&mut self.bytes[start..self.len]);
        self.len = start;
        true
    }

    pub fn clear(&mut self) {
        wipe(&mut self.bytes[..self.len]);
        self.len = 0;
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The typed bytes, valid UTF-8.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The whole buffer, used part and rest, for tests that check the
    /// wiping.
    #[doc(hidden)]
    #[must_use]
    pub fn storage(&self) -> &[u8] {
        &self.bytes
    }
}

impl Default for Secret {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// `black_box` keeps the compiler from dropping the writes to memory
/// about to be freed.
fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}
