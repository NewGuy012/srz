# Architecture & Design

`srz` (Summarize) is a local-first Rust CLI that turns webpages, YouTube videos, documents (`.pdf`, `.epub`, `.docx`, `.pptx`, text, HTML), books, news feeds, and piped streams into structured summaries and grounded Q&A using local OpenAI-compatible AI servers (`llama.cpp`, `Ollama`, `LM Studio`, `vLLM`).

Its design centers on four principles:

- **Local-first & private**: Everything—from content extraction and token counting to reading history (`srz.db`)—runs and stays on your device.
- **Fast startup**: Offline library commands and cache hits run synchronously; an async runtime starts only when network or LLM work is needed.
- **Single-pass synthesis**: Instead of slow multi-round map-reduce loops, oversized documents are trimmed to salient sections in memory so answers start streaming immediately.
- **Memory-safe Rust**: `#![forbid(unsafe_code)]` is enforced crate-wide alongside strict URL, file, and terminal safety checks.

---

## 1. System Overview

The diagram below traces how an input moves through routing, extraction, context budgeting, streaming, and local storage:

```mermaid
flowchart TD
    subgraph Inputs["1. Input & Routing"]
        CLI["CLI / Env / config.toml"] --> Router{"Subcommand Router"}
        Router -->|"srz web (YouTube)"| YT["YouTube Captions"]
        Router -->|"srz web (Article)"| Web["Web Scraper (Readability)"]
        Router -->|"srz web (.pdf) / srz document"| Docs["PDF & ZIP Extractors (EPUB, DOCX, PPTX)"]
        Router -->|"srz document (Text) / srz stdin"| Text["File / Stdin Reader"]
        Router -->|"srz book"| Book["Book Pipeline"]
        Router -->|"srz news"| News["Feed & OPML Parser"]
        Router -->|"srz ask"| Ask["Grounded Q&A"]
        Router -->|"srz browse / utility"| Local["TUI & Library Commands"]
    end

    subgraph Fetch["2. Extraction & Grounding"]
        YT --> YTCap["Captions & Chapters (Auto-Translate Fallback)"]
        Book --> BookMeta["Open Library + Wikipedia (DDG Fallback)"]
        News --> FeedRes["Feed Parsing, Offline CBMi Decode & Concurrent Scrape"]
        Ask --> BM25["BM25 Passage Retrieval (Single / Multi-Doc)"]
    end

    subgraph Engine["3. Budgeting & Streaming"]
        Probe["Server Probe (/props, /api/show)"] --> Budget["DynamicBudget (n_ctx)"]
        Budget -.->|"Sets usable limit"| Fit{"Fits in Single Pass?"}
        Web --> Fit
        Docs --> Fit
        Text --> Fit
        YTCap --> Fit
        BookMeta --> Fit
        Fit -->|"No"| Compress["CPU Stratified Compression"]
        Fit -->|"Yes"| Prompt["Prompt & Source Fence"]
        Compress --> Prompt
        FeedRes --> Prompt
        BM25 --> Prompt
        Prompt --> SSE["Zero-Copy SSE Stream"]
    end

    subgraph Output["4. Output & Persistence"]
        SSE -->|"Reasoning / Think Blocks"| Stderr["Progress & Thought Timer (stderr)"]
        SSE -->|"--stream"| StreamOut["Line-Buffered Markdown (stdout)"]
        SSE -->|"Completed"| Save["Atomic Write to srz.db"]
        Save -->|"Interactive TTY"| Pager["Pager (less -RFX)"]
        Save -->|"Piped / --plain / --json"| PlainOut["Clean Output (stdout)"]
        Save -->|"--open / -o"| Views["Reader Views (views/)"]
    end
```

### Codebase Map

`src/` separates CLI workflows from ingestion, LLM budgeting, storage, terminal UI, and OS utilities:

```text
src/
├── commands/   # CLI workflows (summarize, ask, library, diagnostics, completions)
├── config.rs   # Argument parsing, config loading, profiles, and bounds validation
├── engine/     # LLM client, SSE streaming, token budgeting, prompts, and compression
├── sources/    # Web scraper, PDF/ZIP document extractors, YouTube, books, and news feeds
├── storage/    # Embedded redb database (srz.db), cache TTLs, LRU pruning, and exports
├── system/     # Hardware detection, SHA-256, xml/text tools, ZIP, safe fs, and updater
├── ui/         # Shared Markdown parser, terminal formatting, HTML reader, and TUI
├── lib.rs      # Crate root (exports commands/config/engine/ui; keeps internals pub(crate))
└── main.rs     # Binary entry point, lazy runtime startup, and error reporting
```

