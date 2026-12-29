use crate::config::NewsTimeframe;
use crate::scraper::{
    ScrapedPage, WebScraper, clean_html_snippet, collapse_whitespace, validate_public_http_url,
};
use crate::system::text_util::{decode_html_entities, is_http_url, url_encode};
use crate::system::xml::{XmlEvent, XmlScanner, xml_attr, xml_local_name};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::time::Duration;

pub const MAX_NEWS_LIMIT: usize = 50;
pub const MAX_BUNDLE_SOURCES: usize = 20;
const MAX_OPML_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
struct NewsArticleItem {
    title: String,
    google_link: String,
    source_name: Option<String>,
    pub_date: Option<String>,
    snippet: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewsDigestSource {
    pub title: String,
    pub source_name: String,
    pub url: String,
    pub pub_date: Option<String>,
    pub content: String,
    pub word_count: usize,
}

#[derive(Clone)]
pub struct GoogleNewsClient {
    client: reqwest::Client,
}

impl GoogleNewsClient {
    pub fn from_scraper(scraper: &WebScraper) -> Self {
        Self {
            client: scraper.client().clone(),
        }
    }

    pub fn is_direct_feed(topic: &str) -> bool {
        is_http_url(topic.trim())
    }

    pub fn search_url_for_topic(topic: &str) -> String {
        let trimmed = topic.trim();
        if Self::is_direct_feed(trimmed) {
            trimmed.to_string()
        } else {
            format!("https://news.google.com/search?q={}", url_encode(trimmed))
        }
    }

    /// Queries Google News RSS for a topic/timeframe, or fetches a direct RSS/Atom/JSON feed URL.
    async fn fetch_feed(
        &self,
        topic: &str,
        timeframe: NewsTimeframe,
        limit: usize,
    ) -> Result<Vec<NewsArticleItem>> {
        let trimmed = topic.trim();
        let endpoint = if Self::is_direct_feed(trimmed) {
            validate_public_http_url(trimmed)?;
            trimmed.to_string()
        } else {
            let suffix = timeframe.as_google_query_suffix();
            let query = if suffix.is_empty() || trimmed.contains("when:") {
                trimmed.to_string()
            } else {
                format!("{trimmed} {suffix}")
            };

            format!(
                "https://news.google.com/rss/search?q={}&hl=en-US&gl=US&ceid=US:en",
                url_encode(&query)
            )
        };

        let body = crate::scraper::fetch_text_limited(
            self.client.get(&endpoint).timeout(Duration::from_secs(15)),
            crate::scraper::MAX_SCRAPE_BYTES,
            &format!("syndication feed from {endpoint}"),
        )
        .await?;
        Ok(parse_feed_items(&body, limit.clamp(1, MAX_NEWS_LIMIT)))
    }

    async fn resolve_article_url(&self, google_url: &str) -> Option<String> {
        if let Some(direct) = decode_google_news_url(google_url) {
            return Some(direct);
        }

        let base64_id = extract_article_id(google_url)?;

        // Must use /rss/articles/ because /articles/ triggers Google HTTP 429 protection.
        // Include locale params directly to avoid an extra 302 redirect round-trip.
        let page_url =
            format!("https://news.google.com/rss/articles/{base64_id}?hl=en-US&gl=US&ceid=US:en");
        let html = crate::scraper::fetch_text_limited(
            self.client.get(&page_url).timeout(Duration::from_secs(6)),
            crate::scraper::MAX_SCRAPE_BYTES,
            "Google News article page",
        )
        .await
        .ok()?;
        let (sig, ts) = extract_gnews_sig_ts(&html)?;

        let payload = serde_json::json!([
            "garturlreq",
            [
                [
                    "X",
                    "X",
                    ["X", "X"],
                    null,
                    null,
                    1,
                    1,
                    "US:en",
                    null,
                    1,
                    null,
                    null,
                    null,
                    null,
                    null,
                    0,
                    1
                ],
                "X",
                "X",
                1,
                [1, 1, 1],
                1,
                1,
                null,
                0,
                0,
                null,
                0
            ],
            base64_id,
            ts,
            sig
        ]);
        let envelope = serde_json::json!([[["Fbv4je", payload.to_string(), null, "generic"]]]);
        let form_body = format!("f.req={}", url_encode(&envelope.to_string()));

        let rpc_text = crate::scraper::fetch_text_limited(
            self.client
                .post("https://news.google.com/_/DotsSplashUi/data/batchexecute")
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/x-www-form-urlencoded;charset=UTF-8",
                )
                .body(form_body)
                .timeout(Duration::from_secs(4)),
            128 * 1024,
            "Google News batchexecute",
        )
        .await
        .ok()?;
        parse_batchexecute_destination_url(&rpc_text)
    }

