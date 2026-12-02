
use crate::error::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ENTRIES: usize = 5000;

const FORMAT_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    text: String,
    at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: HashMap<String, Entry>,
}

pub struct Cache {
    path: PathBuf,
    entries: HashMap<String, Entry>,
    dirty: bool,
}

impl Cache {
    fn path() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("", "", "pory")
            .ok_or_else(|| crate::error::PoryError::Config("无法定位缓存目录".into()))?;
        Ok(dirs.cache_dir().join("cache.json"))
    }

    pub fn load() -> Self {
        let Ok(path) = Self::path() else {
            return Self {
                path: PathBuf::new(),
                entries: HashMap::new(),
                dirty: false,
            };
        };
        Self::load_from(&path)
    }

    fn load_from(path: &std::path::Path) -> Self {
        let entries = match std::fs::read_to_string(path) {
            Ok(content) => match serde_json::from_str::<CacheFile>(&content) {
                Ok(file) if file.version == FORMAT_VERSION => file.entries,
                Ok(_) => HashMap::new(),
                Err(_) => HashMap::new(),
            },
            Err(_) => HashMap::new(),
        };

        Self {
            path: path.to_path_buf(),
            entries,
            dirty: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn at(path: &std::path::Path) -> Self {
        Self::load_from(path)
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.entries.get(key).map(|e| e.text.clone())
    }

    pub fn insert(&mut self, key: String, text: String) {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        self.entries.insert(key, Entry { text, at });
        self.dirty = true;
    }

    fn tmp_path(&self) -> PathBuf {
        self.path
            .with_extension(format!("{}.tmp", std::process::id()))
    }

    pub fn save(&self) -> Result<()> {
        if !self.dirty || self.path.as_os_str().is_empty() {
            return Ok(());
        }

        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let mut entries = self.entries.clone();
        Self::evict_if_needed(&mut entries);

        let file = CacheFile {
            version: FORMAT_VERSION,
            entries,
        };

        let json = serde_json::to_string(&file)
            .map_err(|e| crate::error::PoryError::Cache(format!("缓存序列化失败：{e}")))?;

        let tmp = self.tmp_path();
        std::fs::write(&tmp, json).map_err(|e| {
            crate::error::PoryError::Cache(format!("缓存写入失败（{}）：{e}", tmp.display()))
        })?;

        if self.path.exists() {
            let _ = std::fs::remove_file(&self.path);
        }
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(crate::error::PoryError::Cache(format!(
                "缓存落盘失败（{} → {}）：{e}",
                tmp.display(),
                self.path.display()
            )));
        }

        Ok(())
    }

    fn evict_if_needed(entries: &mut HashMap<String, Entry>) {
        if entries.len() <= MAX_ENTRIES {
            return;
        }

        let mut by_time: Vec<(String, u64)> =
            entries.iter().map(|(k, e)| (k.clone(), e.at)).collect();
        by_time.sort_by_key(|(_, at)| std::cmp::Reverse(*at));

        let keep: HashSet<String> = by_time
            .into_iter()
            .take(MAX_ENTRIES * 4 / 5)
            .map(|(k, _)| k)
            .collect();

        entries.retain(|k, _| keep.contains(k));
    }

    pub fn clear() -> Result<Option<PathBuf>> {
        let path = Self::path()?;
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|e| crate::error::PoryError::Cache(format!("删除缓存失败：{e}")))?;
            Ok(Some(path))
        } else {
            Ok(None)
        }
    }
}

pub fn cache_key(
    backend: &str,
    backend_detail: &str,
    from: &str,
    to: &str,
    to_alt: &str,
    text: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(backend.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(backend_detail.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(from.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(to.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(to_alt.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(text.as_bytes());

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 相同的输入产生相同的键() {
        let a = cache_key("mymemory", "", "en", "zh-CN", "", "hello");
        let b = cache_key("mymemory", "", "en", "zh-CN", "", "hello");
        assert_eq!(a, b);
    }

    #[test]
    fn 任何一项变化都会改变键() {
        let base = cache_key("mymemory", "", "en", "zh-CN", "", "hello");

        assert_ne!(base, cache_key("google", "", "en", "zh-CN", "", "hello"));
        assert_ne!(base, cache_key("ai", "gpt-4o", "en", "zh-CN", "", "hello"));
        assert_ne!(base, cache_key("mymemory", "", "ja", "zh-CN", "", "hello"));
        assert_ne!(base, cache_key("mymemory", "", "en", "ja", "", "hello"));
        assert_ne!(
            base,
            cache_key("mymemory", "", "en", "zh-CN", "en", "hello")
        );
        assert_ne!(base, cache_key("mymemory", "", "en", "zh-CN", "", "world"));
    }

    #[test]
    fn 备用目标进键_否则开关互翻会串味() {
        let 关闭互翻 = cache_key("mymemory", "", "auto", "zh-CN", "", "你好世界");
        let 开启互翻 = cache_key("mymemory", "", "auto", "zh-CN", "en", "你好世界");
        assert_ne!(关闭互翻, 开启互翻);
    }

    #[test]
    fn 分隔符防止字段拼接歧义() {
        let a = cache_key("ab", "c", "en", "zh", "", "x");
        let b = cache_key("a", "bc", "en", "zh", "", "x");
        assert_ne!(a, b);
    }

    #[test]
    fn 键是固定长度的十六进制() {
        let k = cache_key("mymemory", "", "en", "zh-CN", "", "hello");
        assert_eq!(k.len(), 64);
        assert!(k.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn 淘汰后条目数不超上限() {
        let mut entries = HashMap::new();
        for i in 0..(MAX_ENTRIES + 100) {
            entries.insert(
                format!("key{i}"),
                Entry {
                    text: format!("v{i}"),
                    at: i as u64,
                },
            );
        }

        Cache::evict_if_needed(&mut entries);

        assert!(entries.len() <= MAX_ENTRIES);
        assert!(entries.contains_key(&format!("key{}", MAX_ENTRIES + 99)));
        assert!(!entries.contains_key("key0"));
    }

    #[test]
    fn 未超上限时不淘汰() {
        let mut entries = HashMap::new();
        entries.insert(
            "a".to_string(),
            Entry {
                text: "x".to_string(),
                at: 1,
            },
        );
        Cache::evict_if_needed(&mut entries);
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn 临时文件与缓存文件同目录且带进程号() {
        let cache = Cache {
            path: PathBuf::from("/tmp/pory-demo/cache.json"),
            entries: HashMap::new(),
            dirty: false,
        };
        let tmp = cache.tmp_path();

        assert_eq!(tmp.parent(), cache.path.parent());
        assert_ne!(tmp, cache.path);
        assert!(
            tmp.to_string_lossy()
                .contains(&std::process::id().to_string()),
            "临时文件名必须含进程号，否则并发进程会互相抢文件"
        );
    }

    #[test]
    fn 目录不存在时保存会自己创建目录() {
        let dir = std::env::temp_dir().join(format!("pory-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("cache.json");

        let mut cache = Cache {
            path: path.clone(),
            entries: HashMap::new(),
            dirty: false,
        };
        cache.insert("k".to_string(), "v".to_string());
        cache.save().expect("目录不存在时也应该保存成功");
        assert!(path.exists(), "save 应该创建父目录并写入缓存文件");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
