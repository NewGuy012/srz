use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

pub const SECS_PER_DAY: u64 = 86_400;
pub(crate) const MAX_ASK_SOURCES: usize = 10;
const DEFAULT_NEWS_LIMIT: usize = 5;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

pub(crate) fn sorted_keys<V>(map: &HashMap<String, V>) -> Vec<&str> {
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn lookup_ci<'a, V>(map: &'a HashMap<String, V>, key: &str) -> Option<(&'a String, &'a V)> {
    map.get_key_value(key)
        .or_else(|| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)))
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SummaryStyle {
    /// Concise summary with key takeaways
    Concise,
    /// Detailed comprehensive summary
    Detailed,
    /// Bulleted key points
    Bullets,
}

impl SummaryStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Concise => "concise",
            Self::Detailed => "detailed",
            Self::Bullets => "bullets",
        }
    }

    fn from_str_name(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("concise") {
            Some(Self::Concise)
        } else if trimmed.eq_ignore_ascii_case("detailed") {
            Some(Self::Detailed)
        } else if trimmed.eq_ignore_ascii_case("bullets") {
            Some(Self::Bullets)
        } else {
            None
        }
    }

    /// Default completion token limit suited for each style when not explicitly overridden.
    pub fn default_max_tokens(&self) -> u32 {
        match self {
            Self::Concise => 1536,
            Self::Bullets => 2048,
            Self::Detailed => 8192,
        }
    }

    fn prompt_guidance(&self) -> &'static str {
        match self {
            Self::Concise => {
                "Provide a concise, high-level summary capturing the core message in 2-3 brief paragraphs."
            }
            Self::Detailed => {
                "Provide a detailed, structured summary covering all major sections, themes, arguments, and conclusions."
            }
            Self::Bullets => {
                "Provide a structured summary formatted as clear, concise bullet points highlighting key insights."
            }
        }
    }
}

const DEFAULT_CUSTOM_STYLE_MAX_TOKENS: u32 = 2048;
const MAX_LANG_CHARS: usize = 64;
const MAX_FOCUS_CHARS: usize = 512;
const MAX_STYLE_PROMPT_CHARS: usize = 4096;

#[derive(Clone, Default, Debug, Deserialize, PartialEq, Eq)]
pub struct StyleConfig {
    pub prompt: String,
    pub max_tokens: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedStyle {
    pub name: String,
    pub prompt: String,
    pub default_max_tokens: u32,
    pub is_builtin: bool,
}

impl ResolvedStyle {
    pub fn from_builtin(style: SummaryStyle) -> Self {
        Self {
            name: style.as_str().to_string(),
            prompt: style.prompt_guidance().to_string(),
            default_max_tokens: style.default_max_tokens(),
            is_builtin: true,
        }
    }

    pub fn resolve(raw_name: &str, custom_styles: &HashMap<String, StyleConfig>) -> Result<Self> {
        let name = validate_inline_option("--style", raw_name, 64)?;
        if let Some((matched_name, cfg)) = lookup_ci(custom_styles, name) {
            let prompt = cfg.prompt.trim();
            if prompt.is_empty() {
                anyhow::bail!(
                    "Custom style '{matched_name}' in config.toml must have a non-empty prompt"
                );
            }
            if prompt
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                anyhow::bail!(
                    "Custom style '{matched_name}' prompt contains unsupported control characters"
                );
            }
            if prompt.chars().count() > MAX_STYLE_PROMPT_CHARS {
                anyhow::bail!(
                    "Custom style '{matched_name}' prompt exceeds maximum length of {MAX_STYLE_PROMPT_CHARS} characters"
                );
            }
            if cfg.max_tokens == Some(0) {
                anyhow::bail!("Custom style '{matched_name}' max_tokens must be greater than 0");
            }
            return Ok(Self {
                name: matched_name.clone(),
                prompt: prompt.to_string(),
                default_max_tokens: cfg.max_tokens.unwrap_or(DEFAULT_CUSTOM_STYLE_MAX_TOKENS),
                is_builtin: false,
            });
        }

        if let Some(builtin) = SummaryStyle::from_str_name(name) {
            return Ok(Self::from_builtin(builtin));
        }