    /// Fetches and normalizes top news articles concurrently, consulting and populating `cache` when provided.
    pub async fn collect_news_articles_with_cache(
        &self,
        topic: &str,
        timeframe: NewsTimeframe,
        limit: usize,
        scraper: &WebScraper,
        cache: Option<&crate::cache::Cache>,
    ) -> Result<Vec<NewsDigestSource>> {
        let target_limit = limit.clamp(1, MAX_NEWS_LIMIT);
        let fetch_limit = target_limit.saturating_mul(5).clamp(15, MAX_NEWS_LIMIT);
        let feed_items = self.fetch_feed(topic, timeframe, fetch_limit).await?;
        if feed_items.is_empty() {
            let tip = match (Self::is_direct_feed(topic), timeframe) {
                (true, _) => "",
                (false, NewsTimeframe::Day) => {
                    " Try expanding the recency timeframe with `-t week`, `-t month`, or `-t all`, or broadening the topic search terms."
                }
                (false, NewsTimeframe::Week) => {
                    " Try expanding the recency timeframe with `-t month` or `-t all`, or broadening the topic search terms."
                }
                (false, NewsTimeframe::Month) => {
                    " Try expanding the recency timeframe with `-t all`, or broadening the topic search terms."
                }
                (false, NewsTimeframe::All) => " Try broadening the topic search terms.",
            };
            anyhow::bail!(
                "No recent articles found in feed for '{}' ({}){}",
                topic,
                timeframe.display_label(),
                tip
            );
        }

        self.collect_items_with_cache(topic, feed_items, target_limit, scraper, cache)
            .await
    }

    /// Fetches a bundle of feeds/topics concurrently, interleaves items round-robin, and scrapes top articles.
    pub async fn collect_bundle_articles_with_cache(
        &self,
        bundle_label: &str,
        sources: &[String],
        timeframe: NewsTimeframe,
        limit: usize,
        scraper: &WebScraper,
        cache: Option<&crate::cache::Cache>,
    ) -> Result<Vec<NewsDigestSource>> {
        if sources.is_empty() {
            anyhow::bail!("Feed bundle '{bundle_label}' contains no sources");
        }
        let target_limit = limit.clamp(1, MAX_NEWS_LIMIT);
        let fetch_limit = target_limit.saturating_mul(5).clamp(15, MAX_NEWS_LIMIT);
        let per_feed_limit =
            (fetch_limit / sources.len().clamp(1, MAX_BUNDLE_SOURCES)).clamp(4, MAX_NEWS_LIMIT);

        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, source) in sources.iter().take(MAX_BUNDLE_SOURCES).enumerate() {
            let client = self.clone();
            let src = source.clone();
            let permit_sem = sem.clone();
            join_set.spawn(async move {
                let Ok(_permit) = permit_sem.acquire().await else {
                    return (idx, src, Err(anyhow::anyhow!("Feed fetch cancelled")));
                };
                let res = client.fetch_feed(&src, timeframe, per_feed_limit).await;
                (idx, src, res)
            });
        }

        let mut per_source: BTreeMap<usize, Vec<NewsArticleItem>> = BTreeMap::new();
        let mut any_success = false;
        let mut last_err = None;
        while let Some(res) = join_set.join_next().await {
            if let Ok((idx, src, feed_res)) = res {
                match feed_res {
                    Ok(items) => {
                        any_success = true;
                        per_source.insert(idx, items);
                    }
                    Err(err) => {
                        crate::ui::Ui::warn(&format!(
                            "Feed '{}' failed ({err}); continuing with remaining sources.",
                            crate::ui::sanitize_title(&src)
                        ));
                        last_err = Some(err);
                    }
                }
            }
        }

        if !any_success {
            return Err(last_err.unwrap_or_else(|| {
                anyhow::anyhow!("All feeds in '{bundle_label}' failed to load")
            }));
        }

        let interleaved =
            interleave_and_dedup_items(per_source.into_values().collect(), fetch_limit);
        if interleaved.is_empty() {
            anyhow::bail!(
                "No recent articles found across feed bundle '{}' ({}).",
                bundle_label,
                timeframe.display_label()
            );
        }

