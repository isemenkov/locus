use std::collections::hash_map::Entry;
use std::hash::Hash;
use std::time::Instant;

use locus_core::hash::FastMap;
use locus_core::{Logical, Rect};

use crate::{Animation, AnimationConfig};

/// Running animations by key, queried by the compositor once per frame.
///
/// Iteration order is unspecified; draw order comes from the arrangement.
#[derive(Debug)]
pub struct AnimationSet<K> {
    entries: FastMap<K, Animation>,
}

impl<K: Eq + Hash + Clone> AnimationSet<K> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: FastMap::default(),
        }
    }

    /// Animates `key` towards `to`. A key already present is
    /// [retargeted](Animation::retarget) from its current rect, keeping its
    /// duration and curve; `from` and `config` are then ignored. Otherwise a
    /// new animation starts from `from` with `config`.
    pub fn animate(
        &mut self,
        key: K,
        from: Rect<Logical>,
        to: Rect<Logical>,
        now: Instant,
        config: &AnimationConfig,
    ) {
        match self.entries.entry(key) {
            Entry::Occupied(mut entry) => entry.get_mut().retarget(to, now),
            Entry::Vacant(entry) => {
                entry.insert(Animation::start(config, from, to, now));
            }
        }
    }

    /// The rect to draw for `key` at `now`, if it has an entry (finished or
    /// not, until [pruned](Self::prune)).
    #[must_use]
    pub fn current(&self, key: &K, now: Instant) -> Option<Rect<Logical>> {
        self.entries.get(key).map(|a| a.current(now))
    }

    #[must_use]
    pub fn get(&self, key: &K) -> Option<&Animation> {
        self.entries.get(key)
    }

    /// Whether any entry is still moving at `now`: the output needs another
    /// frame.
    #[must_use]
    pub fn is_active(&self, now: Instant) -> bool {
        self.entries.values().any(|a| !a.is_finished(now))
    }

    /// Every key with an entry, finished or not.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.keys()
    }

    pub fn active_keys(&self, now: Instant) -> impl Iterator<Item = &K> {
        self.entries
            .iter()
            .filter(move |(_, a)| !a.is_finished(now))
            .map(|(k, _)| k)
    }

    /// Drops entries finished at `now` and returns their keys.
    pub fn prune(&mut self, now: Instant) -> Vec<K> {
        let finished: Vec<K> = self
            .entries
            .iter()
            .filter(|(_, a)| a.is_finished(now))
            .map(|(k, _)| k.clone())
            .collect();
        for key in &finished {
            self.entries.remove(key);
        }
        finished
    }

    pub fn remove(&mut self, key: &K) -> Option<Animation> {
        self.entries.remove(key)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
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

impl<K: Eq + Hash + Clone> Default for AnimationSet<K> {
    fn default() -> Self {
        Self::new()
    }
}