        let safe_name = crate::ui::sanitize_title(name);
        if custom_styles.is_empty() {
            anyhow::bail!(
                "Unknown summary style '{safe_name}'. Built-in styles: concise, bullets, detailed"
            );
        }
        anyhow::bail!(
            "Unknown summary style '{safe_name}'. Built-in styles: concise, bullets, detailed (custom: {})",
            sorted_keys(custom_styles).join(", ")
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptOptions {
    pub style: ResolvedStyle,
    pub lang: Option<String>,
    pub focus: Option<String>,
}

impl PromptOptions {
    /// Returns a 16-hex-char cache-key fingerprint when custom style/lang/focus alters output.
    /// Built-in styles with no `--lang` and no `--focus` return `None` for legacy key compatibility.
    pub fn cache_fingerprint(&self) -> Option<String> {
        if self.style.is_builtin && self.lang.is_none() && self.focus.is_none() {
            return None;
        }
        let mut raw = String::new();
        raw.push_str(&self.style.prompt);
        raw.push('\0');
        if let Some(lang) = &self.lang {
            raw.push_str(&lang.to_lowercase());
        }
        raw.push('\0');
        if let Some(focus) = &self.focus {
            raw.push_str(focus);
        }
        let hex = crate::system::sha256::sha256_hex(raw.as_bytes());
        Some(hex[..16].to_string())
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NewsTimeframe {
    /// Past 24 hours / current day
    Day,
    /// Past 7 days / week
    Week,
    /// Past 30 days / month
    Month,
    /// Any time / all results (recency-ranked)
    #[default]
    All,
}

impl NewsTimeframe {
    pub fn as_google_query_suffix(&self) -> &'static str {
        match self {
            Self::Day => "when:1d",
            Self::Week => "when:7d",
            Self::Month => "when:30d",
            Self::All => "",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Day => "today / past 24 hours",
            Self::Week => "past week",
            Self::Month => "past month",
            Self::All => "all time",
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PagingMode {
    /// Automatically page output when it exceeds terminal height
    #[default]
    Auto,
    /// Always page output through a terminal pager
    Always,
    /// Never page output
    Never,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExportFormat {
    /// Markdown vault with Obsidian/Logseq frontmatter
    #[default]
    Markdown,
    /// Structured JSON file
    Json,
    /// Comma-separated values (CSV)
    Csv,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// Bourne Again SHell (bash)
    Bash,
    /// Elvish shell
    Elvish,
    /// Friendly Interactive SHell (fish)
    Fish,
    /// PowerShell
    #[value(name = "powershell")]
    PowerShell,
    /// Z SHell (zsh)
    Zsh,
}

#[inline]
fn redact_secret(secret: &str) -> &'static str {
    if secret.trim().is_empty() {
        ""
    } else {
        "[REDACTED]"
    }
}

#[derive(Parser)]
#[command(
    name = "srz",
    version,
    about = "Modular CLI to summarize web links, documents, books, news, and Q&A using local LLMs",
    long_about = "A fast, modular CLI that extracts and summarizes web pages, YouTube transcripts, \
                  local PDF/EPUB/DOCX/PPTX/text documents, stdin, books, and news feeds via OpenAI-compatible \
                  backends (llama.cpp, Ollama, LM Studio, vLLM, or cloud endpoints)."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Local OpenAI-compatible base URL
    #[arg(long, global = true, default_value = "http://localhost:9931/v1")]
    pub base_url: String,

    /// Model ID matching your backend (auto-detected from `/v1/models` when omitted)
    #[arg(long, global = true)]
    pub model: Option<String>,

    /// OpenAI API key (prefer OPENAI_API_KEY env var or config.toml to avoid shell history exposure)
    #[arg(long, global = true, default_value = "")]
    pub api_key: String,

    /// Output summary style (built-in: concise, bullets, detailed, or custom `[styles.<name>]`)
    #[arg(long, global = true, default_value = "concise")]
    pub style: String,

    /// Output language for summaries and answers (e.g. "English", "Japanese", "Spanish")
    #[arg(long, global = true)]
    pub lang: Option<String>,

    /// Optional focus or custom instruction for the summary
    #[arg(long, global = true)]
    pub focus: Option<String>,

    #[arg(skip)]
    resolved_style: Option<ResolvedStyle>,

    /// Maximum tokens to generate (defaults to the active `--style` preset)
    #[arg(long, global = true)]
    pub max_tokens: Option<u32>,

    /// Override context window size in tokens (auto-detected from server by default)
    #[arg(long = "context-window", global = true)]
    pub context_window: Option<usize>,

    /// Bypass local cache and force fresh web scraping and LLM summarization
    #[arg(long, global = true)]
    pub no_cache: bool,

    /// Path to optional config file (defaults to platform srz config.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Named configuration profile from config.toml to use
    #[arg(long, global = true)]
    pub profile: Option<String>,

    /// Save the summary to an output file
    #[arg(short, long, global = true)]
    pub output: Option<PathBuf>,

    /// Suppress status messages, spinners, and diagnostics
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Display verbose diagnostic and timing logs
    #[arg(short, long, global = true)]
    pub verbose: bool,

    /// Format output as machine-readable JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Automatically open the styled HTML summary in the default web browser
    #[arg(short = 'b', long, global = true)]
    pub open: bool,

    /// Stream LLM output tokens live to stdout as they are generated
    #[arg(long, global = true)]
    pub stream: bool,

    /// Stream full raw model reasoning trace to stderr
    #[arg(long = "show-thinking", alias = "thinking", global = true)]
    pub show_thinking: bool,

    /// Control terminal paging of summary output
    #[arg(long, global = true, value_enum, default_value = "auto")]
    pub paging: PagingMode,

    /// Output raw, unstyled Markdown without terminal formatting or ANSI colors
    #[arg(long, global = true)]
    pub plain: bool,
}

impl fmt::Debug for Cli {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cli")
            .field("command", &self.command)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &redact_secret(&self.api_key))
            .field("style", &self.style)
            .field("lang", &self.lang)
            .field("focus", &self.focus)
            .field("max_tokens", &self.max_tokens)
            .field("context_window", &self.context_window)
            .field("no_cache", &self.no_cache)
            .field("config", &self.config)
            .field("profile", &self.profile)
            .field("output", &self.output)
            .field("quiet", &self.quiet)
            .field("verbose", &self.verbose)
            .field("json", &self.json)
            .field("open", &self.open)
            .field("stream", &self.stream)
            .field("show_thinking", &self.show_thinking)
            .field("paging", &self.paging)
            .field("plain", &self.plain)
            .finish()
    }
}

#[derive(Subcommand, Debug, PartialEq, Eq)]
pub enum Commands {
    /// Summarize a webpage, YouTube video, or remote PDF URL
    Web {
        /// HTTP(S) URL to summarize (webpage, YouTube video, or remote PDF)
        url: String,

        /// Attach one or more tags to the saved summary (repeatable or comma-separated)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Summarize a local document (PDF, EPUB, DOCX, PPTX, HTML, Markdown, JSON, or plain text)
    Document {
        /// Path to the local document file
        path: String,

        /// Attach one or more tags to the saved summary (repeatable or comma-separated)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Summarize a book using Open Library, Wikipedia, and web synopses
    Book {
        /// Book title
        title: String,

        /// Optional author name to disambiguate the book
        #[arg(short, long)]
        author: Option<String>,

        /// Attach one or more tags to the saved summary (repeatable or comma-separated)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Summarize text piped from standard input
    Stdin {
        /// Attach one or more tags to the saved summary (repeatable or comma-separated)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Manage the local disk cache (dir, size, clean, prune)
    Cache {
        #[command(subcommand)]
        action: CacheCommand,
    },
    /// Manage srz configuration (path, show, init)
    Config {
        #[command(subcommand)]
        action: ConfigSubcommand,
    },
    /// View recent summarization history and metrics
    History {
        /// Maximum entries to display
        #[arg(short, long, default_value_t = 10)]
        limit: usize,

        /// Filter history by tag (all specified tags must match)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Display a saved summary from your library by entry ID
    Show {
        /// Library entry ID (shown as `[#ID]` in `history` and `find`)
        id: i64,
    },
    /// Display aggregate library and LLM performance statistics
    Stats,
    /// Search your offline summarized library by keyword or tag
    Find {
        /// Keyword or query to search for across titles, tags, and summaries
        query: Option<String>,

        /// Filter search results by tag (all specified tags must match)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// List available models from the local LLM backend
    Models,
    /// Diagnose system health, LLM connectivity, database, and cache
    Doctor,
    /// Recommend optimal model, context window, and ready launch commands for your machine
    Recommend,
    /// Generate and view the standalone HTML library dashboard
    Index,
    /// Launch the interactive terminal UI library explorer
    #[command(alias = "tui", alias = "library")]
    Browse,
    /// Export summarized library to Markdown, JSON, or CSV
    Export {
        /// Target export format
        #[arg(short, long, value_enum, default_value = "markdown")]
        format: ExportFormat,

        /// Output destination path (directory for markdown vault; file for json/csv)
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Ask questions grounded on a webpage, document, book, saved summary, or latest read
    #[command(alias = "chat")]
    Ask {
        /// Optional question to ask (omit to enter interactive chat mode)
        question: Option<String>,

        /// Ground Q&A on an HTTP(S) URL (webpage, YouTube video, or remote PDF)
        #[arg(long, value_name = "URL", group = "ask_source")]
        web: Option<String>,

        /// Ground Q&A on a local document file
        #[arg(long, value_name = "PATH", group = "ask_source")]
        document: Option<String>,

        /// Ground Q&A on a book title (resolved via online synopsis / Open Library)
        #[arg(long, value_name = "TITLE", group = "ask_source")]
        book: Option<String>,

        /// Optional author name when using `--book`
        #[arg(long, value_name = "AUTHOR")]
        author: Option<String>,

        /// Ground Q&A on a saved summary in your local library
        #[arg(long, value_name = "QUERY", group = "ask_source")]
        library: Option<String>,

        /// Ground Q&A on a specific saved summary by library entry ID
        #[arg(long, value_name = "ID", group = "ask_source")]
        id: Option<i64>,

        /// Filter or ground Q&A on library summaries matching tag(s)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,

        /// Maximum library entries to include in multi-source Q&A (1-10)
        #[arg(long = "sources", default_value_t = 5, value_name = "N")]
        sources: usize,

        /// Run in interactive multi-turn chat mode
        #[arg(short, long)]
        interactive: bool,

        /// List saved Q&A chat sessions
        #[arg(long)]
        chats: bool,

        /// Resume an existing chat session by its session ID
        #[arg(long)]
        resume: Option<i64>,

        /// Print the complete transcript of a past chat session
        #[arg(long)]
        show_chat: Option<i64>,

        /// Delete a saved chat session by its session ID
        #[arg(long)]
        delete_chat: Option<i64>,
    },
    /// Search and summarize latest news on a topic, feed URL, `@bundle`, or OPML file
    News {
        /// Topic, search phrase, direct feed URL, or `@bundle` name from config.toml
        topic: Option<String>,
        /// Path to a local OPML subscription file
        #[arg(long, value_name = "PATH")]
        opml: Option<PathBuf>,
        /// Timeframe for news recency (defaults to bundle setting or `all`)
        #[arg(short = 't', long, value_enum)]
        timeframe: Option<NewsTimeframe>,
        /// Maximum number of top articles to aggregate and summarize (defaults to bundle setting or 5)
        #[arg(short, long)]
        limit: Option<usize>,
        /// Attach one or more tags to the saved summary (repeatable or comma-separated)
        #[arg(long = "tag", action = clap::ArgAction::Append, value_name = "TAG")]
        tags: Vec<String>,
    },
    /// Generate shell auto-completion script
    Completions {
        /// Target shell to generate completions for
        #[arg(value_enum)]
        shell: Shell,
    },
    /// Check for and install the latest srz release
    Upgrade {
        /// Only check if an update is available without downloading or installing
        #[arg(short, long)]
        check: bool,

        /// Force reinstall even if already on the latest version
        #[arg(short, long)]
        force: bool,

        /// Install a specific version (e.g. "0.2.0" or "v0.2.0")
        #[arg(long)]
        version: Option<String>,
    },
}

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum CacheCommand {
    /// Print the cache directory path
    Dir,
    /// Show total disk usage and entry counts in the cache
    Size,
    /// Remove cached entries (pages, search, summaries, views)
    #[command(alias = "clear", alias = "purge", alias = "wipe")]
    Clean {
        /// Also reset and wipe the analytics/history database
        #[arg(long)]
        reset_db: bool,
    },
    /// Prune expired or old cached entries based on retention policy
    Prune {
        /// Remove entries older than duration (e.g. 7d, 24h, 30m, 60s, 2w)
        #[arg(long)]
        older_than: Option<String>,

        /// Evict oldest entries until cache size is within limit (e.g. 500MB, 1GB, 50MB)
        #[arg(long)]
        max_size: Option<String>,
    },
}

#[derive(Subcommand, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSubcommand {
    /// Print the config file path and existence status
    Path,
    /// Display active configuration
    Show,
    /// Generate a default config.toml template
    Init,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AskSource {
    #[default]
    Latest,
    Resume(i64),
    Web(String),
    Document(PathBuf),
    Book {
        title: String,
        author: Option<String>,
    },
    LibraryScope {
        query: Option<String>,
        tags: Vec<String>,
        max_sources: usize,
    },
    LibraryId(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsTarget {
    TopicOrFeed(String),
    Bundle { name: String, sources: Vec<String> },
    Opml { path: PathBuf },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolvedAction<'a> {
    Web {
        url: &'a str,
        tags: Vec<String>,
    },
    Document {
        path: PathBuf,
        tags: Vec<String>,
    },
    Book {
        title: &'a str,
        author: Option<&'a str>,
        tags: Vec<String>,
    },
    Stdin {
        tags: Vec<String>,
    },
    News {
        target: NewsTarget,
        timeframe: NewsTimeframe,
        limit: usize,
        tags: Vec<String>,
    },
    Ask {
        source: AskSource,
        question: Option<String>,
        interactive: bool,
        list_chats: bool,
        show_chat: Option<i64>,
        delete_chat: Option<i64>,
    },
    Cache(&'a CacheCommand),
    Config(ConfigSubcommand),
    History {
        limit: usize,
        tags: Vec<String>,
    },
    Show {
        id: i64,
    },
    Stats,
    Find {
        query: Option<&'a str>,
        tags: Vec<String>,
    },
    Models,
    Doctor,
    Recommend,
    Index,
    Browse,
    Export {
        format: ExportFormat,
        output: &'a Path,
    },
    Completions {
        shell: Shell,
    },
    Upgrade {
        check: bool,
        force: bool,
        version: Option<&'a str>,
    },
}

fn validate_http_url<'a>(label: &str, url: &'a str) -> Result<&'a str> {
    let trimmed = url.trim();
    if !crate::system::text_util::is_http_url(trimmed) {
        anyhow::bail!(
            "{label} requires an http:// or https:// URL (got '{}')",
            crate::ui::sanitize_title(trimmed)
        );
    }
    Ok(trimmed)
}

fn validate_doc_path(flag: &str, url_flag: &str, path: &str) -> Result<PathBuf> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        anyhow::bail!("{flag} path must not be empty");
    }
    if crate::system::text_util::is_http_url(trimmed) {
        anyhow::bail!("{flag} only accepts local file paths; use {url_flag} for URLs");
    }
    Ok(expand_tilde(trimmed))
}

fn validate_non_empty<'a>(label: &str, value: &'a str) -> Result<&'a str> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        anyhow::bail!("{label} must not be empty");
    }
    Ok(trimmed)
}

fn validate_inline_option<'a>(label: &str, value: &'a str, max_chars: usize) -> Result<&'a str> {
    let trimmed = validate_non_empty(label, value)?;
    if trimmed.chars().any(char::is_control) {
        anyhow::bail!("{label} must not contain control characters");
    }
    if trimmed.chars().count() > max_chars {
        anyhow::bail!("{label} exceeds maximum length of {max_chars} characters");
    }
    Ok(trimmed)
}

fn validate_news_limit(limit: Option<usize>) -> Result<usize> {
    let resolved = limit.unwrap_or(DEFAULT_NEWS_LIMIT);
    let max_limit = crate::sources::news::MAX_NEWS_LIMIT;
    if resolved == 0 || resolved > max_limit {
        anyhow::bail!("--limit must be between 1 and {max_limit}");
    }
    Ok(resolved)
}

fn normalize_news_source(src: &str) -> String {
    if crate::sources::news::GoogleNewsClient::is_direct_feed(src) {
        src.to_string()
    } else {
        clean_news_query(src)
    }
}

fn trim_non_empty(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

impl Cli {
    /// Returns the resolved style (`config.styles` or built-in preset).
    fn resolved_style(&self) -> ResolvedStyle {
        self.resolved_style.clone().unwrap_or_else(|| {
            ResolvedStyle::resolve(&self.style, &HashMap::new())
                .unwrap_or_else(|_| ResolvedStyle::from_builtin(SummaryStyle::Concise))
        })
    }

    /// Returns the resolved prompt options (`style`, `lang`, `focus`).
    pub fn prompt_options(&self) -> PromptOptions {
        PromptOptions {
            style: self.resolved_style(),
            lang: trim_non_empty(self.lang.as_deref()).map(str::to_string),
            focus: trim_non_empty(self.focus.as_deref()).map(str::to_string),
        }
    }

    /// Returns the explicit `--max-tokens` / config value or the active `--style` default.
    pub fn effective_max_tokens(&self) -> u32 {
        self.max_tokens
            .unwrap_or_else(|| self.resolved_style().default_max_tokens)
    }

    pub fn stream_mode<'a>(&self, header_title: &'a str) -> crate::llm::StreamMode<'a> {
        if self.stream && self.output.is_none() {
            if self.json {
                crate::llm::StreamMode::JsonLines
            } else {
                crate::llm::StreamMode::Stdout { header_title }
            }
        } else {
            crate::llm::StreamMode::Buffered
        }
    }

    fn validate_global_options(&self) -> Result<()> {
        validate_non_empty("--base-url", &self.base_url)?;
        if let Some(ref model) = self.model {
            validate_non_empty("--model", model)?;
        }
        if let Some(lang) = self.lang.as_deref() {
            validate_inline_option("--lang", lang, MAX_LANG_CHARS)?;
        }
        if let Some(focus) = self.focus.as_deref() {
            validate_inline_option("--focus", focus, MAX_FOCUS_CHARS)?;
        }
        if self.max_tokens == Some(0) {
            anyhow::bail!("--max-tokens must be greater than 0");
        }
        if self.context_window == Some(0) {
            anyhow::bail!("--context-window must be greater than 0");
        }
        Ok(())
    }

    pub fn resolve_action(&self, config: &Config) -> Result<ResolvedAction<'_>> {
        if self.resolved_style.is_none() {
            self.validate_global_options()?;
            ResolvedStyle::resolve(&self.style, &config.styles)?;
        }
        match &self.command {
            Commands::Web { url, tags } => Ok(ResolvedAction::Web {
                url: validate_http_url("`srz web`", url)?,
                tags: crate::db::normalize_tags(tags)?,
            }),
            Commands::Document { path, tags } => Ok(ResolvedAction::Document {
                path: validate_doc_path("`srz document`", "`srz web`", path)?,
                tags: crate::db::normalize_tags(tags)?,
            }),
            Commands::Book {
                title,
                author,
                tags,
            } => Ok(ResolvedAction::Book {
                title: validate_non_empty("Book title", title)?,
                author: trim_non_empty(author.as_deref()),
                tags: crate::db::normalize_tags(tags)?,
            }),
            Commands::Stdin { tags } => Ok(ResolvedAction::Stdin {
                tags: crate::db::normalize_tags(tags)?,
            }),
            Commands::Cache { action } => Ok(ResolvedAction::Cache(action)),
            Commands::Config { action } => Ok(ResolvedAction::Config(*action)),
            Commands::History { limit, tags } => {
                if *limit == 0 {
                    anyhow::bail!("--limit must be greater than 0");
                }
                Ok(ResolvedAction::History {
                    limit: *limit,
                    tags: crate::db::normalize_tags(tags)?,
                })
            }
            Commands::Show { id } => {
                if *id <= 0 {
                    anyhow::bail!("Summary ID must be greater than 0");
                }
                Ok(ResolvedAction::Show { id: *id })
            }
            Commands::Stats => Ok(ResolvedAction::Stats),
            Commands::Find { query, tags } => {
                let norm_tags = crate::db::normalize_tags(tags)?;
                let clean_query = match query.as_deref() {
                    Some(q) => Some(validate_non_empty("Search query", q)?),
                    None if norm_tags.is_empty() => {
                        anyhow::bail!("Provide a search query or at least one `--tag`");
                    }
                    None => None,
                };
                Ok(ResolvedAction::Find {
                    query: clean_query,
                    tags: norm_tags,
                })
            }
            Commands::Models => Ok(ResolvedAction::Models),
            Commands::Doctor => Ok(ResolvedAction::Doctor),
            Commands::Recommend => Ok(ResolvedAction::Recommend),
            Commands::Index => Ok(ResolvedAction::Index),
            Commands::Browse => Ok(ResolvedAction::Browse),
            Commands::Export { format, output } => Ok(ResolvedAction::Export {
                format: *format,
                output: output.as_path(),
            }),
            Commands::Completions { shell } => Ok(ResolvedAction::Completions { shell: *shell }),
            Commands::Upgrade {
                check,
                force,
                version,
            } => Ok(ResolvedAction::Upgrade {
                check: *check,
                force: *force,
                version: version.as_deref(),
            }),
            Commands::Ask {
                question,
                web,
                document,
                book,
                author,
                library,
                id,
                tags,
                sources,
                interactive,
                chats,
                resume,
                show_chat,
                delete_chat,
            } => {
                let mgmt_count = usize::from(*chats)
                    + usize::from(show_chat.is_some())
                    + usize::from(delete_chat.is_some());
                if mgmt_count > 1 {
                    anyhow::bail!("--chats, --show-chat, and --delete-chat cannot be combined");
                }
                if author.is_some() && book.is_none() {
                    anyhow::bail!("--author can only be used with --book");
                }
                if *sources == 0 || *sources > MAX_ASK_SOURCES {
                    anyhow::bail!("--sources must be between 1 and {MAX_ASK_SOURCES}");
                }
                let norm_tags = crate::db::normalize_tags(tags)?;
                if !norm_tags.is_empty()
                    && (web.is_some() || document.is_some() || book.is_some() || id.is_some())
                {
                    anyhow::bail!("--tag can only be used alone or with --library");
                }
                let has_source = web.is_some()
                    || document.is_some()
                    || book.is_some()
                    || library.is_some()
                    || id.is_some()
                    || !norm_tags.is_empty();
                if has_source && (mgmt_count > 0 || resume.is_some()) {
                    anyhow::bail!(
                        "Source flags (--web, --document, --book, --library, --id, --tag) cannot be combined with session management flags"
                    );
                }
                let clean_question = trim_non_empty(question.as_deref()).map(str::to_string);
                if clean_question.is_some() && mgmt_count > 0 {
                    anyhow::bail!(
                        "A question cannot be combined with --chats, --show-chat, or --delete-chat"
                    );
                }

                let source = if let Some(res_id) = resume {
                    AskSource::Resume(*res_id)
                } else if let Some(lib_id) = id {
                    if *lib_id <= 0 {
                        anyhow::bail!("--id must be greater than 0");
                    }
                    AskSource::LibraryId(*lib_id)
                } else if let Some(url) = web {
                    AskSource::Web(validate_http_url("`--web`", url)?.to_string())
                } else if let Some(path) = document {
                    AskSource::Document(validate_doc_path("`--document`", "`--web`", path)?)
                } else if let Some(title) = book {
                    AskSource::Book {
                        title: validate_non_empty("`--book` title", title)?.to_string(),
                        author: trim_non_empty(author.as_deref()).map(str::to_string),
                    }
                } else if library.is_some() || !norm_tags.is_empty() {
                    let clean_query = match library.as_deref() {
                        Some(q) => Some(validate_non_empty("`--library` query", q)?.to_string()),
                        None => None,
                    };
                    AskSource::LibraryScope {
                        query: clean_query,
                        tags: norm_tags,
                        max_sources: *sources,
                    }
                } else {
                    AskSource::Latest
                };

                let is_interactive = *interactive || (resume.is_some() && clean_question.is_none());
                Ok(ResolvedAction::Ask {
                    source,
                    question: clean_question,
                    interactive: is_interactive,
                    list_chats: *chats,
                    show_chat: *show_chat,
                    delete_chat: *delete_chat,
                })
            }
            Commands::News {
                topic,
                opml,
                timeframe,
                limit,
                tags,
            } => {
                let max_bundle = crate::sources::news::MAX_BUNDLE_SOURCES;
                let norm_tags = crate::db::normalize_tags(tags)?;
                if topic.is_some() && opml.is_some() {
                    anyhow::bail!("Cannot combine a news topic/bundle with `--opml`");
                }
                if let Some(opml_path) = opml {
                    let resolved_limit = validate_news_limit(*limit)?;
                    let path = validate_doc_path(
                        "--opml",
                        "`srz news <FEED_URL>`",
                        &opml_path.to_string_lossy(),
                    )?;
                    return Ok(ResolvedAction::News {
                        target: NewsTarget::Opml { path },
                        timeframe: timeframe.unwrap_or_default(),
                        limit: resolved_limit,
                        tags: norm_tags,
                    });
                }

                let raw_topic = topic
                    .as_deref()
                    .context("Provide a news topic, feed URL, `@bundle`, or `--opml <PATH>`")?;
                let trimmed = validate_non_empty("News topic, feed URL, or @bundle", raw_topic)?;
                if let Some(raw_bundle) = trimmed.strip_prefix('@') {
                    let bundle_name = validate_inline_option("@bundle", raw_bundle, 64)?;
                    let (matched_name, bundle) =
                        lookup_ci(&config.feeds, bundle_name).ok_or_else(|| {
                            let safe = crate::ui::sanitize_title(bundle_name);
                            if config.feeds.is_empty() {
                                anyhow::anyhow!(
                                    "Unknown feed bundle '@{safe}'. Define bundles under `[feeds.<name>]` in config.toml."
                                )
                            } else {
                                anyhow::anyhow!(
                                    "Unknown feed bundle '@{safe}'. Configured bundles: {}",
                                    sorted_keys(&config.feeds).join(", ")
                                )
                            }
                        })?;

                    if bundle.sources.is_empty() {
                        anyhow::bail!("Feed bundle '@{matched_name}' has no sources configured");
                    }
                    if bundle.sources.len() > max_bundle {
                        anyhow::bail!(
                            "Feed bundle '@{matched_name}' exceeds maximum of {max_bundle} sources"
                        );
                    }
                    let mut cleaned_sources = Vec::with_capacity(bundle.sources.len());
                    for src in &bundle.sources {
                        let s = validate_non_empty("Feed bundle source", src)?;
                        cleaned_sources.push(normalize_news_source(s));
                    }
                    return Ok(ResolvedAction::News {
                        target: NewsTarget::Bundle {
                            name: matched_name.clone(),
                            sources: cleaned_sources,
                        },
                        timeframe: timeframe.or(bundle.timeframe).unwrap_or_default(),
                        limit: validate_news_limit(limit.or(bundle.limit))?,
                        tags: norm_tags,
                    });
                }

                Ok(ResolvedAction::News {
                    target: NewsTarget::TopicOrFeed(normalize_news_source(trimmed)),
                    timeframe: timeframe.unwrap_or_default(),
                    limit: validate_news_limit(*limit)?,
                    tags: norm_tags,
                })
            }
        }
    }

    pub fn apply_config(
        &mut self,
        config: &Config,
        matches: Option<&clap::ArgMatches>,
    ) -> Result<()> {
        self.apply_config_with(config, matches, |k| std::env::var(k).ok())
    }

    pub(crate) fn apply_config_with(
        &mut self,
        config: &Config,
        matches: Option<&clap::ArgMatches>,
        env_get: impl Fn(&str) -> Option<String>,
    ) -> Result<()> {
        let profile = match self.profile.as_deref() {
            Some(name) => Some(config.profiles.get(name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Unknown configuration profile '{}' (not found in config.toml)",
                    crate::ui::sanitize_title(name)
                )
            })?),
            None => None,
        };

        let was_provided = |id: &str| -> bool {
            matches
                .and_then(|m| m.value_source(id))
                .is_some_and(|s| s == clap::parser::ValueSource::CommandLine)
        };

        if was_provided("api_key") && !self.api_key.trim().is_empty() {
            crate::ui::Ui::warn(
                "Passing `--api-key` on the CLI can expose secrets in process listings; prefer `OPENAI_API_KEY` or `config.toml`.",
            );
        }

        macro_rules! apply_cfg {
            ($field:ident, env: $env_key:literal) => {
                if !was_provided(stringify!($field)) {
                    if let Some(val) = profile.and_then(|p| p.$field.as_deref()) {
                        self.$field = val.to_string();
                    } else if let Some(val) = env_get($env_key)
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty())
                    {
                        self.$field = val;
                    } else if let Some(val) = config.settings.$field.as_deref() {
                        self.$field = val.to_string();
                    }
                }
            };
            (opt_env $field:ident, env: $env_key:literal) => {
                if !was_provided(stringify!($field)) {
                    if let Some(val) = profile.and_then(|p| p.$field.as_deref()) {
                        self.$field = Some(val.to_string());
                    } else if let Some(val) = env_get($env_key)
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty())
                    {
                        self.$field = Some(val);
                    } else if let Some(val) = config.settings.$field.as_deref() {
                        self.$field = Some(val.to_string());
                    }
                }
            };
            ($field:ident) => {
                if !was_provided(stringify!($field))
                    && let Some(val) = profile
                        .and_then(|p| p.$field.clone())
                        .or_else(|| config.settings.$field.clone())
                {
                    self.$field = val;
                }
            };
            (opt $field:ident) => {
                if !was_provided(stringify!($field))
                    && let Some(val) = profile
                        .and_then(|p| p.$field.clone())
                        .or_else(|| config.settings.$field.clone())
                {
                    self.$field = Some(val);
                }
            };
        }

