# Configuration

`srz` resolves its configuration file from `$SRZ_CONFIG`, then `$SRZ_CONFIG_PATH`, then `$XDG_CONFIG_HOME/srz/config.toml`, falling back to `~/.config/srz/config.toml` (or `%LOCALAPPDATA%` / `%APPDATA%` equivalents via home directories on Windows).

You can generate a starter configuration file tailored to your machine's hardware at any time using:

```bash
srz config init
```

> 💡 **Tip**: When run, `srz config init` detects your physical RAM and chip architecture and sets a recommended `context_window` while leaving `model` unset so `srz` auto-detects the active model from `/v1/models`. Run `srz recommend` at any time to inspect your hardware tier and generic launch flags.

---

## Example Hardware-Tailored `config.toml`

```toml
# srz (Summarize) configuration file
# Default path: ~/.config/srz/config.toml
# Tailored for host: Apple M-Series (24.0 GB RAM / 24–36 GB Tier)

# Default local LLM endpoint (Llama-macOS, Llama-Windows, llama.cpp, Ollama)
base_url = "http://localhost:9931/v1"
# model = "<model-id>"  # Auto-detected from /v1/models when omitted
context_window = 65536
api_key = ""

# Default summary style: concise (default), detailed, bullets, or custom `[styles.<name>]`
style = "concise"

# Optional default output language (e.g. "English", "Japanese", "Spanish")
# lang = "English"

# Optional override for maximum completion tokens (defaults to active style preset)
# max_tokens = 2048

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
# news_ttl_hours = 2      # Optional override for news/RSS TTL (default: 2 hours)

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
# context_window = 65536
# max_tokens = 8192

# Optional custom scripting profile (user-defined example, not emitted by `srz config init`)
[profiles.quiet]
base_url = "http://localhost:9931/v1"
quiet = true
no_cache = true

# Optional custom prompt styles (invoke with `--style <name>`)
# [styles.pr-review]
# prompt = "Review this diff for correctness bugs, edge cases, and security risks."
# max_tokens = 2048

# Optional named news/feed bundles (invoke with `srz news @morning`)
# [feeds.morning]
# sources = ["https://blog.rust-lang.org/feed.xml", "Rust language releases"]
# timeframe = "day"
# limit = 8
```

---

## Configuration Profiles

Named profiles allow you to switch between multiple models, inference endpoints, and summary styles seamlessly without altering your default settings:

```bash
# Use default local backend
srz book "The Rust Programming Language"

# Use the cloud profile defined under [profiles.openai]
srz book "The Rust Programming Language" --profile openai

# Use the fast profile defined under [profiles.fast]
srz web "https://news.ycombinator.com" --profile fast
```

---

## Precedence & Resolution Order

Runtime configuration follows a predictable layered resolution model (`Cli::apply_config`). Explicit command-line arguments take top priority (note: passing `--api-key` directly emits a shell-history/process-table warning), followed by selected `--profile <NAME>` settings in `config.toml` (which error cleanly if unknown), ahead of `OPENAI_*` environment variables (intentionally omitted from `clap` help output so secrets never print in `--help`), and finally root settings in `config.toml`. Non-empty `api_key` values are redacted in `Debug` output (`ProfileConfig` / `Cli`), and `Config::load_default` surfaces malformed file/parse errors explicitly. When `max_tokens` is unset across CLI/profile/root layers, `effective_max_tokens()` defaults directly to the active `--style` preset:

1. **Explicit CLI flags** (e.g. `--model`, `--base-url`, `--style`, `--lang`, `--focus`, `--max-tokens`, `--stream`, `--show-thinking`, `--context-window`).
2. **Profile settings** selected via `--profile <NAME>` in `config.toml` (including optional `style` and `lang`).
3. **Environment variables** (`OPENAI_BASE_URL`, `OPENAI_MODEL`, `OPENAI_API_KEY`).
4. **Root settings** defined in `config.toml` (including optional `style` and `lang`).
5. **Defaults & auto-detection** (`http://localhost:9931/v1`, model auto-detected from `/v1/models`, `concise`, style-based `max_tokens`, 500 MB cache, server-default sampling without hardcoded `temperature`).

---

## Custom Styles (`[styles.*]`), Language & Feed Bundles (`[feeds.*]`)

* **Custom Prompt Styles (`[styles.<name>]`)**: Define custom formatting or analysis templates under `[styles.<name>]` with a non-empty `prompt` (up to 4,096 characters) and optional `max_tokens` (defaults to `2048` if unset; max completion cap). Lookup matches case-insensitively, custom styles can override built-in names (`concise`, `bullets`, `detailed`) while keeping cache keys isolated via `opt:<16-hex>`, and unknown `--style` names fail upfront.
* **Language & Focus Fingerprinting**: Setting `lang` in `config.toml` or passing `--lang <LANG>` / `--focus <TEXT>` places the directive outside `<source_document>` boundaries and appends a deterministic `opt:<16-hex>` fingerprint to the summary cache key—keeping existing cache keys unchanged whenever built-in styles and no `--lang`/`--focus` are used.
* **Named News Bundles (`[feeds.<name>]`)**: Define reusable bundles of Google News topics and RSS/Atom/JSON URLs under `[feeds.<name>]` (`sources` up to 20 entries, plus optional default `timeframe` and `limit`), run via `srz news @<name>`, and inspect configured styles and bundles with `srz config show`.

---

## Cache & Storage Settings

The `[cache]` table controls how `srz` manages disk storage across `srz.db` and `~/.cache/srz/`:

| Setting | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `max_size_mb` | integer | `500` | Total storage budget in megabytes across `srz.db` and `views/`. LRU eviction triggers when exceeded. |
| `pages_ttl_days` | integer | `7` | Retention for cached web pages, YouTube transcripts, and PDF text in `srz.db`. |
| `news_ttl_hours` | integer | `2` | Short-lived retention for news articles and syndication feeds to prevent stale briefings (`0` disables news caching). |
| `search_ttl_days` | integer | `14` | Retention for Open Library book metadata and search query candidates. |
| `summaries_ttl_days` | integer | `90` | Cache lookup retention window for generated summaries in `srz.db` (`(target, model, style)`). |
| `views_ttl_days` | integer | `14` | Retention for opt-in standalone HTML and Markdown view files in `views/` (generated via `--open`). |
| `auto_prune` | boolean | `true` | Enables opportunistic background cache cleanup (throttled to once every 24 hours via `~/.cache/srz/.last_prune`). |

> 🔒 **Privacy & Isolation**: All databases and view files are created with owner-only Unix permissions (`0700` directories, `0600` files). `srz config init` creates `config.toml` atomically (`create_new(true)` / `0600`) without overwriting existing files, `Config::load_from_path` rejects symlinks and oversized files (`CWE-59`), and Unix loads emit a permission warning if a config storing a non-empty `api_key` is readable by group or world (`mode & 0o077 != 0`). To completely bypass caching for a single command, pass `--no-cache`. View file export (`.html`/`.md`) is strictly opt-in via `--open` or explicit output flags (`--output`).

---

## Configuration Commands

```bash
# Display path to the configuration file and its existence
srz config path

# View all active resolved configuration settings
srz config show

# Generate a default ~/.config/srz/config.toml starter template
srz config init
```
