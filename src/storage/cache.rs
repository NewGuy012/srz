use crate::config::{NewsTimeframe, PromptOptions, SECS_PER_DAY};
use crate::engine::ServerCapabilities;
use crate::fs_util;
use crate::scraper::ScrapedPage;
use crate::sources::search::{BookMetadata, SearchResult};
use crate::storage::db::{CacheEntryRef, CacheTable, Database};
use crate::system::sha256::sha256_hex;
use crate::system::text_util::{slugify, slugify_unique};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CachedSummary {
    #[serde(default)]
    pub id: i64,
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub word_count: usize,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub pages: usize,
    pub searches: usize,
    pub summaries: usize,
    pub views: usize,
    pub total_files: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicy {
    pub pages_ttl: Duration,
    pub news_ttl: Duration,
    pub search_ttl: Duration,
    pub summaries_ttl: Duration,
    pub views_ttl: Duration,
    pub caps_ttl: Duration,
    pub max_bytes: u64,
    pub auto_prune_interval: Duration,
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self {
            pages_ttl: Duration::from_secs(7 * SECS_PER_DAY),
            news_ttl: Duration::from_secs(2 * 3600),
            search_ttl: Duration::from_secs(14 * SECS_PER_DAY),
            summaries_ttl: Duration::from_secs(90 * SECS_PER_DAY),
            views_ttl: Duration::from_secs(14 * SECS_PER_DAY),
            caps_ttl: Duration::from_secs(7 * SECS_PER_DAY),
            max_bytes: 500 * 1024 * 1024,
            auto_prune_interval: Duration::from_secs(SECS_PER_DAY),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneOptions {
    pub older_than: Option<Duration>,
    pub max_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneStats {
    pub files_removed: usize,
    pub bytes_reclaimed: u64,
}

fn parse_number_and_unit(
    s: &str,
    default_unit: &str,
    type_label: &str,
) -> Result<(u64, String), String> {
    let s = s.trim();
    if s.is_empty() {
        return Err(format!("Empty {} string", type_label));
    }
    let (num_str, unit) = match s.find(|c: char| !c.is_ascii_digit()) {
        Some(idx) => (&s[..idx], s[idx..].trim().to_ascii_lowercase()),
        None => (s, default_unit.to_string()),
    };

    let val: u64 = num_str
        .parse()
        .map_err(|_| format!("Invalid number in {} string: '{}'", type_label, s))?;

    Ok((val, unit))
}

pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let (val, unit) = parse_number_and_unit(s, "d", "duration")?;
    let mult = match unit.as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => SECS_PER_DAY,
        "w" | "week" | "weeks" => 7 * SECS_PER_DAY,
        other => {
            return Err(format!(
                "Unknown duration unit: '{}' (use s, m, h, d, w)",
                other
            ));
        }
    };
    val.checked_mul(mult)
        .map(Duration::from_secs)
        .ok_or_else(|| format!("Duration value out of range: '{}'", s))
}

pub fn parse_bytes(s: &str) -> Result<u64, String> {
    let (val, unit) = parse_number_and_unit(s, "b", "byte size")?;
    const KB: u64 = 1024;
    let mult = match unit.as_str() {
        "b" | "bytes" => 1,
        "k" | "kb" | "kib" => KB,
        "m" | "mb" | "mib" => KB * KB,
        "g" | "gb" | "gib" => KB * KB * KB,
        other => {
            return Err(format!(
                "Unknown byte unit: '{}' (use B, KB, MB, GB)",
                other
            ));
        }
    };
    val.checked_mul(mult)
        .ok_or_else(|| format!("Byte size out of range: '{}'", s))
}

#[derive(Clone)]
pub struct Cache {
    base_dir: PathBuf,
    db_path: PathBuf,
    enabled: bool,
    policy: CachePolicy,
    db: Arc<Mutex<Option<Database>>>,
}

impl Cache {
    pub fn new(enabled: bool) -> Self {
        Self::with_paths(
            crate::fs_util::default_cache_dir(),
            Database::default_path(),
            enabled,
            CachePolicy::default(),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_dir(base_dir: PathBuf, enabled: bool) -> Self {
        let db_path = base_dir.join("srz.db");
        Self::with_paths(base_dir, db_path, enabled, CachePolicy::default())
    }

    fn with_paths(base_dir: PathBuf, db_path: PathBuf, enabled: bool, policy: CachePolicy) -> Self {
        Self {
            base_dir,
            db_path,
            enabled,
            policy,
            db: Arc::new(Mutex::new(None)),
        }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn views_dir(&self) -> PathBuf {
        self.base_dir.join("views")
    }

    pub fn html_view_path_for(&self, title: &str, unique_key: Option<&str>) -> PathBuf {
        let unique_path = self
            .views_dir()
            .join(format!("{}.html", slugify_unique(title, unique_key)));
        if unique_path.exists() {
            return unique_path;
        }
        let legacy_path = self.views_dir().join(format!("{}.html", slugify(title)));
        if legacy_path.exists() {
            return legacy_path;
        }
        unique_path
    }

    pub fn policy(&self) -> &CachePolicy {
        &self.policy
    }

    pub fn set_policy(&mut self, policy: CachePolicy) {
        self.policy = policy;
    }

    /// Opens or reuses the embedded database handle regardless of whether `--no-cache` is set.
    pub fn open_database(&self) -> anyhow::Result<Database> {
        let mut guard = self
            .db
            .lock()
            .map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        if let Some(db) = guard.as_ref() {
            return Ok(db.clone());
        }
        let database = Database::open_at(&self.db_path)?;
        *guard = Some(database.clone());
        Ok(database)
    }

    fn existing_database(&self) -> Option<anyhow::Result<Database>> {
        let has_handle = self.db.lock().is_ok_and(|g| g.is_some());
        (has_handle || self.db_path.exists()).then(|| self.open_database())
    }

    fn cached_db(&self) -> Option<Database> {
        self.enabled.then(|| self.open_database().ok()).flatten()
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        table: CacheTable,
        key: &str,
        ttl: Duration,
    ) -> Option<T> {
        self.cached_db()?.get_cached_json(table, key, ttl)
    }

    fn set_json<T: Serialize + ?Sized>(&self, table: CacheTable, key: &str, value: &T) {
        if let Some(db) = self.cached_db() {
            let _ = db.set_cached_json(table, key, value);
        }
    }

    pub fn stats(&self) -> CacheStats {
        let (views, views_bytes) = Self::dir_stats(&self.views_dir());
        let (pages, pages_bytes, searches, search_bytes, summaries, summaries_bytes) = self
            .existing_database()
            .and_then(|res| res.ok())
            .map(|db| db.cache_stats_breakdown())
            .unwrap_or_default();

        CacheStats {
            pages,
            searches,
            summaries,
            views,
            total_files: pages
                .saturating_add(searches)
                .saturating_add(summaries)
                .saturating_add(views),
            total_bytes: pages_bytes
                .saturating_add(search_bytes)
                .saturating_add(summaries_bytes)
                .saturating_add(views_bytes),
        }
    }

    pub fn clean(&self) -> std::io::Result<CacheStats> {
        let before = self.stats();
        if let Some(db_res) = self.existing_database() {
            let db = db_res.map_err(std::io::Error::other)?;
            db.clear_cache_tables().map_err(std::io::Error::other)?;
        }
        let views = self.views_dir();
        fs_util::reject_symlink(&views, "remove symlinked views directory")?;
        if views.exists() {
            fs::remove_dir_all(views)?;
        }
        Ok(before)
    }

    fn collect_view_files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                if !entry.file_type().is_ok_and(|t| t.is_file()) {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                Some((entry.path(), meta.len(), mtime))
            })
            .collect()
    }

    fn prune_views_older_than(&self, ttl: Duration) -> (usize, u64) {
        let now = SystemTime::now();
        let mut removed = 0usize;
        let mut reclaimed = 0u64;
        for (path, len, mtime) in Self::collect_view_files(&self.views_dir()) {
            if now.duration_since(mtime).is_ok_and(|age| age > ttl) && fs::remove_file(path).is_ok()
            {
                removed += 1;
                reclaimed = reclaimed.saturating_add(len);
            }
        }
        (removed, reclaimed)
    }

    fn prune_lru_all(
        &self,
        db: Option<&Database>,
        max_bytes: u64,
    ) -> std::io::Result<(usize, u64)> {
        let (db_entries, db_bytes) = match db {
            Some(d) => d
                .collect_cache_lru_entries()
                .map_err(std::io::Error::other)?,
            None => (Vec::new(), 0),
        };
        let view_files = Self::collect_view_files(&self.views_dir());
        let views_bytes: u64 = view_files.iter().map(|v| v.1).sum();
        let mut cur_bytes = db_bytes.saturating_add(views_bytes);
        if cur_bytes <= max_bytes {
            return Ok((0, 0));
        }

        enum Target {
            Db(CacheEntryRef),
            View(PathBuf),
        }
        let mut combined: Vec<(Target, u64, u64)> = db_entries
            .into_iter()
            .map(|c| (Target::Db(c.entry), c.cached_at, c.bytes))
            .chain(view_files.into_iter().map(|(p, sz, mtime)| {
                let ts = mtime.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                (Target::View(p), ts, sz)
            }))
            .collect();
        combined.sort_by_key(|e| e.1);

        let mut db_to_remove = Vec::new();
        let mut removed = 0usize;
        let mut reclaimed = 0u64;
        for (target, _, sz) in combined {
            if cur_bytes <= max_bytes {
                break;
            }
            let deleted = match target {
                Target::Db(entry) => {
                    db_to_remove.push(entry);
                    true
                }
                Target::View(path) => fs::remove_file(path).is_ok(),
            };
            if deleted {
                cur_bytes = cur_bytes.saturating_sub(sz);
                reclaimed = reclaimed.saturating_add(sz);
                removed += 1;
            }
        }
        if let Some(d) = db {
            d.remove_cache_entries(&db_to_remove)
                .map_err(std::io::Error::other)?;
        }
        Ok((removed, reclaimed))
    }

    fn run_prune(
        &self,
        options: PruneOptions,
        use_policy_ttls: bool,
    ) -> std::io::Result<PruneStats> {
        let mut stats = PruneStats::default();
        let mut add = |(cnt, bytes): (usize, u64)| {
            stats.files_removed += cnt;
            stats.bytes_reclaimed = stats.bytes_reclaimed.saturating_add(bytes);
        };

        let db = self
            .existing_database()
            .transpose()
            .map_err(std::io::Error::other)?;
        if let Some(max_age) = options.older_than {
            if let Some(ref d) = db {
                add(d
                    .prune_cache_by_age(max_age)
                    .map_err(std::io::Error::other)?);
            }
            add(self.prune_views_older_than(max_age));
        } else if use_policy_ttls || options.max_bytes.is_none() {
            if let Some(ref d) = db {
                add(d
                    .prune_cache_with_ttls(
                        self.policy.pages_ttl,
                        self.policy.search_ttl,
                        self.policy.caps_ttl,
                        Some(self.policy.summaries_ttl),
                    )
                    .map_err(std::io::Error::other)?);
            }
            add(self.prune_views_older_than(self.policy.views_ttl));
        }

        if let Some(max_bytes) = options.max_bytes {
            add(self.prune_lru_all(db.as_ref(), max_bytes)?);
        }

        Ok(stats)
    }

    pub fn prune(&self, options: PruneOptions) -> std::io::Result<PruneStats> {
        self.run_prune(options, false)
    }

    pub fn maybe_auto_prune(&self) -> Option<PruneStats> {
        if !self.enabled || self.policy.auto_prune_interval == Duration::MAX {
            return None;
        }
        let marker = self.base_dir.join(".last_prune");
        let now = SystemTime::now();

        if let Ok(meta) = fs::metadata(&marker)
            && let Ok(mod_time) = meta.modified()
            && let Ok(elapsed) = now.duration_since(mod_time)
            && elapsed < self.policy.auto_prune_interval
        {
            return None;
        }

        let stats = self
            .run_prune(
                PruneOptions {
                    older_than: None,
                    max_bytes: Some(self.policy.max_bytes),
                },
                true,
            )
            .ok()?;
        let _ = fs_util::create_private_dir_all(&self.base_dir);
        let _ = fs_util::write_private_file(&marker, b"");
        Some(stats)
    }

    pub fn format_bytes(bytes: u64) -> String {
        const KB: u64 = 1024;
        const MB: u64 = KB * 1024;
        const GB: u64 = MB * 1024;

        if bytes >= GB {
            format!("{:.1} GB", bytes as f64 / GB as f64)
        } else if bytes >= MB {
            format!("{:.1} MB", bytes as f64 / MB as f64)
        } else if bytes >= KB {
            format!("{:.1} KB", bytes as f64 / KB as f64)
        } else {
            format!("{} B", bytes)
        }
    }

    fn dir_stats(dir: &Path) -> (usize, u64) {
        let files = Self::collect_view_files(dir);
        let bytes = files.iter().map(|v| v.1).sum();
        (files.len(), bytes)
    }

    pub fn get_page(&self, url: &str) -> Option<ScrapedPage> {
        self.get_page_with_ttl(url, self.policy.pages_ttl)
    }

    pub fn get_news_page(&self, url: &str) -> Option<ScrapedPage> {
        self.get_page_with_ttl(url, self.policy.news_ttl)
    }

    fn get_page_with_ttl(&self, url: &str, ttl: Duration) -> Option<ScrapedPage> {
        self.get_json(CacheTable::Pages, &sha256_hex(url.as_bytes()), ttl)
    }

    pub fn set_page(&self, url: &str, page: &ScrapedPage) {
        self.set_json(CacheTable::Pages, &sha256_hex(url.as_bytes()), page);
    }

    fn search_cache_key(prefix: &str, title: &str, author: Option<&str>) -> String {
        let t = title.trim().to_ascii_lowercase();
        let a = author
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        format!("{prefix}{t}:{a}")
    }

    pub fn get_book_metadata(
        &self,
        title: &str,
        author: Option<&str>,
    ) -> Option<Option<BookMetadata>> {
        self.get_json(
            CacheTable::Search,
            &Self::search_cache_key("meta:", title, author),
            self.policy.search_ttl,
        )
    }

    pub fn set_book_metadata(
        &self,
        title: &str,
        author: Option<&str>,
        metadata: &Option<BookMetadata>,
    ) {
        self.set_json(
            CacheTable::Search,
            &Self::search_cache_key("meta:", title, author),
            metadata,
        );
    }

    pub fn get_search_results(
        &self,
        title: &str,
        author: Option<&str>,
    ) -> Option<Vec<SearchResult>> {
        self.get_json(
            CacheTable::Search,
            &Self::search_cache_key("", title, author),
            self.policy.search_ttl,
        )
    }

    pub fn set_search_results(&self, title: &str, author: Option<&str>, results: &[SearchResult]) {
        self.set_json(
            CacheTable::Search,
            &Self::search_cache_key("", title, author),
            results,
        );
    }

    pub fn book_cache_title(title: &str, author: Option<&str>) -> String {
        match author {
            Some(a) if !a.trim().is_empty() => format!("\"{}\" by {}", title.trim(), a.trim()),
            _ => title.trim().to_string(),
        }
    }

    pub fn bundle_cache_title(label: &str, sources: &[String], timeframe: NewsTimeframe) -> String {
        let mut sorted: Vec<&str> = sources.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        let joined = sorted.join("\0");
        let hash = sha256_hex(joined.as_bytes());
        format!(
            "Bundle:{}:{}:{}",
            label.trim(),
            timeframe.display_label(),
            &hash[..16]
        )
    }

    pub fn news_cache_title(topic: &str, timeframe: NewsTimeframe) -> String {
        if crate::sources::news::GoogleNewsClient::is_direct_feed(topic) {
            format!("News: {}", topic.trim())
        } else {
            match timeframe {
                NewsTimeframe::All => format!("News: {}", topic.trim()),
                tf => format!("News: {} ({})", topic.trim(), tf.display_label()),
            }
        }
    }

    pub fn get_summary(
        &self,
        target_type: &str,
        identifier: &str,
        opts: &PromptOptions,
        model: &str,
    ) -> Option<CachedSummary> {
        let ttl = if target_type == "news" {
            self.policy.news_ttl
        } else {
            self.policy.summaries_ttl
        };
        let fp = opts.cache_fingerprint();
        self.cached_db()?.get_cached_summary(
            target_type,
            identifier,
            &opts.style.name,
            model,
            fp.as_deref(),
            ttl,
        )
    }

    pub fn get_server_capabilities(
        &self,
        endpoint: &str,
        model: &str,
    ) -> Option<ServerCapabilities> {
        let db = self.cached_db()?;
        let caps: ServerCapabilities =
            db.get_cached_json(CacheTable::Caps, endpoint, self.policy.caps_ttl)?;
        if caps.model_id == model {
            Some(caps)
        } else {
            let _ = db.remove_cached_entry(CacheTable::Caps, endpoint);
            None
        }
    }

    pub fn set_server_capabilities(&self, caps: &ServerCapabilities) {
        self.set_json(CacheTable::Caps, &caps.endpoint, caps);
    }
}

#[cfg(test)]
mod tests {
    use super::super::make_summary;
    use super::*;
    use crate::config::{ResolvedStyle, SummaryStyle};
    use crate::storage::db::NewSummaryRecord;

    fn prompt_opts(style: SummaryStyle) -> PromptOptions {
        PromptOptions {
            style: ResolvedStyle::from_builtin(style),
            lang: None,
            focus: None,
        }
    }

    fn test_cache() -> (crate::fs_util::TempDir, Cache) {
        let tmp = crate::fs_util::tempdir().expect("Failed to create temporary directory");
        let cache = Cache::with_dir(tmp.path().to_path_buf(), true);
        (tmp, cache)
    }

    fn make_page(url: &str, title: &str, content: &str, word_count: usize) -> ScrapedPage {
        ScrapedPage {
            url: url.to_string(),
            title: Some(title.to_string()),
            content: content.to_string(),
            word_count,
        }
    }

    #[test]
    fn test_cache_roundtrip_disabled_and_clean() {
        let (tmp, cache) = test_cache();
        let url = "https://example.com";
        assert!(cache.get_page(url).is_none());
        cache.set_page(url, &make_page(url, "Example", "Body", 1));
        assert_eq!(
            cache.get_page(url).unwrap().title.as_deref(),
            Some("Example")
        );

        cache.set_book_metadata(
            "The Hobbit",
            None,
            &Some(BookMetadata {
                canonical_title: "The Hobbit".into(),
                author: Some("Tolkien".into()),
                first_publish_year: Some(1937),
                work_key: None,
            }),
        );
        assert!(
            cache
                .get_book_metadata("  the hobbit ", None)
                .unwrap()
                .is_some()
        );

        let caps = ServerCapabilities {
            endpoint: "http://localhost:9931".into(),
            model_id: "gemma-4".into(),
            n_ctx: 32768,
            backend_kind: "llama.cpp".into(),
        };
        cache.set_server_capabilities(&caps);
        assert_eq!(
            cache
                .get_server_capabilities("http://localhost:9931", "gemma-4")
                .unwrap()
                .n_ctx,
            32768
        );
        assert!(
            cache
                .get_server_capabilities("http://localhost:9931", "other")
                .is_none()
        );
        assert!(
            cache
                .get_server_capabilities("http://localhost:9931", "gemma-4")
                .is_none()
        );
        drop(cache);

        let disabled = Cache::with_dir(tmp.path().to_path_buf(), false);
        let db = disabled.open_database().unwrap();
        let key = Cache::book_cache_title("Dune", None);
        db.record_summary(
            &NewSummaryRecord {
                style: SummaryStyle::Detailed.as_str(),
                ..make_summary(
                    "book",
                    "\"Dune\"",
                    Some("Frank Herbert"),
                    None,
                    "Great novel.",
                )
            },
            Some(&key),
            None,
        )
        .unwrap();
        assert!(
            disabled
                .get_summary(
                    "book",
                    &key,
                    &prompt_opts(SummaryStyle::Detailed),
                    "gemma-4"
                )
                .is_none()
        );
        assert_eq!(disabled.stats().pages, 1);
        drop(db);
        drop(disabled);

        let reopened = Cache::with_dir(tmp.path().to_path_buf(), true);
        assert!(
            reopened
                .get_summary(
                    "book",
                    &key,
                    &prompt_opts(SummaryStyle::Detailed),
                    "gemma-4"
                )
                .is_some()
        );
        assert!(reopened.clean().unwrap().total_files >= 2);
        assert_eq!(reopened.stats().total_files, 0);
    }

    #[test]
    fn test_parse_duration_and_bytes() {
        for (input, secs) in [
            ("60s", 60),
            ("30m", 1800),
            ("24h", 86400),
            ("2w", 14 * 86400),
            ("5", 5 * 86400),
        ] {
            assert_eq!(parse_duration(input).unwrap(), Duration::from_secs(secs));
        }
        for invalid in ["invalid", "-5d", "1.5d", "NaN", "1000000000000000000000d"] {
            assert!(parse_duration(invalid).is_err(), "{invalid}");
        }
        for (input, bytes) in [
            ("500b", 500),
            ("10kb", 10 * 1024),
            ("500MB", 500 * 1024 * 1024),
            ("1048576", 1048576),
        ] {
            assert_eq!(parse_bytes(input).unwrap(), bytes);
        }
        for invalid in [
            "notabytes",
            "-500mb",
            "1.5b",
            "NaN",
            "9999999999999999999999999GB",
        ] {
            assert!(parse_bytes(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn test_cache_ttl_and_timeframe_discrimination() {
        let (_tmp, mut cache) = test_cache();
        cache.policy.pages_ttl = Duration::from_secs(60);

        let url = "https://expiring.com";
        cache.set_page(url, &make_page(url, "Expiring", "Temporary content", 2));
        assert!(cache.get_page(url).is_some());

        let db = cache.open_database().unwrap();
        db.backdate_for_test(url, 120);
        assert!(cache.get_page(url).is_none());
        db.backdate_for_test(url, 10800);
        assert!(cache.get_news_page(url).is_none());

        let news_key = Cache::news_cache_title("python language news", NewsTimeframe::Week);
        db.record_summary(
            &NewSummaryRecord {
                model: "default",
                ..make_summary(
                    "news",
                    "News: python language news",
                    None,
                    None,
                    "Python 3.13.",
                )
            },
            Some(&news_key),
            None,
        )
        .unwrap();
        assert!(
            cache
                .get_summary(
                    "news",
                    &news_key,
                    &prompt_opts(SummaryStyle::Concise),
                    "default"
                )
                .is_some()
        );
        assert!(
            cache
                .get_summary(
                    "news",
                    &Cache::news_cache_title("python language news", NewsTimeframe::Day),
                    &prompt_opts(SummaryStyle::Concise),
                    "default"
                )
                .is_none()
        );
        db.backdate_for_test("News: python language news", 10800);
        assert!(
            cache
                .get_summary(
                    "news",
                    &news_key,
                    &prompt_opts(SummaryStyle::Concise),
                    "default"
                )
                .is_none()
        );
    }

    #[test]
    fn test_cache_prune_age_lru_and_auto_prune() {
        let (tmp, mut cache) = test_cache();
        let body = "A".repeat(1000);
        for i in 0..5 {
            let url = format!("https://example.com/{i}");
            cache.set_page(&url, &make_page(&url, &format!("Page {i}"), &body, 100));
        }
        cache.set_book_metadata("Dune", None, &None);
        let db = cache.open_database().unwrap();
        for i in 0..5 {
            db.backdate_for_test(&format!("https://example.com/{i}"), (4 - i) * 600);
        }

        let lru = cache
            .prune(PruneOptions {
                older_than: None,
                max_bytes: Some(2500),
            })
            .unwrap();
        assert!(lru.files_removed > 0 && lru.bytes_reclaimed > 0);
        assert!(cache.stats().total_bytes <= 2500);
        assert!(cache.get_page("https://example.com/0").is_none());
        assert!(cache.get_page("https://example.com/4").is_some());

        let age = cache
            .prune(PruneOptions {
                older_than: Some(Duration::from_secs(300)),
                max_bytes: None,
            })
            .unwrap();
        assert!(age.files_removed > 0);

        // Auto-prune respects per-table TTLs (14d search entry survives 7d pages_ttl).
        cache.policy.auto_prune_interval = Duration::from_secs(60);
        assert!(cache.maybe_auto_prune().is_some());
        assert!(cache.get_book_metadata("Dune", None).is_some());
        assert!(tmp.path().join(".last_prune").exists());
        assert!(cache.maybe_auto_prune().is_none());

        // `auto_prune = false` (Duration::MAX) must never prune even without `.last_prune`.
        let _ = std::fs::remove_file(tmp.path().join(".last_prune"));
        cache.set_page(
            "https://example.com/keep",
            &make_page("https://example.com/keep", "Keep", &body, 100),
        );
        cache
            .open_database()
            .unwrap()
            .backdate_for_test("https://example.com/keep", 10_000_000);
        cache.policy.auto_prune_interval = Duration::MAX;
        assert!(cache.maybe_auto_prune().is_none());
        assert!(!tmp.path().join(".last_prune").exists());

        fs_util::create_private_dir_all(&cache.views_dir()).unwrap();
        fs_util::write_private_file(&cache.views_dir().join("big.html"), vec![b'V'; 3000]).unwrap();
        cache
            .prune(PruneOptions {
                older_than: None,
                max_bytes: Some(2000),
            })
            .unwrap();
        assert_eq!(cache.stats().views, 0);
        assert!(cache.stats().total_bytes <= 2000);

        let empty_tmp = crate::fs_util::tempdir().unwrap();
        let empty_cache = Cache::with_dir(empty_tmp.path().to_path_buf(), true);
        assert_eq!(
            empty_cache.prune(PruneOptions::default()).unwrap(),
            PruneStats::default()
        );
        assert!(!empty_cache.db_path().exists());

        let sources_ab = vec![
            "https://lobste.rs/rss".to_string(),
            "rust programming".to_string(),
        ];
        let sources_ba = vec![
            "rust programming".to_string(),
            "https://lobste.rs/rss".to_string(),
        ];
        assert_eq!(
            Cache::bundle_cache_title("morning", &sources_ab, NewsTimeframe::Day),
            Cache::bundle_cache_title("morning", &sources_ba, NewsTimeframe::Day)
        );
        assert_ne!(
            Cache::bundle_cache_title("morning", &sources_ab, NewsTimeframe::Day),
            Cache::bundle_cache_title("morning", &sources_ab, NewsTimeframe::Week)
        );
        assert_ne!(
            Cache::bundle_cache_title("morning", &sources_ab, NewsTimeframe::Day),
            Cache::bundle_cache_title(
                "morning",
                &["rust programming".to_string()],
                NewsTimeframe::Day
            )
        );
    }
}