        apply_cfg!(base_url, env: "OPENAI_BASE_URL");
        apply_cfg!(opt_env model, env: "OPENAI_MODEL");
        apply_cfg!(api_key, env: "OPENAI_API_KEY");
        apply_cfg!(style);
        apply_cfg!(opt lang);
        apply_cfg!(opt max_tokens);
        apply_cfg!(no_cache);
        apply_cfg!(quiet);
        apply_cfg!(verbose);
        apply_cfg!(open);
        apply_cfg!(stream);
        apply_cfg!(show_thinking);
        apply_cfg!(opt context_window);

        self.validate_global_options()?;
        self.base_url = self.base_url.trim().to_string();
        self.model = self.model.as_deref().map(|m| m.trim().to_string());
        self.lang = self.lang.as_deref().map(|l| l.trim().to_string());
        self.focus = self.focus.as_deref().map(|f| f.trim().to_string());
        let resolved = ResolvedStyle::resolve(&self.style, &config.styles)?;
        self.style = resolved.name.clone();
        self.resolved_style = Some(resolved);
        Ok(())
    }
}

/// Expands a leading `~/` (or bare `~`) against `$HOME` or `$USERPROFILE`.
pub(crate) fn expand_tilde(s: &str) -> PathBuf {
    let rest = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\"))
    };
    if let Some(sub) = rest
        && let Some(home) = crate::fs_util::home_dir()
    {
        return if sub.is_empty() { home } else { home.join(sub) };
    }
    PathBuf::from(s)
}

