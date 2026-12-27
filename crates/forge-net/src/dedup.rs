use std::collections::{HashSet, VecDeque};

pub struct DedupSet {
    order: VecDeque<String>,
    seen: HashSet<String>,
    capacity: Option<usize>,
}

impl DedupSet {
    pub fn bounded(capacity: usize) -> Self {
        Self {
            order: VecDeque::with_capacity(capacity + 1),
            seen: HashSet::with_capacity(capacity),
            capacity: Some(capacity),
        }
    }

    pub fn unbounded() -> Self {
        Self {
            order: VecDeque::new(),
            seen: HashSet::new(),
            capacity: None,
        }
    }

    pub fn try_insert(&mut self, id: impl Into<String>) -> bool {
        let id = id.into();
        if self.seen.contains(&id) {
            return false;
        }
        if self.capacity == Some(0) {
            return true;
        }
        if let Some(capacity) = self.capacity
            && self.order.len() >= capacity
            && let Some(evicted) = self.order.pop_front()
        {
            self.seen.remove(&evicted);
        }
        self.seen.insert(id.clone());
        self.order.push_back(id);
        true
    }

    pub fn contains(&self, id: &str) -> bool {
        self.seen.contains(id)
    }

    pub fn retain_present<'a>(&mut self, current: impl IntoIterator<Item = &'a str>) {
        let current: HashSet<&str> = current.into_iter().collect();
        self.seen.retain(|id| current.contains(id.as_str()));
        self.order.retain(|id| current.contains(id.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(capacity: usize, ids: &[&str]) -> DedupSet {
        let mut set = DedupSet::bounded(capacity);
        for id in ids {
            set.try_insert(*id);
        }
        set
    }

    mod try_insert {
        use super::*;

        #[test]
        fn accepts_first_sighting() {
            let mut set = DedupSet::bounded(4);
            assert!(set.try_insert("a"));
        }

        #[test]
        fn rejects_repeated_id() {
            let mut set = filled(4, &["a"]);
            assert!(!set.try_insert("a"));
        }

        #[test]
        fn rejected_duplicate_keeps_its_eviction_order() {
            let mut set = filled(3, &["a", "b", "c"]);
            set.try_insert("a");
            set.try_insert("d");
            assert!(!set.contains("a"));
            assert!(set.contains("b"));
        }
    }

    mod bounded {
        use super::*;

        #[test]
        fn evicts_nothing_when_filled_to_capacity() {
            let set = filled(3, &["a", "b", "c"]);
            assert!(["a", "b", "c"].iter().all(|id| set.contains(id)));
        }

        #[test]
        fn evicts_only_oldest_when_one_over_capacity() {
            let set = filled(3, &["a", "b", "c", "d"]);
            assert!(!set.contains("a"));
            assert!(["b", "c", "d"].iter().all(|id| set.contains(id)));
        }

        #[test]
        fn accepts_evicted_id_again() {
            let mut set = filled(2, &["a", "b", "c"]);
            assert!(set.try_insert("a"));
        }

        #[test]
        fn zero_capacity_accepts_repeated_insert() {
            let mut set = DedupSet::bounded(0);
            set.try_insert("a");
            assert!(set.try_insert("a"));
        }

        #[test]
        fn zero_capacity_stores_nothing() {
            let mut set = DedupSet::bounded(0);
            set.try_insert("a");
            assert!(!set.contains("a"));
        }

        #[test]
        fn capacity_one_evicts_previous_id() {
            let set = filled(1, &["a", "b"]);
            assert!(!set.contains("a"));
        }

        #[test]
        fn capacity_one_still_rejects_latest_id() {
            let mut set = filled(1, &["a", "b"]);
            assert!(!set.try_insert("b"));
        }
    }

    mod unbounded {
        use super::*;

        #[test]
        fn never_evicts() {
            let mut set = DedupSet::unbounded();
            for n in 0..10_000 {
                set.try_insert(n.to_string());
            }
            assert!(set.contains("0"));
        }
    }

    mod retain_present {
        use super::*;

        #[test]
        fn forgets_ids_missing_from_current_view() {
            let mut set = filled(4, &["a", "b", "c"]);
            set.retain_present(["b", "z"]);
            assert!(!set.contains("a"));
            assert!(!set.contains("c"));
        }

        #[test]
        fn keeps_ids_present_in_current_view() {
            let mut set = filled(4, &["a", "b", "c"]);
            set.retain_present(["b", "z"]);
            assert!(set.contains("b"));
        }

        #[test]
        fn does_not_adopt_unseen_ids() {
            let mut set = filled(4, &["a"]);
            set.retain_present(["a", "z"]);
            assert!(set.try_insert("z"));
        }

        #[test]
        fn frees_capacity_for_later_inserts() {
            let mut set = filled(3, &["a", "b", "c"]);
            set.retain_present(["b", "c"]);
            set.try_insert("d");
            assert!(["b", "c", "d"].iter().all(|id| set.contains(id)));
        }

        #[test]
        fn later_eviction_drops_oldest_survivor() {
            let mut set = filled(3, &["a", "b", "c"]);
            set.retain_present(["b", "c"]);
            set.try_insert("d");
            set.try_insert("e");
            assert!(!set.contains("b"));
            assert!(["c", "d", "e"].iter().all(|id| set.contains(id)));
        }
    }
}