        self.collect_items_with_cache(bundle_label, interleaved, target_limit, scraper, cache)
            .await
    }

    async fn collect_items_with_cache(
        &self,
        label: &str,
        feed_items: Vec<NewsArticleItem>,
        target_limit: usize,
        scraper: &WebScraper,
        cache: Option<&crate::cache::Cache>,
    ) -> Result<Vec<NewsDigestSource>> {
        const MAX_CONCURRENT_NEWS_SCRAPES: usize = 6;

        let mut collected: BTreeMap<usize, NewsDigestSource> = BTreeMap::new();
        let mut uncached_items: Vec<(usize, NewsArticleItem)> = Vec::new();

        for (idx, item) in feed_items.into_iter().enumerate() {
            let cached_page = cache.and_then(|c| {
                c.get_news_page(&item.google_link).or_else(|| {
                    decode_google_news_url(&item.google_link).and_then(|u| c.get_news_page(&u))
                })
            });

            if let Some(page) = cached_page
                && page.word_count > 60
                && !is_google_news_link(&page.url)
            {
                let url = if is_google_news_link(&item.google_link) {
                    page.url
                } else {
                    item.google_link.clone()
                };
                collected.insert(
                    idx,
                    make_digest_source(
                        &item,
                        url,
                        page.content,
                        page.word_count,
                        page.title.as_deref(),
                    ),
                );
            } else {
                uncached_items.push((idx, item));
            }
        }

        let have_top_k = |map: &BTreeMap<usize, NewsDigestSource>, pending: &BTreeSet<usize>| {
            map.keys()
                .nth(target_limit.saturating_sub(1))
                .is_some_and(|&cutoff| pending.first().is_none_or(|&min_p| min_p > cutoff))
        };

        if !have_top_k(&collected, &BTreeSet::new()) && !uncached_items.is_empty() {
            let semaphore =
                std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_NEWS_SCRAPES));
            let mut join_set = tokio::task::JoinSet::new();
            let mut pending_indices = BTreeSet::new();

            for (idx, item) in uncached_items {
                pending_indices.insert(idx);
                let client = self.clone();
                let scraper_cloned = scraper.clone();
                let sem = semaphore.clone();
                join_set.spawn(async move {
                    let Ok(_permit) = sem.acquire().await else {
                        return (idx, item.google_link, None);
                    };

                    if is_safe_article_url(&item.google_link)
                        && let Some(src) = snippet_digest_source(&item, 150)
                    {
                        return (idx, item.google_link, Some(src));
                    }

                    let is_gnews = is_google_news_link(&item.google_link);
                    let resolved_url = client.resolve_article_url(&item.google_link).await;

                    let direct_url = match resolved_url {
                        Some(u) => u,
                        None if !is_gnews => item.google_link.clone(),
                        None => {
                            let src = is_safe_article_url(&item.google_link)
                                .then(|| snippet_digest_source(&item, 20))
                                .flatten();
                            return (idx, item.google_link, src);
                        }
                    };

                    if is_google_news_link(&direct_url) || !is_safe_article_url(&direct_url) {
                        return (idx, item.google_link, None);
                    }

                    let scraped = tokio::time::timeout(
                        Duration::from_secs(4),
                        scraper_cloned.scrape(&direct_url),
                    )
                    .await;

                    let src = if let Ok(Ok(page)) = scraped
                        && page.word_count > 60
                    {
                        Some(make_digest_source(
                            &item,
                            direct_url,
                            page.content,
                            page.word_count,
                            page.title.as_deref(),
                        ))
                    } else {
                        snippet_digest_source(&item, 20).map(|mut s| {
                            s.url = direct_url;
                            s
                        })
                    };
                    (idx, item.google_link, src)
                });
            }

            while let Some(res) = join_set.join_next().await {
                if let Ok((idx, google_link, maybe_source)) = res {
                    pending_indices.remove(&idx);
                    if let Some(source) = maybe_source {
                        if let Some(c) = cache
                            && source.word_count > 60
                            && !is_google_news_link(&source.url)
                            && is_safe_article_url(&source.url)
                        {
                            cache_scraped_news_page(c, &source, &google_link);
                        }
                        collected.insert(idx, source);
                    }

                    if have_top_k(&collected, &pending_indices) {
                        join_set.abort_all();
                        break;
                    }
                }
            }
        }

        if collected.is_empty() {
            anyhow::bail!(
                "Found headlines for '{}', but none of the article pages could be scraped.",
                label
            );
        }

        Ok(collected.into_values().take(target_limit).collect())
    }
}

/// Parses an OPML subscription file into validated public HTTP(S) feed URLs (capped at `MAX_BUNDLE_SOURCES`).
pub fn parse_opml_feed_urls(path: &Path) -> Result<Vec<String>> {
    let bytes = crate::fs_util::read_file_bytes_limited(path, MAX_OPML_BYTES, true, "OPML file")?;
    let xml = std::str::from_utf8(&bytes)
        .with_context(|| format!("OPML file {:?} is not valid UTF-8", path))?;
    let mut scanner = XmlScanner::new(xml);
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    let mut truncated = false;

    while let Some(ev) = scanner.next_event() {
        let XmlEvent::Start { name, attrs, .. } = ev else {
            continue;
        };
        if !xml_local_name(name).eq_ignore_ascii_case("outline") {
            continue;
        }
        let Some(raw_url) = xml_attr(attrs, "xmlUrl") else {
            continue;
        };
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            continue;
        }
        validate_public_http_url(trimmed).with_context(|| {
            format!(
                "Invalid or unsafe feed URL in OPML file: {}",
                crate::ui::sanitize_title(trimmed)
            )
        })?;
        let canonical = trimmed.to_string();
        if seen.insert(canonical.clone()) {
            if urls.len() >= MAX_BUNDLE_SOURCES {
                truncated = true;
                break;
            }
            urls.push(canonical);
        }
    }

    if truncated {
        crate::ui::Ui::warn(&format!(
            "OPML file contains more than {MAX_BUNDLE_SOURCES} feeds; using the first {MAX_BUNDLE_SOURCES}."
        ));
    }
    anyhow::ensure!(
        !urls.is_empty(),
        "No valid feed URLs (`xmlUrl`) found in OPML file {:?}",
        path
    );
    Ok(urls)
}