fn clean_news_query(s: &str) -> String {
    const STOP_WORDS: &[&str] = &[
        "current",
        "latest",
        "today's",
        "todays",
        "recent",
        "news",
        "headline",
        "headlines",
        "about",
        "on",
        "regarding",
        "for",
    ];

    let words: Vec<&str> = s
        .split_whitespace()
        .filter(|w| !STOP_WORDS.iter().any(|stop| w.eq_ignore_ascii_case(stop)))
        .collect();

    if words.is_empty() {
        "top stories".to_string()
    } else {
        words.join(" ")
    }
}

#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ProfileConfig {
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub style: Option<String>,
    pub lang: Option<String>,
    pub max_tokens: Option<u32>,
    pub no_cache: Option<bool>,
    pub quiet: Option<bool>,
    pub verbose: Option<bool>,
    pub open: Option<bool>,
    pub stream: Option<bool>,
    pub show_thinking: Option<bool>,
    pub context_window: Option<usize>,
}

impl fmt::Debug for ProfileConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_deref().map(redact_secret))
            .field("style", &self.style)
            .field("lang", &self.lang)
            .field("max_tokens", &self.max_tokens)
            .field("no_cache", &self.no_cache)
            .field("quiet", &self.quiet)
            .field("verbose", &self.verbose)
            .field("open", &self.open)
            .field("stream", &self.stream)
            .field("show_thinking", &self.show_thinking)
            .field("context_window", &self.context_window)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct CacheConfig {
    pub max_size_mb: Option<u64>,
    pub pages_ttl_days: Option<u64>,
    pub news_ttl_hours: Option<u64>,
    pub search_ttl_days: Option<u64>,
    pub summaries_ttl_days: Option<u64>,
    pub views_ttl_days: Option<u64>,
    pub auto_prune: Option<bool>,
}

