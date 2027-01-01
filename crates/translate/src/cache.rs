//! 会话内翻译缓存：只存在内存，不落盘；键包含服务、语言方向与归一化文本。
//!
//! 归一化规则：去首尾空白并把连续空白折叠为一个空格，避免 OCR 空格差异导致无法命中。

use crate::Lang;
use std::collections::{HashMap, VecDeque};

const DEFAULT_CAPACITY: usize = 512;

/// 缓存键：同一段文字在不同方向或不同服务下互不串用。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub provider: String,
    pub from: Lang,
    pub to: Lang,
    pub text: String,
}

/// 固定容量的先进先出缓存；写满后淘汰最早写入的条目。
#[derive(Debug)]
pub struct TranslateCache {
    capacity: usize,
    order: VecDeque<CacheKey>,
    entries: HashMap<CacheKey, String>,
}

impl Default for TranslateCache {
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

impl TranslateCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    /// 用于键的归一化文本。
    pub fn normalize(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn key(provider: &str, from: Lang, to: Lang, text: &str) -> CacheKey {
        CacheKey {
            provider: provider.to_owned(),
            from,
            to,
            text: Self::normalize(text),
        }
    }

    pub fn get(&self, provider: &str, from: Lang, to: Lang, text: &str) -> Option<&str> {
        self.entries
            .get(&Self::key(provider, from, to, text))
            .map(String::as_str)
    }

    pub fn insert(&mut self, provider: &str, from: Lang, to: Lang, text: &str, translation: &str) {
        let key = Self::key(provider, from, to, text);
        if let Some(existing) = self.entries.get_mut(&key) {
            *existing = translation.to_owned();
            return;
        }
        while self.entries.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, translation.to_owned());
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_collapses_whitespace() {
        assert_eq!(TranslateCache::normalize("  天若\t OCR\n "), "天若 OCR");
        assert_eq!(TranslateCache::normalize("a  b"), "a b");
    }

    #[test]
    fn hits_require_same_provider_direction_and_normalized_text() {
        let mut cache = TranslateCache::default();
        cache.insert("baidu", Lang::Zh, Lang::En, "  你好  世界 ", "Hello world");
        assert_eq!(
            cache.get("baidu", Lang::Zh, Lang::En, "你好 世界"),
            Some("Hello world")
        );
        assert_eq!(cache.get("other", Lang::Zh, Lang::En, "你好 世界"), None);
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "你好 世界"), None);
        assert_eq!(cache.get("baidu", Lang::Zh, Lang::En, "你好 世界!"), None);
    }

    #[test]
    fn capacity_evicts_oldest_entries_first() {
        let mut cache = TranslateCache::new(3);
        for (text, translated) in [("a", "甲"), ("b", "乙"), ("c", "丙")] {
            cache.insert("baidu", Lang::En, Lang::Zh, text, translated);
        }
        cache.insert("baidu", Lang::En, Lang::Zh, "d", "丁");
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "a"), None);
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "b"), Some("乙"));
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "d"), Some("丁"));
    }

    #[test]
    fn overwriting_existing_key_does_not_evict_or_reorder() {
        let mut cache = TranslateCache::new(2);
        cache.insert("baidu", Lang::En, Lang::Zh, "a", "甲");
        cache.insert("baidu", Lang::En, Lang::Zh, "b", "乙");
        cache.insert("baidu", Lang::En, Lang::Zh, "a", "甲2");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "a"), Some("甲2"));
        cache.insert("baidu", Lang::En, Lang::Zh, "c", "丙");
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "a"), None);
        assert_eq!(cache.get("baidu", Lang::En, Lang::Zh, "b"), Some("乙"));
    }

    #[test]
    fn clear_drops_all_entries() {
        let mut cache = TranslateCache::default();
        cache.insert("baidu", Lang::Zh, Lang::En, "中", "cn");
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.get("baidu", Lang::Zh, Lang::En, "中"), None);
    }
}
