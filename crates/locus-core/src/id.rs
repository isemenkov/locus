use std::fmt;
use std::marker::PhantomData;
use std::num::{NonZeroU8, NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowId(NonZeroU64);

impl WindowId {
    #[must_use]
    pub const fn from_raw(raw: NonZeroU64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn get(self) -> NonZeroU64 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OutputId(NonZeroU32);

impl OutputId {
    #[must_use]
    pub const fn from_raw(raw: NonZeroU32) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn get(self) -> NonZeroU32 {
        self.0
    }
}

impl fmt::Display for OutputId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// User-facing workspace number, 1-based everywhere (config, bar, IPC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkspaceNumber(NonZeroU8);

impl WorkspaceNumber {
    /// Returns `None` for `0`; numbering starts at 1.
    #[must_use]
    pub const fn new(number: u8) -> Option<Self> {
        match NonZeroU8::new(number) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    #[must_use]
    pub const fn from_raw(raw: NonZeroU8) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn get(self) -> NonZeroU8 {
        self.0
    }
}

impl fmt::Display for WorkspaceNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkspaceId {
    pub output: OutputId,
    pub number: WorkspaceNumber,
}

mod sealed {
    pub trait Sealed {}
}

/// ID types that [`IdSequence`] can allocate.
pub trait FromRawId: sealed::Sealed + Sized {
    #[doc(hidden)]
    fn from_counter(n: u64) -> Option<Self>;
}

impl sealed::Sealed for WindowId {}
impl FromRawId for WindowId {
    fn from_counter(n: u64) -> Option<Self> {
        NonZeroU64::new(n).map(Self)
    }
}

impl sealed::Sealed for OutputId {}
impl FromRawId for OutputId {
    fn from_counter(n: u64) -> Option<Self> {
        u32::try_from(n).ok().and_then(NonZeroU32::new).map(Self)
    }
}

/// Monotonic allocator starting at 1; IDs are never reused within a session.
pub struct IdSequence<T> {
    next: u64,
    _marker: PhantomData<fn() -> T>,
}

impl<T> IdSequence<T> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next: 1,
            _marker: PhantomData,
        }
    }
}

impl<T: FromRawId> IdSequence<T> {
    /// # Errors
    ///
    /// [`CoreError::IdsExhausted`] once the ID type's range is used up; the
    /// sequence never wraps.
    #[expect(
        clippy::should_implement_trait,
        reason = "fallible allocation, not an iterator"
    )]
    pub fn next(&mut self) -> Result<T, CoreError> {
        let id = T::from_counter(self.next).ok_or(CoreError::IdsExhausted)?;
        self.next = self.next.checked_add(1).unwrap_or(0);
        Ok(id)
    }
}

impl<T> Default for IdSequence<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for IdSequence<T> {
    fn clone(&self) -> Self {
        Self {
            next: self.next,
            _marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for IdSequence<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdSequence")
            .field("next", &self.next)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use super::*;

    #[test]
    fn option_ids_use_niche() {
        assert_eq!(size_of::<Option<WindowId>>(), 8);
        assert_eq!(size_of::<Option<OutputId>>(), 4);
    }

    #[test]
    fn sequence_counts_from_one() {
        let mut seq = IdSequence::<WindowId>::new();
        let ids: Vec<u64> = (0..3).map(|_| seq.next().unwrap().get().get()).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn window_sequence_exhausts_instead_of_wrapping() {
        let mut seq = IdSequence::<WindowId> {
            next: u64::MAX,
            _marker: PhantomData,
        };
        assert_eq!(seq.next().unwrap().get().get(), u64::MAX);
        assert_eq!(seq.next(), Err(CoreError::IdsExhausted));
        assert_eq!(seq.next(), Err(CoreError::IdsExhausted));
    }

    #[test]
    fn output_sequence_exhausts_at_u32_max() {
        let mut seq = IdSequence::<OutputId> {
            next: u64::from(u32::MAX),
            _marker: PhantomData,
        };
        assert_eq!(seq.next().unwrap().get().get(), u32::MAX);
        assert_eq!(seq.next(), Err(CoreError::IdsExhausted));
    }

    #[test]
    fn workspace_number_is_one_based() {
        assert_eq!(WorkspaceNumber::new(0), None);
        assert_eq!(WorkspaceNumber::new(1).unwrap().get().get(), 1);
    }

    #[test]
    fn display_is_bare_number() {
        let id = WindowId::from_raw(NonZeroU64::new(42).unwrap());
        assert_eq!(id.to_string(), "42");
        let output = OutputId::from_raw(NonZeroU32::new(7).unwrap());
        assert_eq!(output.to_string(), "7");
        assert_eq!(WorkspaceNumber::new(3).unwrap().to_string(), "3");
    }

    #[test]
    fn cloned_sequence_continues_numbering() {
        let mut seq = IdSequence::<WindowId>::new();
        seq.next().unwrap();
        seq.next().unwrap();
        let mut copy = seq.clone();
        assert_eq!(copy.next().unwrap().get().get(), 3);
        assert_eq!(seq.next().unwrap().get().get(), 3);
    }
}