impl CacheConfig {
    pub fn to_policy(&self) -> crate::cache::CachePolicy {
        let mut policy = crate::cache::CachePolicy::default();
        if let Some(mb) = self.max_size_mb {
            policy.max_bytes = mb.saturating_mul(1024).saturating_mul(1024);
        }
        if let Some(hours) = self.news_ttl_hours {
            policy.news_ttl = std::time::Duration::from_secs(hours.saturating_mul(3600));
        }
        for (opt, dst) in [
            (self.pages_ttl_days, &mut policy.pages_ttl),
            (self.search_ttl_days, &mut policy.search_ttl),
            (self.summaries_ttl_days, &mut policy.summaries_ttl),
            (self.views_ttl_days, &mut policy.views_ttl),
        ] {
            if let Some(days) = opt {
                *dst = std::time::Duration::from_secs(days.saturating_mul(SECS_PER_DAY));
            }
        }
        if let Some(false) = self.auto_prune {
            policy.auto_prune_interval = std::time::Duration::MAX;
        }
        policy
    }
}

#[derive(Clone, Default, Debug, Deserialize, PartialEq, Eq)]
pub struct FeedBundleConfig {
    pub sources: Vec<String>,
    pub timeframe: Option<NewsTimeframe>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Config {
    #[serde(flatten)]
    pub settings: ProfileConfig,
    #[serde(default)]
    pub profiles: HashMap<String, ProfileConfig>,
    #[serde(default)]
    pub styles: HashMap<String, StyleConfig>,
    #[serde(default)]
    pub feeds: HashMap<String, FeedBundleConfig>,
    #[serde(default)]
    pub cache: Option<CacheConfig>,
}

#[cfg(unix)]
fn has_configured_api_key(cfg: &Config) -> bool {
    std::iter::once(&cfg.settings)
        .chain(cfg.profiles.values())
        .any(|p| p.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()))
}

