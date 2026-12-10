//! Bounded, URL-keyed cover cache with negative caching (so a failing or oversized URL
//! is not refetched on every state update). Generic over the stored value so the applet
//! can keep decoded image handles while tests use plain integers.

use std::collections::{HashMap, VecDeque};

/// Maximum accepted cover download size (2 MiB).
pub const MAX_COVER_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of cached covers (including failures).
pub const MAX_ENTRIES: usize = 16;
/// Maximum total bytes kept in the cache.
pub const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry<T> {
    Ready(T),
    /// Download/validation failed; do not retry for this URL until evicted.
    Failed,
}

#[derive(Debug)]
pub struct CoverCache<T> {
    map: HashMap<String, (Entry<T>, usize)>,
    /// Least recently used first.
    order: VecDeque<String>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<T> Default for CoverCache<T> {
    fn default() -> Self {
        Self::new(MAX_ENTRIES, MAX_TOTAL_BYTES)
    }
}

impl<T> CoverCache<T> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// True when we know something (success or failure) about this URL: no fetch needed.
    pub fn contains(&self, url: &str) -> bool {
        self.map.contains_key(url)
    }

    /// Looks the URL up and marks it as recently used.
    pub fn get(&mut self, url: &str) -> Option<&Entry<T>> {
        if self.map.contains_key(url) {
            self.touch(url);
        }
        self.map.get(url).map(|(e, _)| e)
    }

    /// Like [`get`](Self::get) but without touching the LRU order (usable from `&self`).
    pub fn peek(&self, url: &str) -> Option<&Entry<T>> {
        self.map.get(url).map(|(e, _)| e)
    }

    pub fn insert_ready(&mut self, url: &str, value: T, size: usize) {
        self.insert(url, Entry::Ready(value), size);
    }

    pub fn insert_failed(&mut self, url: &str) {
        self.insert(url, Entry::Failed, 0);
    }

    fn insert(&mut self, url: &str, entry: Entry<T>, size: usize) {
        self.remove(url);
        self.map.insert(url.to_owned(), (entry, size));
        self.order.push_back(url.to_owned());
        self.total_bytes += size;
        while self.map.len() > self.max_entries
            || (self.total_bytes > self.max_bytes && self.map.len() > 1)
        {
            let Some(oldest) = self.order.pop_front() else { break };
            if let Some((_, sz)) = self.map.remove(&oldest) {
                self.total_bytes -= sz;
            }
        }
    }

    fn remove(&mut self, url: &str) {
        if let Some((_, sz)) = self.map.remove(url) {
            self.total_bytes -= sz;
            self.order.retain(|u| u != url);
        }
    }

    fn touch(&mut self, url: &str) {
        if let Some(pos) = self.order.iter().position(|u| u == url) {
            if let Some(u) = self.order.remove(pos) {
                self.order.push_back(u);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_ready_and_failed_entries() {
        let mut c: CoverCache<u32> = CoverCache::new(4, 1000);
        assert!(!c.contains("a"));
        c.insert_ready("a", 1, 10);
        c.insert_failed("b");
        assert!(c.contains("a") && c.contains("b"));
        assert_eq!(c.get("a"), Some(&Entry::Ready(1)));
        assert_eq!(c.get("b"), Some(&Entry::Failed));
        assert_eq!(c.get("zzz"), None);
        assert_eq!(c.peek("a"), Some(&Entry::Ready(1)));
        assert_eq!(c.peek("zzz"), None);
        assert_eq!(c.total_bytes(), 10);
    }

    #[test]
    fn evicts_least_recently_used_by_count() {
        let mut c: CoverCache<u32> = CoverCache::new(2, 1000);
        c.insert_ready("a", 1, 1);
        c.insert_ready("b", 2, 1);
        c.get("a"); // a is now most recent
        c.insert_ready("c", 3, 1);
        assert!(c.contains("a"));
        assert!(!c.contains("b"));
        assert!(c.contains("c"));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn evicts_by_total_bytes_but_keeps_newest() {
        let mut c: CoverCache<u32> = CoverCache::new(10, 100);
        c.insert_ready("a", 1, 60);
        c.insert_ready("b", 2, 60);
        assert!(!c.contains("a"));
        assert!(c.contains("b"));
        assert_eq!(c.total_bytes(), 60);
        // A single oversized entry is still kept (the downloader enforces MAX_COVER_BYTES).
        c.insert_ready("big", 3, 500);
        assert!(c.contains("big"));
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn reinsert_replaces_and_accounts_bytes() {
        let mut c: CoverCache<u32> = CoverCache::new(4, 1000);
        c.insert_ready("a", 1, 100);
        c.insert_ready("a", 2, 30);
        assert_eq!(c.len(), 1);
        assert_eq!(c.total_bytes(), 30);
        assert_eq!(c.get("a"), Some(&Entry::Ready(2)));
        c.insert_failed("a");
        assert_eq!(c.total_bytes(), 0);
        assert!(c.order.len() == 1);
    }
}
