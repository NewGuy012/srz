# Reference

Complete CLI and configuration reference for `srz`. Every command is documented once below.

---

## Command Overview

| Category | Command | Purpose |
| :--- | :--- | :--- |
| **Ingest** | `srz web <URL>` | Summarize webpages (Readability), YouTube transcripts, or remote `.pdf` URLs. |
| | `srz document <PATH>` | Summarize local files (`.pdf`, `.epub`, `.docx`, `.pptx`, `.html`, `.md`, `.txt`, `.json`). |
| | `srz book "<TITLE>" [--author <A>]` | Fetch metadata/synopses (Open Library, Wikipedia, DuckDuckGo) and summarize. |
| | `srz news [<TOPIC\|URL\|@BUNDLE> \| --opml <PATH>]` | Aggregate Google News topics, RSS/Atom/JSON feeds, `[feeds.*]` bundles, or OPML files. |
| | `... \| srz stdin` | Summarize piped output, logs, or diffs. |
| **Q&A & UI** | `srz ask [source flags] [QUESTION]` | Grounded Q&A or interactive chat (`-i`; alias `chat`). |
| | `srz browse` | Full-screen terminal dashboard (aliases `tui`, `library`). |
| **Library** | `srz find [QUERY] [--tag <T>]...` | Offline relevance/tag search across saved summaries. |
| | `srz history [--limit <N>] [--tag <T>]...` | Recent reads, tags, word counts, and model speeds. |
| | `srz show <ID>` | Print a saved summary by numeric `[#ID]`. |
| | `srz stats` | Reading streaks, time saved, top domains, and P50/P95 throughput. |
| | `srz index [--open]` | Materialize missing views and generate/open an HTML library dashboard. |
| | `srz export -f <FORMAT> -o <PATH>` | Export library as Obsidian/Logseq Markdown, JSON, or CSV. |
| **System** | `srz config <path\|show\|init>` | Locate, inspect, or generate `config.toml`. |
| | `srz cache <dir\|size\|prune\|clean>` | Inspect, prune, or clear caches (optionally `--reset-db`). |
| | `srz models` | List models reported by the backend. |
| | `srz recommend [--json]` | Recommend context window and launch flags for host RAM/CPU. |
| | `srz doctor` | Audit backend reachability, `n_ctx`, database, and cache health. |
| | `srz upgrade [--check\|--force\|--version <V>]` | SHA-256 verified in-place self-updater. |
| | `srz completions <SHELL>` | Emit completions for `bash`, `zsh`, `fish`, `powershell`, or `elvish`. |

---

## Global Flags

Accepted by ingestion and compatible commands:

| Flag | Short | Description |
| :--- | :--- | :--- |
| `--style <NAME>` | | `concise` (default), `bullets`, `detailed`, or custom `[styles.<name>]`. |
| `--lang <LANG>` | | Output language for summaries and answers (e.g. `English`, `Japanese`). |
| `--focus <TEXT>` | | Extra directive for the summary (kept outside `<source_document>` tags). |
| `--model <MODEL>` | | Override configured LLM model name. |
| `--base-url <URL>` | | OpenAI-compatible API base URL (default: `http://localhost:9931/v1`). |
| `--api-key <KEY>` | | API key (prefer `OPENAI_API_KEY` or `config.toml`; CLI flag warns about shell history). |
| `--profile <NAME>` | | Select a `[profiles.<name>]` entry from `config.toml`. |
| `--config <PATH>` | | Custom `config.toml` path. |
| `--context-window <N>` | | Override server `n_ctx` (`> 0`, clamped to `2,048`–`2,097,152`). |
| `--max-tokens <N>` | | Max completion tokens (`> 0`; defaults: `concise` `1536`, `bullets` `2048`, `detailed` `8192`, custom `2048`). |
| `--open` | `-b` | Open the rendered HTML reader view in your default browser. |
| `--output <FILE>` | `-o` | Write output to a file (`.html`/`.htm` renders HTML for summaries; other extensions write raw Markdown, and single-turn `ask -o` writes raw answer text). |
| `--plain` | | Raw Markdown without ANSI colors or paging. |
| `--paging <MODE>` | | Pager mode: `auto` (default), `always`, or `never`. |
| `--stream` | | Stream tokens live to `stdout` (pair with `--json` for NDJSON `thinking`/`delta`/`result` events). |
| `--show-thinking` (alias `--thinking`) | | Stream raw reasoning trace to `stderr` (default: compact `💭 Thought for X.Xs` timer). |
| `--json` | | Emit machine-readable JSON on `stdout` (or NDJSON event lines with `--stream` when `-o` is unset). |
| `--no-cache` | | Bypass cache for this run. |
| `--quiet` | `-q` | Suppress spinners and non-essential progress lines. |
| `--verbose` | `-v` | Show diagnostic timings and network logs. |

