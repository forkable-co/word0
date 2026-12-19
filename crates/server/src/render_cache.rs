//! A process-global cache of rendered page PNGs.
//!
//! Rendering a page to PNG costs ~100 ms of CPU (raster + encode), so the same
//! page should not be rendered twice. The browser already caches a page image by
//! its immutable, fingerprinted URL, so a single client rarely re-requests one;
//! this cache is what lets the *server* avoid re-rendering across clients and
//! tabs. All viewers of a document share one live session (`LiveStore` keys a
//! session by `(tenant, document)`), so they share one content fingerprint per
//! page — meaning a page rendered for one viewer is served to every other viewer
//! of that document from here, not re-rendered. It also catches a client whose
//! browser cache is cold (a new device, a cleared cache) re-entering a page.
//!
//! The key is content-addressable: `(document, page, fingerprint, scale)`, where
//! the fingerprint is the page's laid-out-content hash (`DocCtx::page_descriptors`).
//! The route always keys an insert on the fingerprint the render was actually
//! taken from, so an entry's bytes always match its key — an edit changes the
//! fingerprint, so a changed page is a miss, never a stale hit.
//!
//! The store is bounded by total bytes with FIFO eviction; any eviction only
//! costs a re-render, never correctness.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use uuid::Uuid;

/// Identifies one rendered page image.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RenderKey {
    pub doc: Uuid,
    pub page: usize,
    /// The page's laid-out-content fingerprint (see `DocCtx::page_descriptors`).
    pub fingerprint: String,
    /// `f32::to_bits` of the render scale, so two scales never collide.
    pub scale_bits: u32,
}

struct Inner {
    map: HashMap<RenderKey, Arc<Vec<u8>>>,
    order: VecDeque<RenderKey>,
    bytes: usize,
    cap_bytes: usize,
}

/// A byte-bounded, FIFO cache of rendered page PNGs. Cloning shares one store.
#[derive(Clone)]
pub struct RenderCache {
    inner: Arc<Mutex<Inner>>,
}

impl RenderCache {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                map: HashMap::new(),
                order: VecDeque::new(),
                bytes: 0,
                cap_bytes,
            })),
        }
    }

    /// The cached PNG for `key`, if present.
    pub fn get(&self, key: &RenderKey) -> Option<Arc<Vec<u8>>> {
        self.lock().map.get(key).cloned()
    }

    /// Store `bytes` under `key`. A key already present is left as is (the content
    /// is identical, since the key is content-addressed). An item larger than the
    /// whole cap is not stored. Inserting evicts oldest-first until within cap.
    pub fn insert(&self, key: RenderKey, bytes: Arc<Vec<u8>>) {
        let mut inner = self.lock();
        if inner.map.contains_key(&key) || bytes.len() > inner.cap_bytes {
            return;
        }
        inner.bytes += bytes.len();
        inner.order.push_back(key.clone());
        inner.map.insert(key, bytes);
        while inner.bytes > inner.cap_bytes {
            let Some(old) = inner.order.pop_front() else { break };
            if let Some(v) = inner.map.remove(&old) {
                inner.bytes -= v.len();
            }
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    #[cfg(test)]
    pub fn byte_len(&self) -> usize {
        self.lock().bytes
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(page: usize, fp: &str) -> RenderKey {
        RenderKey { doc: Uuid::nil(), page, fingerprint: fp.into(), scale_bits: 2.0f32.to_bits() }
    }

    #[test]
    fn stores_and_returns_by_key() {
        let c = RenderCache::new(1024);
        c.insert(key(0, "aa"), Arc::new(vec![1, 2, 3]));
        assert_eq!(c.get(&key(0, "aa")).as_deref(), Some(&vec![1, 2, 3]));
        // A different fingerprint for the same page is a separate entry (so an
        // edit, which changes the fingerprint, never returns the old render).
        assert!(c.get(&key(0, "bb")).is_none());
    }

    #[test]
    fn evicts_oldest_when_over_byte_cap() {
        let c = RenderCache::new(10);
        c.insert(key(0, "a"), Arc::new(vec![0; 6]));
        c.insert(key(1, "b"), Arc::new(vec![0; 6])); // 12 > 10 → evict the first
        assert!(c.get(&key(0, "a")).is_none(), "oldest evicted");
        assert!(c.get(&key(1, "b")).is_some(), "newest kept");
        assert!(c.byte_len() <= 10);
    }

    #[test]
    fn an_item_larger_than_the_cap_is_not_stored() {
        let c = RenderCache::new(4);
        c.insert(key(0, "a"), Arc::new(vec![0; 8]));
        assert_eq!(c.len(), 0);
        assert_eq!(c.byte_len(), 0);
    }
}