| Module | Link | Responsibility |
| :--- | :--- | :--- |
| **Entry** | [`main.rs`](https://github.com/NewGuy012/srz/blob/master/src/main.rs), [`lib.rs`](https://github.com/NewGuy012/srz/blob/master/src/lib.rs) | Parses config, hands off to command routing, and enforces `#![forbid(unsafe_code)]`. |
| **Commands** | [`src/commands/`](https://github.com/NewGuy012/srz/tree/master/src/commands) | Runs sync offline actions directly; spins up a single-threaded Tokio runtime only for network/AI work. |
| **Config** | [`src/config.rs`](https://github.com/NewGuy012/srz/blob/master/src/config.rs) | Defines CLI flags, `config.toml` profiles, `[styles.*]`, `[feeds.*]` bundles, and input limits. |
| **Engine** | [`src/engine/`](https://github.com/NewGuy012/srz/tree/master/src/engine) | Discovers server `n_ctx`, budgets tokens, compresses long text, fences prompts, and parses SSE streams. |
| **Sources** | [`src/sources/`](https://github.com/NewGuy012/srz/tree/master/src/sources) | Extracts clean text from webpages, YouTube, PDF/EPUB/DOCX/PPTX files, books, and RSS/Atom/OPML feeds. |
| **Storage** | [`src/storage/`](https://github.com/NewGuy012/srz/tree/master/src/storage) | Manages `srz.db` (`redb`), TTL caches, reading history, chat sessions, tags, and LRU eviction. |
| **UI** | [`src/ui/`](https://github.com/NewGuy012/srz/tree/master/src/ui) | Renders ANSI terminal Markdown, HTML reader views, spinners, `$PAGER` output, and the `crossterm` TUI. |
| **System** | [`src/system/`](https://github.com/NewGuy012/srz/tree/master/src/system) | Probes host RAM/CPU, handles atomic file writes, safe ZIP/XML parsing, SHA-256, and self-updates. |

---

## 2. Request Lifecycle

```mermaid
sequenceDiagram
    autonumber
    actor User
    participant CLI as CLI & Router
    participant Search as Book Search
    participant Scraper as Web Scraper
    participant LLM as LLM Client (SSE)
    participant DB as srz.db (redb)

    User->>CLI: srz book "The Hobbit"
    CLI->>DB: Lookup summary cache key
    alt Cache Hit (<1ms)
        DB-->>CLI: Saved summary & reasoning
        opt --open
            CLI->>CLI: Create/reuse HTML view
        end
        CLI-->>User: Print cached summary
    else Cache Miss
        CLI->>Search: Query Open Library & Wikipedia
        opt Ambiguous match (TTY)
            CLI-->>User: Prompt choice [1-4]
        end
        CLI->>Scraper: Fetch & clean reference page
        CLI->>DB: Cache extracted page text
        CLI->>LLM: POST /v1/chat/completions (stream: true)
        loop Streaming SSE
            LLM-->>CLI: Thought timer (stderr) / live tokens (--stream)
        end
        CLI->>DB: Save summary, stats & cache key (single transaction)
        alt Interactive TTY
            CLI-->>User: Render in pager (less -RFX)
        else Piped / --plain / --json
            CLI-->>User: Clean Markdown or JSON on stdout
        end
    end
```

Every summarization request follows four steps:

1. **Instant cache check**: `srz` computes a key from the target, active model, and summary style (plus an options hash when custom styles, `--lang`, or `--focus` are active). If found in `srz.db`, it returns the saved summary and reasoning immediately without network or AI calls and merges any new `--tag` values.
2. **Bounded extraction & prompt fencing**: Size-capped readers strip boilerplate and ads, cache the extracted text, and place external content inside `<source_document>` tags (or `<reference_context>` / `<news_articles>` for books and news digests), escaping any look-alike closing tags so untrusted text cannot act as instructions.
3. **One-pass streaming**: After sizing the prompt to the server's context window, `srz` streams tokens over SSE. While the model reasons, `stderr` displays a live status line (e.g., `💭 Thinking: ...` → `💭 Thought for 5.2s`), or the full trace with `--show-thinking`. Passing `--stream` prints line-buffered Markdown live; otherwise `stdout` stays clean for piping (`--plain`, `--json`) or opens in `$PAGER` (`less -RFX`) on an interactive terminal.
4. **Atomic persistence**: Summaries, word counts, and reasoning notes commit together in one `redb` transaction. Standalone `.html` and `.md` files in `views/` are created when requested via `--open`, `-o`, or `srz index` (which materializes missing reader views); `index.html` only emits links for files that exist on disk.

---

## 3. Input Routing & Content Pipelines

`srz` uses explicit subcommands (`web`, `document`, `book`, `news`, `stdin`, `ask`) and scopes automatic format sniffing to `web` and `document`:

```mermaid
flowchart TD
    Root["srz &lt;command&gt;"] --> WebCmd["srz web &lt;url&gt;"]
    Root --> DocCmd["srz document &lt;path&gt;"]
    Root --> BookCmd["srz book &lt;title&gt;"]
    Root --> NewsCmd["srz news &lt;topic | feed&gt;"]
    Root --> StdinCmd["srz stdin"]
    Root --> AskCmd["srz ask [source flags]"]

    WebCmd --> YTCheck{"YouTube URL?"}
    YTCheck -- Yes --> YTFlow["Timed-Text Captions"]
    YTCheck -- No --> PDFUrl{"Ends in .pdf?"}
    PDFUrl -- Yes --> RemotePDF["PDF Extractor"]
    PDFUrl -- No --> ArticleFlow["Readability Scraper"]

    DocCmd --> DocSniff{"Extension or Magic Bytes"}
    DocSniff -- ".pdf or %PDF-" --> LocalPDF["PDF Extractor"]
    DocSniff -- ".epub / .docx / .pptx or ZIP" --> OfficeExtract["EPUB / DOCX / PPTX Extractor"]
    DocSniff -- "HTML / MD / TXT / JSON" --> TextDoc["HTML Normalizer / Text"]
```

- **Web & YouTube (`srz web`)**: Extracts articles with Mozilla Readability (`dom_smoothie`, offloaded via `spawn_blocking` after truncating Wikipedia HTML before reference sections), skips `<script>`, `<style>`, `<svg>`, and `<noscript>` blocks during streaming HTML-to-Markdown conversion (`system::xml::XmlScanner`), downloads `.pdf` URLs (up to 20 MB) into the PDF extractor, and pulls YouTube timed-text captions and description chapters (with English auto-translation fallback) using a request-scoped HTTP client without downloading video.
- **Documents & Stdin (`srz document`, `srz stdin`)**: Reads local files up to 20 MB (`stdin` up to 10 MB) and identifies PDFs (`%PDF-`), Office/ebook archives (`PK\x03\x04` single-open ZIP inspection capped at 50 MB decompressed for EPUB, `.docx`, `.pptx`), HTML, Markdown, JSON, and plain text. Reference-tail stripping stays enabled for web/HTML/PDF and disabled for multi-chapter EPUB/DOCX/PPTX documents; `srz document` and `srz ask --document` share the same cache entry keyed by canonical path, byte length, and mtime (`{canonical_path}:{len}:{mtime_ms}`).
- **Books (`srz book`)**: Overlaps AI server capability probing with concurrent Open Library and Wikipedia lookups (all async pipelines—`web`, `document`, `book`, `stdin`, `news`, and `ask`—overlap `init_with_capabilities()` with ingestion, while `LazyScraper` defers HTTP client setup until needed). It cuts reference/bibliography sections early, focuses on plot/synopsis (fiction) or overview/themes (non-fiction), and falls back to Open Library's editorial description before relying on model memory.
- **News (`srz news`)**: Aggregates Google News RSS queries, RSS/Atom/JSON feeds, `@bundle` groups (`[feeds.*]`), or `--opml` files with round-robin interleaving. Google News `CBMi` links decode offline without extra HTTP redirect hops or duplicate raw-URL cache writes, articles scrape concurrently, and paywalled sites fall back to feed snippets.
- **Grounded Q&A & Library Search (`srz ask`, `srz find`)**:
  - `srz ask` answers questions against a URL, file, book, latest read, or multi-document library slice (`--library` / `--tag`, citing entries as `[#ID]`). On long texts, passages are scored in memory using **BM25** (`k1 = 1.2`, `b = 0.75`, whole-word matching with stop-word filtering) and placed back in reading order within budget. Multi-turn sessions keep Turn 1's context prefix stable for server KV-cache reuse while refreshing passages on follow-up topic shifts.
  - `srz find` searches saved summaries offline in `srz.db`, stripping stop words and scoring `10 * title_or_author + 5 * tags + body_or_url` (most recent first on ties).

---

## 4. Context Sizing, Compression & Performance

### Hardware Awareness & Token Budgeting

`srz` reads host RAM and CPU info safely via native OS interfaces (`sysctl` on macOS, `/proc/meminfo` on Linux, PowerShell/WMI on Windows) to power `srz recommend` and `srz config init`. Both commands are model-agnostic: they recommend a context window (`8k` / `32k` / `64k` / `128k`) for your RAM tier (see the [Hardware Tier Reference Matrix](index.md#hardware-tier-reference-matrix)).

At runtime, when `model` is unset, `srz` queries `/v1/models` (caching the discovered list on `LlmClient` to avoid duplicate fetches during context probing) and selects a uniquely `loaded` model (llama.cpp router mode) or the sole returned model, prompting interactively in a TTY if multiple candidates exist (or failing clearly in piped/`--quiet`/`--json` runs). Completion requests omit `temperature` so each backend uses its own model sampling defaults. `DynamicBudget` probes local servers live on each run for their context window (`/props?model=...` then `/props`, `/api/show` for Ollama, or `/v1/models` if `n_ctx` is missing or `0`) so runner changes take effect immediately—never skipping probes even when `context_window` is configured. If a configured `context_window` exceeds the live local `n_ctx`, `srz` clamps down to live `n_ctx` to prevent server overflows (while honoring intentional caps `<=` live `n_ctx`). `srz` clamps `n_ctx` between `2,048` and `2,097,152`, emits an upfront backend-aware `⚠` warning on `stderr` when local context is mismatched, compressed below your hardware tier, or `<= 8k` on `32k+` hardware, and computes usable prompt room:

```text
usable = n_ctx - (max_completion + system_margin + cushion)
```

- **`max_completion`**: Uses `--max-tokens` or your active style preset (`1,536` for `concise`, `2,048` for `bullets` or custom styles, `8,192` for `detailed`; direct callers passing unset/zero fall back to `(n_ctx / 4).clamp(1024, 8192)`), capped at `n_ctx / 3`.
- **`system_margin` & `cushion`**: Reserves `500` tokens for instructions/tags plus a 5% buffer (`200`–`1,600` tokens) so minor tokenizer variance never overflows the server.
- **`srz ask` split**: Reserves 50% of `usable` for retrieved passages and 40% for recent conversation turns.

Token counts are checked locally in memory using a single conservative model-agnostic estimator (`118%` safety margin) without extra server roundtrips.

### Single-Pass Stratified Compression & Streaming

If a document fits within `usable`, it goes straight to the model untouched. If it exceeds budget, `srz` compresses it on CPU in milliseconds rather than running slow multi-pass summary loops:

1. Splits on paragraphs, headings (`#`/`##`/`###`), and YouTube chapter timestamps (ignoring `#` comments inside code fences).
2. Preserves the opening intro (**up to 25%**), closing conclusion (**up to 15%**), and heading outline (**up to 30%**).
3. Fills the remaining budget with the highest-scoring middle paragraphs matching the document's core topics (centroid BM25), joined by `...` in reading order.

For output, zero-copy SSE parsing (encapsulated in `engine::sse`, accepting both `"reasoning_content"` and `"reasoning"`) reads chunks directly from the socket, `--stream` buffers complete lines across code fences via `StreamMarkdownRenderer` so terminal Markdown styles never tear mid-word, web/feed fetches request `gzip` compression with bounded decompression (while SSE LLM requests send `Accept-Encoding: identity`), and `stdout` remains isolated from `stderr` progress and file links.

---

## 5. Storage & Caching

All state lives in one embedded `redb` database (`srz.db`, pre-created with `0600` permissions) under your OS data directory (`~/.local/share/srz/` on Linux/macOS), while opt-in reader views live under your cache directory (`~/.cache/srz/`):

```mermaid
graph TD
    subgraph Data["~/.local/share/srz/ (0700)"]
        DB["srz.db (redb, 0600, ACID)"] --> T1["history: saved summaries, metrics & reasoning"]
        DB --> T2["cache_key_to_id: key + options hash -> history ID"]
        DB --> T3["chat_sessions: multi-turn Q&A transcripts"]
        DB --> T4["cache_pages: web, YouTube & PDF text"]
        DB --> T5["cache_search: Open Library & search results"]
        DB --> T6["meta: ID sequences & schema metadata"]
    end

    subgraph Cache["~/.cache/srz/ (0700)"]
        Views["views/: {slug}-{hash8}.html / .md (via --open or -o)"]
    end
```

| Store | Default TTL | Eviction / Cleanup | Purpose |
| :--- | :--- | :--- | :--- |
| **`history`** | Permanent | `--reset-db` | Reading library, word/speed metrics, tags, and reasoning traces. |
| **`cache_key_to_id`** | **90 days** | TTL / `srz cache clean` | Sub-millisecond summary cache hits without deleting `history`. |
| **`chat_sessions`** | Permanent | `--delete-chat` / `--reset-db` | Persisted multi-turn `srz ask` conversations. |
| **`cache_pages`** | **7 days** (News: **2 hours**) | TTL / Bounded LRU | Extracted webpage, YouTube transcript, and PDF text. |
| **`cache_search`** | **14 days** | TTL / Bounded LRU | Open Library metadata and candidate lists. |
| **`views/`** | **14 days** | TTL / Disk LRU | Opt-in HTML/Markdown views with collision-safe `{slug}-{hash8}` names. |

ACID transactions keep writes crash-safe while allowing concurrent readers without a background database daemon. Summary counts use O(1) table metadata (`summary_count`), searches project slim rows without reasoning blobs, and index refreshes compute stats and entries in a single pass. `srz cache clean` clears temporary cache tables (`cache_key_to_id`, `cache_pages`, `cache_search`, plus any legacy `cache_caps` table) and `views/` without touching `history` or `chat_sessions`. When temporary caches exceed the **500 MB** budget (configurable in `config.toml`, counting `cache_key_to_id` entries as exact `key.len() + 8` bytes), an opportunistic 24-hour auto-prune evicts the oldest cache records by timestamp without touching `history` or `chat_sessions`.

---

## 6. Security & Privacy

`srz` layers compile-time safety, local isolation, and network defenses:

- **100% Safe Rust**: `#![forbid(unsafe_code)]`, zero non-test `.unwrap()`/`.expect()`, and `deny.toml` supply-chain checks.
- **Private Storage & Safe I/O**: Zero telemetry, `0700`/`0600` owner-only permissions, `api_key` `Debug` redaction and Unix permission warnings, symlink rejection on config, database, OPML, and writes, FD-based TOCTOU checks on file loads, exclusive `config init`, atomic temp-file swaps (`sync_all` + rename), CSV formula-injection neutralization, and strict YAML string escaping on export.
- **Prompt, Terminal & Display Isolation**: Wraps untrusted text and titles in `<source_document>` boundaries (or `<reference_context>` / `<news_articles>` for books and news, escaping look-alike closing tags), applies `default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:;` CSP to summary HTML views (and `script-src 'unsafe-inline';` without `img-src` on the offline `index.html` dashboard), strips unsafe ANSI/CSI/OSC/ESC-smuggling/BiDi escapes from terminal output, pins macOS helpers (`/usr/bin/open`, `/usr/bin/pbcopy`), reaps child processes, and restores TUI state via RAII and a panic hook.
- **Network, Parser & Update Hardening**: Pins TLS `>= 1.2` and validates public URLs plus resolved DNS sockets (`PublicDnsResolver`, blocking private, loopback, link-local, CGNAT, metadata, dotless, ULA, site-local, and IPv6 transition targets). Rejects encrypted PDFs upfront (`/Encrypt` pre-flight + post-load guard) and bounds reads and decompression (`10 MB` web/stdin, `20 MB` files/PDFs, `50 MB` decompressed document ZIPs and extracted PDF text, `128 MiB` release ZIPs with a `100 MiB` binary entry cap, `120 MiB` `tar.gz` stream, `16,384` archive entries, bounded `flate2` gzip). LLM clients forbid URL credentials, redirects, and sending an `api_key` over cleartext non-loopback HTTP; `srz upgrade` enforces HTTPS-only redirects to allowlisted GitHub hosts, SHA-256 verification, a `--version` sanity check, and automatic rollback (CI releases also attach SLSA Build Level 3 provenance verified via `gh attestation verify`).

---

## 7. Related Guides

- [Getting Started](index.md) — Install `srz`, connect an LLM, and run your first summaries.
- [Reference](reference.md) — Subcommands, flags, TUI keybindings, and `config.toml`.
- [Rust Learning Guide](rust_learning_guide.md) — Deep dive into `srz`'s Rust idioms and internals.
- [Changelog](changelog.md) — Release history and breaking changes.
