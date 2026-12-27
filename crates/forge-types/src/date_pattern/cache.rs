use crate::RecoverRwLock;
use crate::error::TypesError;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, RwLock};

use super::DatePattern;

const PATTERN_CACHE_CAPACITY: usize = 256;

pub type ParsedPattern = Arc<Result<DatePattern, TypesError>>;

pub(super) struct CachedPattern {
    pub(super) parsed: ParsedPattern,
    pub(super) newly_parsed: bool,
}

#[derive(Default)]
struct PatternCache {
    entries: HashMap<String, ParsedPattern>,
    insertion_order: VecDeque<String>,
}

impl PatternCache {
    fn insert(&mut self, pattern: &str, parsed: ParsedPattern) {
        if self.entries.len() >= PATTERN_CACHE_CAPACITY
            && let Some(oldest) = self.insertion_order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(pattern.to_owned(), parsed);
        self.insertion_order.push_back(pattern.to_owned());
    }
}

static PATTERN_CACHE: LazyLock<RwLock<PatternCache>> = LazyLock::new(RwLock::default);

pub fn shared_date_pattern(pattern: &str) -> ParsedPattern {
    cached_pattern(pattern).parsed
}

pub(super) fn cached_pattern(pattern: &str) -> CachedPattern {
    if let Some(parsed) = PATTERN_CACHE.read_recover().entries.get(pattern) {
        return CachedPattern {
            parsed: Arc::clone(parsed),
            newly_parsed: false,
        };
    }
    let parsed = Arc::new(DatePattern::parse(pattern));
    let mut cache = PATTERN_CACHE.write_recover();
    if let Some(existing) = cache.entries.get(pattern) {
        return CachedPattern {
            parsed: Arc::clone(existing),
            newly_parsed: false,
        };
    }
    cache.insert(pattern, Arc::clone(&parsed));
    CachedPattern {
        parsed,
        newly_parsed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod cached_pattern {
        use super::*;

        #[test]
        fn reports_newly_parsed_only_on_first_lookup() {
            let pattern = "'first lookup probe' HH:mm";
            assert!(cached_pattern(pattern).newly_parsed);
            assert!(!cached_pattern(pattern).newly_parsed);
        }

        #[test]
        fn returns_same_error_for_invalid_pattern() {
            let pattern = "'invalid probe' qqq";
            let first = cached_pattern(pattern);
            let second = cached_pattern(pattern);
            assert!(first.parsed.is_err());
            assert!(Arc::ptr_eq(&first.parsed, &second.parsed));
        }
    }

    mod shared_date_pattern {
        use super::*;

        #[test]
        fn returns_one_parse_per_pattern() {
            let pattern = "'shared probe' HH:mm";
            assert!(Arc::ptr_eq(
                &shared_date_pattern(pattern),
                &shared_date_pattern(pattern)
            ));
        }
    }

    mod pattern_cache {
        use super::*;

        fn filled_to_capacity() -> PatternCache {
            let mut cache = PatternCache::default();
            for index in 0..PATTERN_CACHE_CAPACITY {
                let pattern = format!("'{index}' HH");
                cache.insert(&pattern, Arc::new(DatePattern::parse(&pattern)));
            }
            cache
        }

        #[test]
        fn keeps_every_entry_at_capacity() {
            let cache = filled_to_capacity();
            assert_eq!(cache.entries.len(), PATTERN_CACHE_CAPACITY);
            assert!(cache.entries.contains_key("'0' HH"));
        }

        #[test]
        fn evicts_in_insertion_order_over_capacity() {
            let mut cache = filled_to_capacity();
            for pattern in ["'extra one' HH", "'extra two' HH"] {
                cache.insert(pattern, Arc::new(DatePattern::parse(pattern)));
            }
            assert_eq!(cache.entries.len(), PATTERN_CACHE_CAPACITY);
            assert!(!cache.entries.contains_key("'0' HH"));
            assert!(!cache.entries.contains_key("'1' HH"));
            assert!(cache.entries.contains_key("'2' HH"));
            assert!(cache.entries.contains_key("'extra two' HH"));
        }
    }
}