fn sanitize_toml_scalar(s: &str) -> String {
    s.chars()
        .filter(|&c| !c.is_control() && c != '"' && c != '\\')
        .collect()
}

impl Config {
    pub fn default_config_path() -> PathBuf {
        crate::fs_util::default_config_path()
    }

    /// Loads configuration from `path` (refusing symlinks and files larger than 1 MB).
    pub fn load_from_path(path: &Path) -> Result<Self> {
        #[cfg(unix)]
        let file_mode = std::fs::symlink_metadata(path).ok().map(|m| {
            use std::os::unix::fs::PermissionsExt;
            m.permissions().mode()
        });
        let bytes =
            crate::fs_util::read_file_bytes_limited(path, MAX_CONFIG_BYTES, true, "Config")?;
        let content = std::str::from_utf8(&bytes)
            .with_context(|| format!("Failed to read config file at {:?}", path))?;
        let cfg: Self = toml::from_str(content)
            .with_context(|| format!("Failed to parse TOML configuration from {:?}", path))?;

        #[cfg(unix)]
        if has_configured_api_key(&cfg) && file_mode.is_some_and(|mode| (mode & 0o077) != 0) {
            crate::ui::Ui::warn(&format!(
                "Config file {} stores an API key with overly broad permissions; run `chmod 600 {}`",
                path.display(),
                path.display()
            ));
        }

        Ok(cfg)
    }

    /// Loads the default config file if present, propagating parse, symlink, or I/O errors.
    pub fn load_default() -> Result<(Self, Option<PathBuf>)> {
        let path = Self::default_config_path();
        match std::fs::symlink_metadata(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok((Self::default(), None)),
            Err(err) => {
                Err(err).with_context(|| format!("Failed to inspect config file at {:?}", path))
            }
            Ok(_) => Ok((Self::load_from_path(&path)?, Some(path))),
        }
    }

