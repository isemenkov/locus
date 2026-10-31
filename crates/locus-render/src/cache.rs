use std::collections::hash_map::Entry;
use std::hash::Hash;

use locus_core::hash::FastMap;

/// Values kept across frames by key, rebuilt only when their parameters
/// change, so render elements keep their ids and commit counters while
/// nothing about them changes.
///
/// Every frame looks up what it draws with [`Cache::get`], then calls
/// [`Cache::sweep`]: entries not looked up since the previous sweep are
/// dropped.
#[derive(Debug)]
pub struct Cache<K, P, V> {
    entries: FastMap<K, Slot<P, V>>,
}

#[derive(Debug)]
struct Slot<P, V> {
    params: P,
    value: V,
    used: bool,
}

/// What [`Cache::get`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Created,
    Updated,
    Unchanged,
}

impl<K: Eq + Hash, P: PartialEq, V> Cache<K, P, V> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: FastMap::default(),
        }
    }

    /// The value for `key`: created from `params` if absent, passed to
    /// `update` with the new `params` if they differ from the stored ones,
    /// else returned as is.
    pub fn get(
        &mut self,
        key: K,
        params: P,
        create: impl FnOnce(&P) -> V,
        update: impl FnOnce(&mut V, &P),
    ) -> (&mut V, Lookup) {
        match self.entries.entry(key) {
            Entry::Occupied(entry) => {
                let slot = entry.into_mut();
                slot.used = true;
                let lookup = if slot.params == params {
                    Lookup::Unchanged
                } else {
                    update(&mut slot.value, &params);
                    slot.params = params;
                    Lookup::Updated
                };
                (&mut slot.value, lookup)
            }
            Entry::Vacant(entry) => {
                let value = create(&params);
                let slot = entry.insert(Slot {
                    params,
                    value,
                    used: true,
                });
                (&mut slot.value, Lookup::Created)
            }
        }
    }

    /// Drops every entry not looked up since the previous sweep and returns
    /// how many.
    pub fn sweep(&mut self) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, slot| std::mem::take(&mut slot.used));
        before - self.entries.len()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<K: Eq + Hash, P: PartialEq, V> Default for Cache<K, P, V> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bump(cache: &mut Cache<u32, (u32, u32), u64>, key: u32, params: (u32, u32)) -> u64 {
        *cache.get(key, params, |_| 0, |counter, _| *counter += 1).0
    }

    #[test]
    fn counter_bumps_only_when_parameters_change() {
        let mut cache = Cache::new();
        assert_eq!(bump(&mut cache, 1, (10, 2)), 0);
        assert_eq!(bump(&mut cache, 1, (10, 2)), 0);
        assert_eq!(bump(&mut cache, 1, (12, 2)), 1);
        assert_eq!(bump(&mut cache, 1, (12, 3)), 2);
        assert_eq!(bump(&mut cache, 2, (12, 3)), 0, "keys are independent");
    }

    #[test]
    fn lookups_report_what_happened() {
        let mut cache: Cache<u32, u32, ()> = Cache::new();
        let mut lookup = |params| cache.get(1, params, |_| (), |(), _| ()).1;
        assert_eq!(lookup(1), Lookup::Created);
        assert_eq!(lookup(1), Lookup::Unchanged);
        assert_eq!(lookup(2), Lookup::Updated);
    }

    #[test]
    fn sweep_drops_entries_not_used_since_the_last_sweep() {
        let mut cache = Cache::new();
        bump(&mut cache, 1, (0, 0));
        bump(&mut cache, 2, (0, 0));
        assert_eq!(cache.sweep(), 0);
        bump(&mut cache, 2, (0, 0));
        assert_eq!(cache.sweep(), 1, "1 vanished");
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.sweep(), 1, "2 not drawn this frame");
        assert!(cache.is_empty());
    }

    #[test]
    fn a_swept_key_starts_over() {
        let mut cache = Cache::new();
        bump(&mut cache, 1, (0, 0));
        assert_eq!(bump(&mut cache, 1, (1, 0)), 1);
        cache.sweep();
        cache.sweep();
        assert_eq!(bump(&mut cache, 1, (1, 0)), 0);
    }
}