fn interleave_and_dedup_items(
    feeds: Vec<Vec<NewsArticleItem>>,
    max_items: usize,
) -> Vec<NewsArticleItem> {
    if feeds.is_empty() || max_items == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(max_items);
    let mut seen_links = HashSet::new();
    let mut seen_titles = HashSet::new();
    let mut cursors = vec![0usize; feeds.len()];

    loop {
        let mut progressed = false;
        for (feed, cursor) in feeds.iter().zip(cursors.iter_mut()) {
            while let Some(item) = feed.get(*cursor) {
                *cursor += 1;
                let norm_link = item.google_link.trim().trim_end_matches('/').to_string();
                let norm_title = item.title.trim().to_ascii_lowercase();
                if !seen_links.insert(norm_link) || !seen_titles.insert(norm_title) {
                    continue;
                }
                out.push(item.clone());
                progressed = true;
                if out.len() >= max_items {
                    return out;
                }
                break;
            }
        }
        if !progressed {
            break;
        }
    }
    out
}

fn cache_scraped_news_page(cache: &crate::cache::Cache, source: &NewsDigestSource, raw_link: &str) {
    let page_record = ScrapedPage {
        url: source.url.clone(),
        title: Some(source.title.clone()),
        content: source.content.clone(),
        word_count: source.word_count,
    };
    cache.set_page(&source.url, &page_record);
    // CBMi links decode offline during lookup, so only cache opaque RPC links under raw_link.
    if source.url != raw_link
        && is_safe_article_url(raw_link)
        && decode_google_news_url(raw_link).is_none()
    {
        cache.set_page(raw_link, &page_record);
    }
}

fn make_digest_source(
    item: &NewsArticleItem,
    url: String,
    content: String,
    word_count: usize,
    title_override: Option<&str>,
) -> NewsDigestSource {
    NewsDigestSource {
        title: title_override
            .map(str::to_string)
            .unwrap_or_else(|| item.title.clone()),
        source_name: item
            .source_name
            .clone()
            .unwrap_or_else(|| "Source".to_string()),
        url,
        pub_date: item.pub_date.clone(),
        content,
        word_count,
    }
}

fn snippet_digest_source(item: &NewsArticleItem, min_words: usize) -> Option<NewsDigestSource> {
    let snip = item.snippet.as_ref()?;
    let wc = snip.split_whitespace().count();
    (wc >= min_words)
        .then(|| make_digest_source(item, item.google_link.clone(), snip.clone(), wc, None))
}

fn extract_gnews_sig_ts(html: &str) -> Option<(String, i64)> {
    let mut sig = None;
    let mut ts = None;
    let mut scanner = XmlScanner::new(html).skip_boilerplate(false);
    while let Some(ev) = scanner.next_event() {
        if let XmlEvent::Start { attrs, .. } = ev {
            if sig.is_none()
                && let Some(val) = xml_attr(attrs, "data-n-a-sg")
            {
                let s = val.trim();
                if s.is_empty()
                    || s.len() > 512
                    || s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
                {
                    return None;
                }
                sig = Some(s.to_string());
            }
            if ts.is_none()
                && let Some(val) = xml_attr(attrs, "data-n-a-ts")
            {
                ts = val.trim().parse::<i64>().ok();
            }
            if let (Some(s), Some(t)) = (&sig, ts) {
                return Some((s.clone(), t));
            }
        }
    }
    None
}

fn parse_feed_items(body: &str, limit: usize) -> Vec<NewsArticleItem> {
    if limit == 0 {
        return Vec::new();
    }
    if body.trim_start().starts_with('{') {
        return parse_json_feed(body, limit);
    }
    parse_rss_items(body, limit)
}