> **Subcommand flag `--tag <TAG>`**: Available (repeatable or comma-separated) on `web`, `document`, `book`, `stdin`, `news`, `ask`, `find`, and `history`. Attaches normalized lowercase tags on save, or filters saved entries when querying.

---

## Ingestion Subcommands

Format detection stays scoped to `web` and `document`:

- **`srz web <URL>`**: Accepts `http://` or `https://` URLs. Routes `youtube.com`/`youtu.be` to timed-text captions and chapters, `.pdf` URLs to the PDF extractor, and other pages through Mozilla Readability (`dom_smoothie`).
- **`srz document <PATH>`**: Expands leading `~`, capped at **20 MB**. Detects PDF (`%PDF-`), EPUB (ZIP + container metadata), `.docx` (metadata + `Heading1`–`Heading6`), `.pptx` (slides + speaker notes), HTML, Markdown, JSON, and plain text by extension and magic bytes.
- **`srz book "<TITLE>" [--author <A>]`**: Queries Open Library and Wikipedia concurrently, falling back to DuckDuckGo if no strong match is found (and to Open Library descriptions or model knowledge when needed).
- **`srz news [<TOPIC|URL|@BUNDLE> | --opml <PATH>]`**:
  - `-t, --timeframe <all|day|week|month>`: Recency filter (default `all` unless set by a `[feeds.*]` bundle).
  - `-l, --limit <N>`: Max articles (default `5` unless set by a bundle, max `50`).
  - OPML files reject symlinks, validate every `xmlUrl` against SSRF rules (max `20` feeds), and interleave items round-robin with URL/title deduplication.
- **`srz stdin`**: Reads piped text/logs/diffs up to **10 MB** and normalizes HTML when detected.

All five subcommands merge new `--tag` values onto existing library entries on cache hits.

---

## Interactive Explorer (`srz browse`)

Aliases: `srz tui`, `srz library`. Full-screen `crossterm` dashboard over saved summaries:

| Key | Action |
| :--- | :--- |
| `j` / `Down`, `k` / `Up` | Move selection (or scroll preview when focused) |
| `J` / `PageDown`, `K` / `PageUp` | Scroll reader preview faster |
| `Enter` / `b` | Open styled HTML view in default browser |
| `/` | Live filter (matches titles, URLs, authors, tags) |
| `f` | Cycle type filter (`All` → `Books` → `Web` → `Videos` → `News` → `Files` → `Stdin`) |
| `Tab` | Switch focus between list and preview |
| `a` | Launch grounded `srz ask` chat on the selected item |
| `y` / `c` | Copy summary Markdown to clipboard |
| `d` | Delete selected summary (press `y` or `d` again to confirm; any other key cancels) |
| `Ctrl+U` | Clear active search query (while in `/` search input) |
| `Esc` / `q` | `Esc` exits search, clears filters, or quits; `q` quits immediately |
| `Ctrl+C` / `Ctrl+D` / `Ctrl+Q` | Exit immediately |

---

## Grounded Q&A & Chat (`srz ask`)

Alias: `srz chat`. Wraps untrusted content and titles in `<source_document>` tags and ranks long passages with BM25 ($k_1 = 1.2, b = 0.75$).

```bash
srz ask "What are the main findings?"                           # Latest summary
srz ask --document assets/document.pdf "Primary conclusions?"   # Explicit local file
srz ask --web "https://youtu.be/5C_HPTJg5ek" "Key points?"      # Web URL, YouTube, or remote PDF
srz ask --book "Dune" --author "Frank Herbert" "Who are Fremen?"
srz ask --tag rust --sources 5 "Compare memory models"          # Multi-doc library Q&A ([#ID] citations)
srz ask -i                                                      # Interactive REPL ('exit', 'quit', Ctrl+C/D)
```