    /// Generates a starter `config.toml` template tailored for the detected hardware.
    pub fn template_for_hardware(hw: &crate::system::hardware::HardwareProfile) -> String {
        let chip = sanitize_toml_scalar(&hw.chip_name);
        let launch_hint = sanitize_toml_scalar(&hw.recommended_launch_command);
        format!(
            r#"# srz (Summarize) configuration file
# Default path: ~/.config/srz/config.toml
# Tailored for host: {chip} ({:.1} GB RAM / {})
# Suggested launch: {launch_hint}

# Default local LLM endpoint (Llama-macOS, Llama-Windows, llama.cpp, Ollama)
base_url = "http://localhost:9931/v1"
# model = "<model-id>"  # Auto-detected from /v1/models when omitted
# context_window = {}  # Auto-detected from local server when omitted
api_key = ""

# Default summary style: concise (default), detailed, bullets, or custom [styles.<name>]
style = "concise"

# Optional default output language (e.g. "English", "Japanese", "Spanish")
# lang = "English"

# Maximum completion tokens (defaults to active style preset if unset)
# max_tokens = 8192

# Auto-open generated HTML view in your browser (default: false)
open = false

# Stream tokens live to stdout (default: false)
stream = false

# Stream full raw model reasoning trace to stderr (default: false)
# show_thinking = false

# Storage budget and retention policies
[cache]
max_size_mb = 500         # Disk budget (LRU eviction past threshold)
pages_ttl_days = 7        # Scraped web content & news TTL
search_ttl_days = 14      # Book metadata & search candidates TTL
summaries_ttl_days = 90   # Generated LLM outputs TTL
views_ttl_days = 14       # Rendered HTML/MD reader views TTL
auto_prune = true         # Opportunistic background cleanup

# Example cloud profile (set OPENAI_API_KEY env var or uncomment api_key below)
# [profiles.cloud]
# base_url = "https://api.openai.com/v1"
# model = "<model-id>"
# api_key = "sk-..."

# Example quick profile: Fast concise summaries for news and short articles
# [profiles.fast]
# base_url = "http://localhost:9931/v1"
# model = "<model-id>"
# api_key = ""
# style = "concise"
# context_window = 8192

# Example deep profile: Full synthesis with maximum context window
# [profiles.deep]
# base_url = "http://localhost:9931/v1"
# model = "<model-id>"
# api_key = ""
# style = "detailed"
# context_window = {}
# max_tokens = 8192

# Optional custom prompt styles (invoke with `--style <name>`)
# [styles.pr-review]
# prompt = "Review this diff for correctness bugs, edge cases, and security risks."
# max_tokens = 2048

# Optional named news/feed bundles (invoke with `srz news @morning`)
# [feeds.morning]
# sources = ["https://blog.rust-lang.org/feed.xml", "Rust language releases"]
# timeframe = "day"
# limit = 8
"#,
            hw.total_memory_gb,
            hw.tier.display_name(),
            hw.recommended_context,
            hw.recommended_context,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_template_for_hardware_and_secret_redaction() {
        let template =
            Config::template_for_hardware(crate::system::hardware::HardwareProfile::detect());
        let cfg: Config = toml::from_str(&template).expect("template must parse");
        assert_eq!(
            cfg.settings.base_url.as_deref(),
            Some("http://localhost:9931/v1")
        );
        assert_eq!(cfg.settings.model, None);
        assert_eq!(cfg.settings.context_window, None);
        assert_eq!(cfg.settings.style.as_deref(), Some("concise"));
        assert_eq!(cfg.settings.max_tokens, None);
        assert!(cfg.profiles.is_empty());

        let mut cli = Cli::parse_from(["srz", "book", "Dune"]);
        cli.api_key = "sk-top-secret".into();
        let prof = ProfileConfig {
            api_key: Some("sk-profile-secret".into()),
            ..Default::default()
        };
        let (cli_dbg, prof_dbg) = (format!("{cli:?}"), format!("{prof:?}"));
        assert!(!cli_dbg.contains("sk-top-secret") && cli_dbg.contains("[REDACTED]"));
        assert!(!prof_dbg.contains("sk-profile-secret") && prof_dbg.contains("[REDACTED]"));
    }

    #[test]
    fn test_load_from_path_lifecycle_and_symlink_rejection() {
        let tmp = crate::system::fs_util::tempdir().unwrap();
        let config_path = tmp.path().join("config.toml");
        assert!(Config::load_from_path(&config_path).is_err());

        fs::write(
            &config_path,
            "base_url = \"http://localhost:11434/v1\"\nmodel = \"llama3:8b\"\n",
        )
        .unwrap();
        let loaded = Config::load_from_path(&config_path).unwrap();
        assert_eq!(
            loaded.settings.base_url.as_deref(),
            Some("http://localhost:11434/v1")
        );
        assert_eq!(loaded.settings.model.as_deref(), Some("llama3:8b"));

        fs::write(&config_path, "not a [valid toml").unwrap();
        assert!(Config::load_from_path(&config_path).is_err());

        #[cfg(unix)]
        {
            let (real, sym) = (tmp.path().join("real.toml"), tmp.path().join("sym.toml"));
            fs::write(&real, "model = \"test\"\n").unwrap();
            std::os::unix::fs::symlink(&real, &sym).unwrap();
            assert!(
                Config::load_from_path(&sym)
                    .unwrap_err()
                    .to_string()
                    .contains("symlink")
            );
        }
    }

    #[test]
    fn test_env_precedence_validation_and_edge_cases() {
        use clap::{CommandFactory, FromArgMatches};
        assert!(
            !Cli::command()
                .render_help()
                .to_string()
                .contains("OPENAI_API_KEY=")
        );

        let cfg: Config = toml::from_str(
            "base_url = \"http://cfg/v1\"\napi_key = \"cfg-key\"\n\
             [profiles.local]\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"local-model\"\napi_key = \"\"\n\
             [profiles.cloud]\nbase_url = \"https://api.example.com/v1\"\n",
        )
        .unwrap();
        let apply = |argv: &[&str], c: &Config, with_base_env: bool| {
            let m = Cli::command().get_matches_from(argv);
            let mut cli = Cli::from_arg_matches(&m).unwrap();
            cli.apply_config_with(c, Some(&m), |k| match k {
                "OPENAI_API_KEY" => Some("sk-env-secret".into()),
                "OPENAI_MODEL" => Some("env-model".into()),
                "OPENAI_BASE_URL" if with_base_env => Some("http://env/v1".into()),
                _ => None,
            })
            .map(|()| cli)
        };

        let cli = apply(
            &["srz", "book", "Dune", "--model", "cli-model"],
            &cfg,
            false,
        )
        .unwrap();
        assert_eq!(
            (cli.model.as_deref(), &*cli.api_key, &*cli.base_url),
            (Some("cli-model"), "sk-env-secret", "http://cfg/v1")
        );

        // Explicit --profile beats ambient env vars (including api_key = ""); unset profile field falls back to env.
        let pcli = apply(&["srz", "book", "Dune", "--profile", "local"], &cfg, true).unwrap();
        assert_eq!(
            (&*pcli.base_url, pcli.model.as_deref(), &*pcli.api_key),
            ("http://localhost:11434/v1", Some("local-model"), "")
        );
        let cloud = apply(&["srz", "book", "Dune", "--profile", "cloud"], &cfg, false).unwrap();
        assert_eq!(cloud.api_key, "sk-env-secret");
        assert_eq!(cloud.model.as_deref(), Some("env-model"));
        let mut bare = Cli::parse_from(["srz", "book", "Dune"]);
        bare.apply_config_with(&Config::default(), None, |_| None)
            .unwrap();
        assert_eq!(bare.model, None);
        let bad_cfg: Config = toml::from_str("[profiles.bad]\nmodel = \"   \"\n").unwrap();
        assert!(
            apply(
                &["srz", "book", "Dune", "--profile", "bad"],
                &bad_cfg,
                false
            )
            .is_err()
        );
        let missing_profile = apply(
            &["srz", "book", "Dune", "--profile", "evil\x1b[31m"],
            &cfg,
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(!missing_profile.contains('\x1b'));
        let bad_url_err = Cli::parse_from(["srz", "web", "bad\x1b[31murl"])
            .resolve_action(&Config::default())
            .unwrap_err()
            .to_string();
        assert!(!bad_url_err.contains('\x1b'));

        for invalid in [
            &["srz", "book", "Dune", "--model", "   "][..],
            &["srz", "book", "Dune", "--base-url", "   "][..],
            &["srz", "book", "Dune", "--max-tokens", "0"][..],
            &["srz", "book", "Dune", "--context-window", "0"][..],
            &["srz", "web", "not-a-url"][..],
            &["srz", "document", "https://example.com/a.pdf"][..],
            &["srz", "document", "   "][..],
            &["srz", "book", "   "][..],
            &["srz", "news", "   "][..],
            &["srz", "history", "--limit", "0"][..],
            &["srz", "news", "rust", "--limit", "0"][..],
            &["srz", "news", "rust", "--limit", "999"][..],
            &["srz", "ask", "--chats", "--delete-chat", "1"][..],
            &["srz", "ask", "--author", "Frank Herbert"][..],
            &["srz", "ask", "--web", "https://a.com", "--resume", "1"][..],
            &["srz", "ask", "--chats", "What happened?"][..],
            &["srz", "find", "   "][..],
            &["srz", "book", "Dune", "--lang", "   "][..],
            &["srz", "book", "Dune", "--lang", "en\x1b[31m"][..],
            &["srz", "book", "Dune", "--focus", "   "][..],
            &["srz", "book", "Dune", "--focus", "line1\nline2"][..],
            &["srz", "book", "Dune", "--style", "nonexistent"][..],
        ] {
            assert!(
                Cli::parse_from(invalid)
                    .resolve_action(&Config::default())
                    .is_err(),
                "{invalid:?}"
            );
        }

        let long_prompt = "x".repeat(MAX_STYLE_PROMPT_CHARS + 1);
        let style_cfg: Config = toml::from_str(&format!(
            "[styles.eli5]\nprompt = \"Explain simply.\"\nmax_tokens = 777\n\
             [styles.empty]\nprompt = \"   \"\n\
             [styles.toolong]\nprompt = \"{long_prompt}\"\n"
        ))
        .unwrap();
        let eli5 = apply(
            &["srz", "book", "Dune", "--style", "ELI5"],
            &style_cfg,
            false,
        )
        .unwrap();
        assert_eq!(eli5.style, "eli5");
        assert_eq!(eli5.effective_max_tokens(), 777);
        assert_eq!(
            apply(
                &[
                    "srz",
                    "book",
                    "Dune",
                    "--style",
                    "eli5",
                    "--max-tokens",
                    "900"
                ],
                &style_cfg,
                false
            )
            .unwrap()
            .effective_max_tokens(),
            900
        );
        assert!(
            apply(
                &["srz", "book", "Dune", "--style", "empty"],
                &style_cfg,
                false
            )
            .is_err()
        );
        assert!(
            apply(
                &["srz", "book", "Dune", "--style", "toolong"],
                &style_cfg,
                false
            )
            .is_err()
        );

        let base_opts = PromptOptions {
            style: ResolvedStyle::from_builtin(SummaryStyle::Concise),
            lang: None,
            focus: None,
        };
        assert_eq!(base_opts.cache_fingerprint(), None);
        let lang_opts = PromptOptions {
            lang: Some("Japanese".into()),
            ..base_opts.clone()
        };
        let lang_ci = PromptOptions {
            lang: Some("japanese".into()),
            ..base_opts.clone()
        };
        assert!(lang_opts.cache_fingerprint().is_some());
        assert_eq!(lang_opts.cache_fingerprint(), lang_ci.cache_fingerprint());
        let focus_opts = PromptOptions {
            focus: Some("bugs".into()),
            ..base_opts
        };
        assert_ne!(
            lang_opts.cache_fingerprint(),
            focus_opts.cache_fingerprint()
        );
    }

    #[test]
    fn test_news_bundles_and_opml_resolution() {
        use clap::{CommandFactory, FromArgMatches};

        let config: Config = toml::from_str(
            "[feeds.morning]\nsources = [\"rust programming\", \"https://lobste.rs/rss\"]\ntimeframe = \"week\"\nlimit = 9\n\
             [feeds.empty]\nsources = []\n\
             [feeds.huge]\nsources = [\"1\",\"2\",\"3\",\"4\",\"5\",\"6\",\"7\",\"8\",\"9\",\"10\",\"11\",\"12\",\"13\",\"14\",\"15\",\"16\",\"17\",\"18\",\"19\",\"20\",\"21\"]\n",
        )
        .unwrap();

        let apply = |argv: &[&str]| -> Result<Cli> {
            let m = Cli::command().get_matches_from(argv);
            let mut args = Cli::from_arg_matches(&m)?;
            args.apply_config(&config, Some(&m))?;
            Ok(args)
        };

        let cli_morning = apply(&["srz", "news", "@morning"]).unwrap();
        let resolved_morning = cli_morning.resolve_action(&config).unwrap();
        assert_eq!(
            resolved_morning,
            ResolvedAction::News {
                target: NewsTarget::Bundle {
                    name: "morning".into(),
                    sources: vec!["rust programming".into(), "https://lobste.rs/rss".into()],
                },
                timeframe: NewsTimeframe::Week,
                limit: 9,
                tags: vec![],
            }
        );

        let cli_override = apply(&["srz", "news", "@morning", "-t", "month", "-l", "4"]).unwrap();
        let resolved_override = cli_override.resolve_action(&config).unwrap();
        assert!(matches!(
            resolved_override,
            ResolvedAction::News {
                timeframe: NewsTimeframe::Month,
                limit: 4,
                ..
            }
        ));

        for bad in [
            &["srz", "news"][..],
            &["srz", "news", "@unknown"][..],
            &["srz", "news", "@"][..],
            &["srz", "news", "@empty"][..],
            &["srz", "news", "@huge"][..],
            &["srz", "news", "ai", "--opml", "subs.opml"][..],
            &["srz", "news", "--opml", "   "][..],
        ] {
            let cli = apply(bad);
            let succeeded = matches!(cli, Ok(ref c) if c.resolve_action(&config).is_ok());
            assert!(!succeeded, "expected error for {bad:?}");
        }
    }
}