fn parse_json_feed(json_str: &str, limit: usize) -> Vec<NewsArticleItem> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };
    let feed_title = val
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let Some(entries) = val.get("items").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(title) = entry
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(link) = entry
            .get("url")
            .or_else(|| entry.get("external_url"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|u| is_http_url(u))
        else {
            continue;
        };
        let snippet = entry
            .get("content_text")
            .and_then(|v| v.as_str())
            .map(collapse_whitespace)
            .or_else(|| {
                entry
                    .get("content_html")
                    .or_else(|| entry.get("summary"))
                    .and_then(|v| v.as_str())
                    .map(clean_html_snippet)
            })
            .filter(|s| !s.is_empty());
        let source_name = entry
            .get("authors")
            .and_then(|a| a.as_array())
            .and_then(|arr| arr.first())
            .or_else(|| entry.get("author"))
            .and_then(|a| a.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| feed_title.clone());
        let pub_date = entry
            .get("date_published")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(NewsArticleItem {
            title: title.to_string(),
            google_link: link.to_string(),
            source_name,
            pub_date,
            snippet,
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

#[derive(Default)]
struct RssEntry {
    title: String,
    link: String,
    id: String,
    pub_date: Option<String>,
    source: Option<String>,
    author: Option<String>,
    author_plain: String,
    snippet: Option<String>,
}

impl RssEntry {
    fn into_item(self, feed_source: &Option<String>) -> Option<NewsArticleItem> {
        let google_link = if !self.link.is_empty() {
            self.link
        } else if is_http_url(self.id.trim()) {
            self.id.trim().to_string()
        } else {
            return None;
        };
        if self.title.is_empty() {
            return None;
        }
        let source_name = self
            .source
            .or(self.author)
            .or_else(|| {
                self.title
                    .rsplit_once(" - ")
                    .map(|(_, s)| s.trim().to_string())
            })
            .or_else(|| feed_source.clone());
        Some(NewsArticleItem {
            title: self.title,
            google_link,
            source_name,
            pub_date: self.pub_date,
            snippet: self.snippet,
        })
    }
}

fn parse_rss_items(xml: &str, limit: usize) -> Vec<NewsArticleItem> {
    let mut scanner = XmlScanner::new(xml);
    let mut items = Vec::new();
    let mut feed_source: Option<String> = None;
    let mut in_entry = false;
    let mut in_author = false;
    let mut cur = RssEntry::default();

    while let Some(ev) = scanner.next_event() {
        match ev {
            XmlEvent::Start {
                name,
                attrs,
                is_empty,
            } => {
                let local = xml_local_name(name);
                if (local.eq_ignore_ascii_case("item") || local.eq_ignore_ascii_case("entry"))
                    && !is_empty
                {
                    in_entry = true;
                    in_author = false;
                    cur = RssEntry::default();
                } else if in_entry {
                    if in_author {
                        if local.eq_ignore_ascii_case("name") && !is_empty {
                            let n = scanner.read_text(name).trim().to_string();
                            if !n.is_empty() {
                                cur.author = Some(n);
                            }
                        } else if !is_empty {
                            let _ = scanner.read_text(name);
                        }
                        continue;
                    }
                    if local.eq_ignore_ascii_case("title") && !is_empty {
                        let text = scanner.read_text(name);
                        if cur.title.is_empty() {
                            cur.title = text.trim().to_string();
                        }
                    } else if local.eq_ignore_ascii_case("link") {
                        let is_alt = xml_attr(attrs, "rel")
                            .is_none_or(|r| r.trim().eq_ignore_ascii_case("alternate"));
                        if cur.link.is_empty()
                            && is_alt
                            && let Some(href) = xml_attr(attrs, "href")
                        {
                            let trimmed = href.trim();
                            if is_http_url(trimmed) {
                                cur.link = trimmed.to_string();
                            }
                        }
                        if !is_empty {
                            let text = scanner.read_text(name);
                            let trimmed = text.trim();
                            if cur.link.is_empty() && is_http_url(trimmed) {
                                cur.link = trimmed.to_string();
                            }
                        }
                    } else if (local.eq_ignore_ascii_case("guid")
                        || local.eq_ignore_ascii_case("id"))
                        && !is_empty
                    {
                        let text = scanner.read_text(name);
                        if cur.id.is_empty() {
                            cur.id = text.trim().to_string();
                        }
                    } else if (local.eq_ignore_ascii_case("pubdate")
                        || local.eq_ignore_ascii_case("published")
                        || local.eq_ignore_ascii_case("updated"))
                        && !is_empty
                    {
                        let text = scanner.read_text(name);
                        let trimmed = text.trim();
                        if cur.pub_date.is_none() && !trimmed.is_empty() {
                            cur.pub_date = Some(trimmed.to_string());
                        }
                    } else if local.eq_ignore_ascii_case("source") && !is_empty {
                        let cleaned = scanner.read_text(name).trim().to_string();
                        if cur.source.is_none() && !cleaned.is_empty() {
                            cur.source = Some(cleaned);
                        }
                    } else if local.eq_ignore_ascii_case("author") && !is_empty {
                        in_author = true;
                        cur.author_plain.clear();
                    } else if (local.eq_ignore_ascii_case("description")
                        || local.eq_ignore_ascii_case("summary")
                        || local.eq_ignore_ascii_case("content")
                        || local.eq_ignore_ascii_case("encoded"))
                        && !is_empty
                    {
                        let cleaned = clean_html_snippet(&scanner.read_text(name));
                        if !cleaned.is_empty()
                            && cur
                                .snippet
                                .as_ref()
                                .is_none_or(|existing| cleaned.len() > existing.len())
                        {
                            cur.snippet = Some(cleaned);
                        }
                    }
                } else if local.eq_ignore_ascii_case("title") && feed_source.is_none() && !is_empty
                {
                    let text = scanner.read_text(name);
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        feed_source = Some(trimmed.to_string());
                    }
                }
            }
            XmlEvent::Text(t) if in_author => {
                cur.author_plain.push_str(decode_html_entities(t).as_ref())
            }
            XmlEvent::CData(c) if in_author => cur.author_plain.push_str(c),
            XmlEvent::End { name } => {
                let local = xml_local_name(name);
                if local.eq_ignore_ascii_case("author") && in_author {
                    in_author = false;
                    if cur.author.is_none() {
                        let plain = cur.author_plain.trim();
                        if !plain.is_empty() {
                            cur.author = Some(plain.to_string());
                        }
                    }
                } else if local.eq_ignore_ascii_case("item") || local.eq_ignore_ascii_case("entry")
                {
                    in_entry = false;
                    if let Some(item) = std::mem::take(&mut cur).into_item(&feed_source) {
                        items.push(item);
                        if items.len() >= limit {
                            break;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    items
}

fn decode_google_news_url(url: &str) -> Option<String> {
    let id = extract_article_id(url)?;
    if !id.starts_with("CBMi") {
        return None;
    }
    let raw = decode_base64_url_safe(&id)?;
    extract_url_from_protobuf(&raw)
}

fn decode_base64_url_safe(input: &str) -> Option<Vec<u8>> {
    let clean = input.trim_end_matches('=');
    let mut out = Vec::with_capacity((clean.len() * 3) / 4 + 4);
    let mut buf = 0u32;
    let mut bits = 0;

    for b in clean.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32;

        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn is_safe_article_url(url: &str) -> bool {
    validate_public_http_url(url.trim()).is_ok()
}

fn read_preceding_varint_len(raw: &[u8], pos: usize) -> Option<usize> {
    if pos >= 2 && (raw[pos - 2] & 0x80) != 0 && (raw[pos - 1] & 0x80) == 0 {
        let len = ((raw[pos - 2] & 0x7f) as usize) | (((raw[pos - 1] & 0x7f) as usize) << 7);
        return (len >= 128 && pos + len <= raw.len()).then_some(len);
    }
    if pos >= 1 && (raw[pos - 1] & 0x80) == 0 {
        let len = raw[pos - 1] as usize;
        return (len < 128 && pos + len <= raw.len()).then_some(len);
    }
    None
}

fn extract_url_from_protobuf(raw: &[u8]) -> Option<String> {
    const SCHEMES: &[&[u8]] = &[b"https://", b"http://"];
    for scheme in SCHEMES {
        if let Some(pos) = raw.windows(scheme.len()).position(|w| w == *scheme) {
            if let Some(len) = read_preceding_varint_len(raw, pos)
                && len >= scheme.len()
                && let Ok(s) = std::str::from_utf8(&raw[pos..pos + len])
                && !s
                    .chars()
                    .any(|c| c == ' ' || c == '"' || c == '<' || c == '>')
                && is_safe_article_url(s)
            {
                return Some(s.to_string());
            }

            let mut end = pos;
            while end < raw.len() {
                let b = raw[end];
                if (33..=126).contains(&b) && !matches!(b, b'"' | b'\'' | b'<' | b'>' | b'*') {
                    end += 1;
                } else {
                    break;
                }
            }
            if let Ok(s) = std::str::from_utf8(&raw[pos..end])
                && is_safe_article_url(s)
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn parse_google_news_url(url: &str) -> Option<reqwest::Url> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.host_str() == Some("news.google.com"))
        .then_some(parsed)
}

fn is_google_news_link(url: &str) -> bool {
    parse_google_news_url(url).is_some()
}

fn extract_article_id(url: &str) -> Option<String> {
    let parsed = parse_google_news_url(url)?;
    let path = parsed.path().trim_start_matches('/');
    let rest = path
        .strip_prefix("rss/articles/")
        .or_else(|| path.strip_prefix("articles/"))?;
    let id = rest.split('/').next()?;
    (!id.is_empty()
        && id.len() <= 2048
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=')))
    .then(|| id.to_string())
}

fn parse_batchexecute_destination_url(text: &str) -> Option<String> {
    let clean = text.trim();
    let json_text = clean.strip_prefix(")]}'").unwrap_or(clean).trim();
    let candidate = json_text
        .lines()
        .find(|line| line.trim_start().starts_with('['))
        .unwrap_or(json_text);
    let parsed: serde_json::Value = serde_json::from_str(candidate.trim()).ok()?;

    let payload_str = parsed
        .as_array()
        .and_then(|arr| {
            arr.iter().find_map(|entry| {
                let entry_arr = entry.as_array()?;
                (entry_arr.get(1)?.as_str() == Some("Fbv4je"))
                    .then(|| entry_arr.get(2)?.as_str())
                    .flatten()
            })
        })
        .or_else(|| parsed.pointer("/0/2")?.as_str())?;

    let inner: serde_json::Value = serde_json::from_str(payload_str).ok()?;
    let trimmed = inner.pointer("/1")?.as_str()?.trim();
    is_safe_article_url(trimmed).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_feed_rss_atom_json_and_edge_cases() {
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Feed</title>
            <item>
                <title>Pens Points - PensBurgh</title>
                <link>https://news.google.com/rss/articles/CBMi12345?oc=5</link>
                <pubDate>Fri, 23 Oct 2026 10:00:00 GMT</pubDate>
                <source url="https://pensburgh.com">PensBurgh</source>
                <description><![CDATA[<p>a<b>b</b>! &amp; 3 < 5.</p>]]></description>
            </item>
            <item>
                <title>Special &quot;Q&quot; &amp; &apos;A&apos;</title>
                <guid>https://example.com/guid-link</guid>
                <description>Plain &amp; entity</description>
            </item>
            <item><title>XSS</title><link>javascript:alert(1)</link></item>
        </channel></rss>"#;
        let items = parse_feed_items(rss, 2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].source_name.as_deref(), Some("PensBurgh"));
        assert_eq!(items[0].snippet.as_deref(), Some("ab! & 3 < 5."));
        assert_eq!(items[1].title, "Special \"Q\" & 'A'");
        assert_eq!(items[1].google_link, "https://example.com/guid-link");
        assert_eq!(items[1].snippet.as_deref(), Some("Plain & entity"));

        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
            <title>Atom Title</title>
            <link rel="enclosure" href="https://example.com/audio.mp3"/>
            <link rel="alternate" href="https://example.com/atom-1"/>
            <updated>2026-10-23T18:30:02Z</updated>
            <author><name>John Doe</name><email>john@example.com</email></author>
        </entry></feed>"#;
        let atom_items = parse_feed_items(atom, 5);
        assert_eq!(atom_items.len(), 1);
        assert_eq!(atom_items[0].google_link, "https://example.com/atom-1");
        assert_eq!(atom_items[0].source_name.as_deref(), Some("John Doe"));

        let json_feed = r#"{"version":"https://jsonfeed.org/version/1.1","title":"JF","items":[{"title":"JSON Item","url":"https://example.com/j1","content_text":"Hello world"}]}"#;
        let jf_items = parse_feed_items(json_feed, 5);
        assert_eq!(jf_items.len(), 1);
        assert_eq!(jf_items[0].google_link, "https://example.com/j1");
        assert_eq!(jf_items[0].source_name.as_deref(), Some("JF"));
    }

    #[test]
    fn test_google_news_decoding_validation_and_rpc() {
        let long_url = format!("https://example.com/{}/story.html", "a".repeat(130));
        let long_link = "https://NEWS.GOOGLE.COM/rss/articles/CBMioQFodHRwczovL2V4YW1wbGUuY29tL2FhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWEvc3RvcnkuaHRtbCoDZm9v";
        assert_eq!(
            decode_google_news_url(long_link).as_deref(),
            Some(long_url.as_str())
        );
        assert_eq!(
            decode_google_news_url("https://news.google.com/articles/CBIi98765"),
            None
        );

        for bad in [
            "https://attacker.com/articles/CBMi12345",
            "https://example.com/?q=/articles/CBMi12345",
            "https://news.google.com/articles/../../etc/passwd",
            "https://news.google.com/rss/articles/CBMiFmh0dHA6Ly8xMjcuMC4wLjEvYWRtaW4qA2Zvbw",
        ] {
            assert_eq!(decode_google_news_url(bad), None, "should reject {bad}");
        }

        let sig_html = r#"<head><script>if (a<b && s==="can't") { var x = '<div data-n-a-sg="fake">'; }</script></head><body><div data-n-a-sg="ABC123xyz" data-n-a-ts="1714200000"></div></body>"#;
        assert_eq!(
            extract_gnews_sig_ts(sig_html),
            Some(("ABC123xyz".to_string(), 1714200000))
        );

        let rpc_framed = ")]}'\n\n123\n[[\"wrb.fr\",\"Fbv4je\",\"[\\\"garturlres\\\",\\\"https://www.infoworld.com/article/4217735/rustup.html\\\",1]\",null,null,null,\"generic\"]]";
        assert_eq!(
            parse_batchexecute_destination_url(rpc_framed).as_deref(),
            Some("https://www.infoworld.com/article/4217735/rustup.html")
        );

        for blocked in [
            "javascript:alert(1)",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            let rpc = serde_json::json!([[
                "wrb.fr",
                "Fbv4je",
                serde_json::json!(["garturlres", blocked]).to_string()
            ]])
            .to_string();
            assert_eq!(parse_batchexecute_destination_url(&rpc), None);
        }
    }

    #[test]
    fn test_parse_opml_feed_urls_and_security_guards() {
        let tmp = crate::fs_util::tempdir().unwrap();
        let opml_path = tmp.path().join("feeds.opml");
        let valid_opml = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>Subs</title></head>
  <body>
    <outline text="Tech">
      <outline type="rss" text="Lobsters" xmlUrl="https://lobste.rs/rss" />
      <outline type="rss" text="Rust" xmlUrl="https://blog.rust-lang.org/feed.xml" />
      <outline type="rss" text="Dup" xmlUrl="https://lobste.rs/rss" />
    </outline>
    <outline text="FolderWithoutUrl" />
  </body>
</opml>"#;
        std::fs::write(&opml_path, valid_opml).unwrap();
        assert_eq!(
            parse_opml_feed_urls(&opml_path).unwrap(),
            vec![
                "https://lobste.rs/rss".to_string(),
                "https://blog.rust-lang.org/feed.xml".to_string(),
            ]
        );

        let cap_path = tmp.path().join("many.opml");
        let many_outlines: String = (0..(MAX_BUNDLE_SOURCES + 5))
            .map(|i| {
                format!("<outline type=\"rss\" xmlUrl=\"https://example.com/feed-{i}.xml\" />")
            })
            .collect();
        std::fs::write(
            &cap_path,
            format!("<opml version=\"2.0\"><body>{many_outlines}</body></opml>"),
        )
        .unwrap();
        assert_eq!(
            parse_opml_feed_urls(&cap_path).unwrap().len(),
            MAX_BUNDLE_SOURCES
        );

        let ssrf_path = tmp.path().join("ssrf.opml");
        std::fs::write(
            &ssrf_path,
            r#"<opml><body><outline xmlUrl="http://127.0.0.1/private.xml" /></body></opml>"#,
        )
        .unwrap();
        assert!(parse_opml_feed_urls(&ssrf_path).is_err());

        let empty_path = tmp.path().join("empty.opml");
        std::fs::write(
            &empty_path,
            r#"<opml><body><outline text="Empty" /></body></opml>"#,
        )
        .unwrap();
        assert!(parse_opml_feed_urls(&empty_path).is_err());

        #[cfg(unix)]
        {
            let sym_path = tmp.path().join("sym.opml");
            std::os::unix::fs::symlink(&opml_path, &sym_path).unwrap();
            assert!(
                parse_opml_feed_urls(&sym_path)
                    .unwrap_err()
                    .to_string()
                    .contains("symlink")
            );
        }
    }

    #[test]
    fn test_interleave_and_dedup_items() {
        let mk = |title: &str, link: &str| NewsArticleItem {
            title: title.to_string(),
            google_link: link.to_string(),
            source_name: None,
            pub_date: None,
            snippet: None,
        };
        let feed_a = vec![
            mk("A1", "https://a.com/1"),
            mk("A2", "https://a.com/2"),
            mk("A3", "https://a.com/3"),
        ];
        let feed_b = vec![
            mk("B1", "https://b.com/1"),
            mk("A1 dup link", "https://a.com/1/"),
            mk("  a2  ", "https://b.com/other"),
            mk("B2", "https://b.com/2"),
        ];
        let interleaved = interleave_and_dedup_items(vec![feed_a, feed_b], 4);
        let titles: Vec<&str> = interleaved.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, vec!["A1", "B1", "A2", "B2"]);
        assert!(interleave_and_dedup_items(vec![], 5).is_empty());
    }

    #[test]
    fn test_cbmi_news_cache_writes_single_entry() {
        let tmp = crate::fs_util::tempdir().unwrap();
        let cache = crate::cache::Cache::with_dir(tmp.path().to_path_buf(), true);
        let cbmi_link = "https://NEWS.GOOGLE.COM/rss/articles/CBMioQFodHRwczovL2V4YW1wbGUuY29tL2FhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWEvc3RvcnkuaHRtbCoDZm9v";
        let decoded = decode_google_news_url(cbmi_link).unwrap();
        let src = NewsDigestSource {
            title: "Story".into(),
            source_name: "Example".into(),
            url: decoded.clone(),
            pub_date: None,
            content: "Body ".repeat(80),
            word_count: 80,
        };
        cache_scraped_news_page(&cache, &src, cbmi_link);
        assert!(cache.get_news_page(&decoded).is_some());
        assert!(cache.get_news_page(cbmi_link).is_none());
        assert_eq!(cache.stats().pages, 1);

        let opaque = "https://news.google.com/articles/CBIi98765";
        cache_scraped_news_page(&cache, &src, opaque);
        assert!(cache.get_news_page(opaque).is_some());
        assert_eq!(cache.stats().pages, 2);
    }
}