- **Source selectors** (mutually exclusive; `--author` requires `--book`): `--web <URL>`, `--document <PATH>`, `--book <TITLE>`, `--library <QUERY>`, `--id <ID>`. `--tag <TAG>` works standalone or alongside `--library`; `--sources <1..=10>` caps matched entries (default `5`), using cached page text when available and saved summaries offline.
- **Session management** (mutually exclusive with each other and with source flags): `--chats` (list), `--resume <ID>` (continue with original single or `srz://library?ids=...` context; runs single-turn when `[QUESTION]` is provided unless `-i` is passed, or enters interactive mode when `[QUESTION]` is omitted), `--show-chat <ID>` (print transcript), `--delete-chat <ID>`.
- Also honors `--json` and `-o` / `--output`.

---

## Library & Export

```bash
srz find [QUERY] [--tag <TAG>]...       # Requires QUERY or at least one --tag
srz history [--limit <N>] [--tag <T>]   # Recent reads, tags, tokens, and speeds
srz show <ID>                           # Print saved summary by ID
srz stats                               # Streaks, time saved, top domains, P50/P95 speed
srz index [--open]                      # Materialize missing views & build/open HTML dashboard
```

`srz find` runs completely offline: strips stop words and single-character ASCII terms, matches all `--tag` filters (exact lowercase), uses an ASCII fast path with UTF-8 fallback, and scores `10×` title/author + `5×` tags (case-insensitive substring) + `1×` body/URL (newest ID breaks ties).

```bash
srz export --format markdown -o ~/Obsidian/Vault/Summaries/  # YAML frontmatter per note (Obsidian/Logseq)
srz export --format json -o ~/backup_library.json            # Full library + metadata
srz export --format csv -o ~/summaries.csv                   # Spreadsheet-safe rows & timings
```

Markdown frontmatter includes `title`, `target_type`, `model`, `style`, `word_count`, `created_at`, `author`, `url`, and `tags` (when present).

---

## System and Maintenance

### Cache (`srz cache`)

```bash
srz cache dir                     # Print cache path ($SRZ_CACHE_DIR / $XDG_CACHE_HOME / ~/.cache/srz)
srz cache size                    # Disk usage by pages, search, summaries, and views
srz cache prune                   # Enforce configured max_size_mb cap
srz cache prune --older-than 14d  # Evict entries older than 14 days
srz cache prune --max-size 500MB  # Evict down to explicit budget
srz cache clean                   # Clear cache tables (incl. caps) & views (aliases: clear, purge, wipe)
srz cache clean --reset-db        # Delete and recreate srz.db (removes history & chats)
```

`srz cache clean` preserves reading history and chat sessions unless `--reset-db` is passed.

### Diagnostics (`srz recommend`, `srz doctor`, `srz models`)

```bash
srz recommend          # Hardware tier, recommended n_ctx & launch flags
srz recommend --json   # Machine-readable output
srz doctor             # Ping backend, verify model, n_ctx, DB, and cache health
srz models             # List backend models
```

See the [Hardware Tier Reference Matrix](index.md#hardware-tier-reference-matrix) for RAM-to-model and context guidance. `srz doctor` checks live `n_ctx` against your tier recommendation and suggests adjustments without prompting interactively.

### Self-Upgrades (`srz upgrade`)

Verifies SHA-256 checksums from GitHub Releases and atomically replaces the binary:

```bash
srz upgrade --check           # Check without installing
srz upgrade                   # Upgrade to latest release
srz upgrade --force           # Force reinstall
srz upgrade --version 0.8.2   # Pin specific version
```

### Shell Completions (`srz completions`)

```bash
eval "$(srz completions zsh)"                                   # Zsh (~/.zshrc)
eval "$(srz completions bash)"                                  # Bash (~/.bashrc)
srz completions fish | source                                   # Fish (~/.config/fish/config.fish)
srz completions powershell | Out-String | Invoke-Expression     # PowerShell ($PROFILE)
eval (srz completions elvish | slurp)                           # Elvish (~/.config/elvish/rc.elv)
```

### Config Commands (`srz config`)

```bash
srz config path          # Show resolved config path and whether it exists
srz config show [--json] # Print active resolved settings, styles, and feed bundles
srz config init          # Create a hardware-tailored config.toml (0600, refuses to overwrite)
```

---

## Configuration

`srz` resolves its config file from `$SRZ_CONFIG`, then `$SRZ_CONFIG_PATH`, then `$XDG_CONFIG_HOME/srz/config.toml`, falling back to `~/.config/srz/config.toml` (or Windows `%APPDATA%\srz\config.toml` / `%USERPROFILE%\.config\srz\config.toml`), and finally `<temp_dir>/srz/config.toml` if no home directory is set.

### Example `config.toml`

```toml
base_url = "http://localhost:9931/v1"
# model = "<model-id>"   # Auto-detected from /v1/models when omitted
# context_window = 65536 # Probed live on local servers; oversized values clamp to live n_ctx
api_key = ""
style = "concise"        # concise, bullets, detailed, or [styles.<name>]
# lang = "English"       # Optional default output language
# max_tokens = 2048      # Optional override (defaults to active style preset)
open = false
stream = false
# show_thinking = false

[cache]
max_size_mb = 500
pages_ttl_days = 7
search_ttl_days = 14
summaries_ttl_days = 90
views_ttl_days = 14
auto_prune = true
# news_ttl_hours = 2

# Optional named profiles (select with --profile <name>)
# [profiles.cloud]
# base_url = "https://api.openai.com/v1"
# model = "<model-id>"
# api_key = "sk-..."     # Prefer OPENAI_API_KEY env var

# [profiles.fast]
# base_url = "http://localhost:9931/v1"
# style = "concise"
# context_window = 8192

# Optional custom prompt style (invoke with --style pr-review)
# [styles.pr-review]
# prompt = "Review this diff for bugs, edge cases, and security risks."
# max_tokens = 2048

# Optional news bundle (invoke with srz news @morning)
# [feeds.morning]
# sources = ["https://blog.rust-lang.org/feed.xml", "Rust language releases"]
# timeframe = "day"
# limit = 8
```

### Precedence Order

1. **CLI flags** (passing `--api-key` warns about shell history / process list exposure).
2. **Selected profile** (`--profile <NAME>`; unknown names fail immediately).
3. **Environment variables** (`OPENAI_BASE_URL`, `OPENAI_MODEL`, `OPENAI_API_KEY` — hidden from `--help` so secrets never print).
4. **Root `config.toml` keys** (malformed TOML fails explicitly; non-empty `api_key` values are redacted in `Debug` output).
5. **Built-in defaults** (`http://localhost:9931/v1`, `/v1/models` auto-detection, `concise`, style-based `max_tokens`, 500 MB cache, server-default sampling).

### Custom Styles & Feed Bundles

- **`[styles.<name>]`**: Define a non-empty `prompt` (up to 4,096 chars) and optional `max_tokens` (default `2048`). Matches case-insensitively and can override built-ins. Custom styles, `--lang`, and `--focus` append an `opt:<16-hex>` fingerprint to the cache key so built-in cache entries stay unaffected.
- **`[feeds.<name>]`**: Group up to 20 Google News topics or RSS/Atom/JSON URLs with optional default `timeframe` and `limit`; run via `srz news @<name>`.

### `[cache]` Settings

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `max_size_mb` | integer | `500` | Disk budget across cached `srz.db` entries (`cache_pages`, `cache_search`, `cache_caps`, `cache_key_to_id`) and `views/` (excludes `history` and `chat_sessions`); triggers LRU eviction. |
| `pages_ttl_days` | integer | `7` | Retention for cached webpages, transcripts, and PDF text. |
| `news_ttl_hours` | integer | `2` | Short TTL for news/feeds (`0` disables news caching). |
| `search_ttl_days` | integer | `14` | Retention for Open Library metadata and candidates. |
| `summaries_ttl_days` | integer | `90` | Lookup window for cached summaries `(target, model, style)`. |
| `views_ttl_days` | integer | `14` | Retention for opt-in `.html`/`.md` files in `views/`. |
| `auto_prune` | boolean | `true` | Opportunistic cleanup (throttled to once per 24h via `.last_prune`). |

> **Privacy**: Directories use `0700` and files use `0600`. `srz config init` uses exclusive creation and refuses to overwrite; loading rejects symlinks and warns on Unix if a config containing an `api_key` is accessible to group or other users (`mode & 0o077 != 0`). Views are only written when requested via `--open` or `-o`.
