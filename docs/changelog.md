# Changelog

All notable changes to `srz` are documented in this file.

## Release Notes Template

> [!TIP]
> Keep release notes concise, user-friendly, and focused on practical user impact. Avoid internal implementation minutiae or duplicate bullets; group related refactors into cohesive, readable highlights.

```markdown
## vX.Y.Z

### Summary

> Concise 1–2 sentence overview highlighting the primary focus, key features, and user benefits of this release.

### Changes
- **User-Facing Feature / Command**: Clear description of the new capability and how it benefits the user.
- **Performance / Usability Enhancement**: Concise explanation of the optimization or UX improvement.
- **Fix / Security Hardening**: Brief description of the bug resolved or security enhancement.
```

---

## v0.8.4

### Summary

> Introduces the native macOS menu bar app (`srz.app`) with automated Apple Silicon `.dmg` builds on GitHub Releases, adds NDJSON streaming and `ask --id` / single-turn `--resume` CLI support, and improves TUI/HTML library views, storage performance, and pipeline modularity.

### Changes
- **macOS Menu Bar App (`srz.app`) & Release `.dmg`**: Added a lightweight native SwiftUI menu bar app for macOS 14+ (Apple Silicon) with global `⌥⌘S` shortcut, quick summary composer for links, PDFs, clipboard text, books, and news, live streaming Markdown & thinking output, inline follow-up Q&A, expandable Reader window, searchable summary history, inline settings, and local model switching. Added `scripts/build-macos-app.sh` (`--dmg`, `--install`, `--open`) and automated Apple Silicon `.dmg` packaging with SHA-256 checksums and SLSA provenance attestations in GitHub Releases.
- **NDJSON Streaming, `ask --id`, Single-Turn `--resume` & `config show --json`**: Combined `--stream --json` now emits newline-delimited JSON (`thinking`, `delta`, `result`) for UI and automation clients; `srz ask --id <ID>` grounds Q&A directly on a saved library entry; `srz ask --resume <ID> "<question>"` runs single-turn unless `-i` is passed; and `srz config show --json` prints machine-readable active configuration.
- **TUI, HTML Dashboard & Pipeline Fixes**: `srz index` now materializes missing HTML reader views with live links; `srz browse` idles at zero CPU and requires two-step confirmation (`d` then `y`/`d`) before deleting entries; terminal streaming refreshes width live with safe fallbacks; multi-chapter document extraction and trimmed `srz ask` history are preserved; and `srz.db` history projections stream with `O(1)` counts alongside `/v1/models` cache reuse and CBMi news cache deduplication.
- **Codebase Cleanup, Dependencies & Docs**: Split `completions`, `export`, `prompts`, and `xml` into focused modules, updated `tokio` and transitive crates in `Cargo.lock`, bumped `softprops/action-gh-release` to `v3.1.1`, and synced `README.md` and `docs/`.

---

## v0.8.3

### Summary

> Switches local `n_ctx` detection to live per-run probing, clamps oversized `context_window` overrides to prevent server overflows, replaces post-output dim tips with upfront tiered backend-aware `⚠` warnings across all LLM commands, and streamlines documentation with a 6-tier `ggml-org` model matrix.

### Changes
- **Live Local `n_ctx` Probing & Override Clamping**: Probes local LLM servers live on every run (even when `context_window` is configured) so runner context changes—such as switching `4k` → `64k` on the same model—take effect immediately without stale cache entries. When a configured `context_window` exceeds live local `n_ctx`, `srz` clamps down to live `n_ctx` to prevent server overflows while honoring intentional lower caps silently. `srz config init` now comments out `# context_window` so auto-detection stays active by default, and legacy `cache_caps` tables are dropped automatically on prune or `srz cache clean`.
- **Upfront Low-Context Warnings & Diagnostics**: Replaces the post-output dim `💡 Tip` (which only ran in `summarize_document` and skipped documents above 70% of the hardware recommendation) with a single upfront backend-aware `⚠` warning on `stderr` across summarization, book, news, and Q&A (`srz ask`) runs. Fires immediately when local `n_ctx` is `<= 8k` on `32k+` hardware, when an override is clamped, or whenever input/history is compressed below your hardware tier (suppressed on `--quiet` and `--json`), with runner-specific guidance for `llama.cpp`, Ollama, and other OpenAI-compatible servers. `srz doctor` now reports override clamping and the same backend-aware guidance. Note: removes the deprecated `hint` field from `LlmOutput` and `SummaryOutcome` JSON output.
- **Documentation Streamlining & Model Matrix**: Flattened `docs/src/` into `docs/`, consolidated chapters into `index.md`, `reference.md`, `architecture.md` (including security controls), and `rust_learning_guide.md`, removed superseded docs and the standalone security audit log, refreshed `README.md`, and added a 6-tier `ggml-org` (`llama.cpp`) model recommendation matrix in `docs/index.md` linked from `README.md` and `docs/reference.md`.

---

## v0.8.2

### Summary

> Removes hardcoded model names and model-specific branches in favor of automatic `/v1/models` detection with interactive terminal selection, defers sampling defaults to the backend, makes hardware recommendations and `config.toml` templates model-agnostic, streamlines architecture docs, and refreshes transitive dependencies.

### Changes
- **Automatic Model Detection & Interactive Picker**: Made `--model` / `Cli::model` optional (removing the Gemma 4 default); when unset, `srz` queries `/v1/models` and selects a uniquely `loaded` model (llama.cpp router mode) or the sole returned model, prompts interactively on `stderr` when multiple candidates exist in a TTY (valid for that run with a `config.toml` tip), and fails cleanly with the candidate list in piped, `--quiet`, or `--json` runs. `srz models` now marks loaded models `[LOADED]`, `srz doctor` reports non-interactive auto-resolution (`resolved_model` in `--json`), and cache/DB entries record the resolved model ID.
- **Model-Agnostic Defaults, Hardware Advisor & Token Budgeting**: Removed `temperature: 0.3` from `/chat/completions` so backends use their own sampling defaults; replaced `TokenizerKind` model-name checks (`Gemma` / `Llama3` / `Cl100k`) with a single conservative estimator (`118%` margin); made `srz recommend`, `srz doctor`, and `srz config init` model-agnostic (RAM-tier context windows and generic launch commands only, omitting `model` and commenting out example profiles in generated `config.toml`). Note: `srz recommend --json` drops hardcoded model fields and `srz doctor --json` sets `llm.configured_model` to `null` when unset.
- **Documentation & Dependency Updates**: Updated `README.md`, `quickstart.md`, `configuration.md`, `commands.md`, and streamlined `architecture.md` for readability; refreshed transitive crates in `Cargo.lock` (`hyper-rustls`, `jni`, `jni-macros`, `jobserver`, `rustc-hash`, `tracing`, `zlib-rs`, `block-buffer`, `cc`, `android_system_properties`, `windows-link`), dropped obsolete `combine`, `same-file`, `walkdir`, and `winapi-util`, and synced `deny.toml`.

---

## v0.8.1

### Summary

> Fixes formatted HTML title extraction, multi-turn `srz ask` context overflows, `auto_prune = false` initial cleanup, UI header formatting, and summary persistence durability; tightens prompt, PDF, and color-env bounds; refreshes lockfile dependencies while pruning `fs_extra`; and syncs CLI and configuration documentation.

### Changes
- **HTML Title, Multi-Turn Q&A & Persistence Fixes**: Fixed `extract_title_from_html` aborting on leading whitespace or closing tags in formatted HTML; capped follow-up retrieval and conversation history tokens in multi-turn `srz ask` sessions (reusing Turn 1 context directly when the full corpus fits); lazily created Q&A database chat sessions only after the first completed LLM turn; prevented `auto_prune = false` from running on initial execution without `.last_prune`; widened TUI token sums to `u64`; unified `Summary` / `Answer` header formatting; and persisted fresh summaries to `srz.db` before writing `--output` or stdout.
- **Prompt, PDF & Terminal Hardening**: Bounded custom `[styles.<name>]` prompts to 4,096 characters and accounted for directive/wrapper tokens before body truncation in `LlmClient::prepare_prompt`; capped PDF operand array nesting depth in `PdfWalker::decode_operands`; ignored empty `NO_COLOR` / `CLICOLOR_FORCE` variables per spec; surfaced warnings on cached tag-merge failures; and deduplicated Bash file completions.
- **Deterministic Outputs & Dependency Refresh**: Added deterministic sorting for `srz doctor --json` profile lists, DB stats/session tie-breakers, and BM25 centroid selection; switched `srz upgrade` tarball extraction to `MultiGzDecoder`; updated 26 compatible transitive crates in `Cargo.lock` (`aws-lc-rs`, `aws-lc-sys`, `rustls`, `hyper`, `tokio`, `serde`); and removed unused `fs_extra`.
- **Documentation Sync**: Fixed missing `-o` flags in `srz export` examples across `README.md` and `docs/src/commands.md`, replaced local filesystem links in `docs/src/security_audit.md`, and aligned config precedence, custom style rules, `news_ttl_hours`, Rust MSRV badge (`>=1.91`), TUI keybindings, and architecture notes.

---

## v0.8.0

### Summary

> Upgrades `lopdf` to `0.48` with stricter bounded PDF stream decompression, supports abbreviated PDF stream filter names, and refreshes lockfile dependencies.

### Changes
- **PDF Decompression Limits & Filter Aliases**: Upgraded `lopdf` (`0.42` → `0.48`) in `Cargo.toml` and `src/sources/document.rs`, enforced `max_decompressed_size` via `lopdf::LoadOptions` and `stream.decompressed_content_with_limit` on fallback streams, recognized abbreviated PDF filter names (`Fl`, `LZW`, `RL`), and updated `Object::Real` handling for `lopdf` 0.48's `f64` values.
- **Dependency & Policy Updates**: Refreshed `Cargo.lock` dependencies (`lopdf` `0.42.0` → `0.48.0`, `serde_json` `1.0.154` → `1.0.157` addressing `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`, `redb` `5.0.0` → `5.0.1`, `rustls` `0.23.46` → `0.23.48`, `http` `1.5.0` → `1.6.0`, `sha2` `0.10.9` → `0.11.3`, `aes` `0.8.4` → `0.9.4`, `weezl` `0.1.12` → `0.2.1`) and removed the obsolete `cpufeatures:0.2` duplicate-version exemption from `deny.toml`.

---

## v0.7.17

### Summary

> Adds custom `[styles.*]` prompt templates, `--focus` and `--lang` directives, library tagging with `srz show` and cited multi-document `srz ask`, zero-dependency `.docx`/`.pptx` extraction, and `@bundle` / `--opml` news digests with zero new external dependencies.

### Changes
- **Custom Styles, Focus & Output Language**: Added `[styles.<name>]` prompt templates in `config.toml`, `--focus <TEXT>` directives, and `--lang <LANG>` translation support (placed outside `<source_document>` boundaries with backward-compatible cache fingerprinting).
- **Library Tags, `srz show` & TUI Filtering**: Added `--tag <TAG>` across ingestion commands, `find` (optional query), and `history` (merging tags on cache hits and exporting them in Markdown YAML frontmatter and CSV), added `srz show <ID>`, and added `#tag` display plus `[f]` source-type cycling in `srz browse`.
- **Multi-Document Q&A & Office Documents**: Added cross-library BM25 Q&A via `srz ask --tag` / `--library` (`--sources 1..=10`) with `[#ID]` citations and bounded `srz://library?ids=...` `--resume` support, plus zero-dependency `.docx` and `.pptx` extraction (including slide speaker notes and unified `50 MB` archive bounds) using single-open `ZipReader` inspection.
- **News Bundles, OPML & Docs**: Added named `[feeds.*]` bundles (`srz news @morning` with bundle defaults and `-t`/`-l` overrides) and SSRF/symlink-guarded `--opml <PATH>` imports with bounded round-robin interleaving and deduplication, along with updated shell completions and documentation.
- **Supply-Chain Slimming, Hardening & Consolidation**: Dropped `reqwest` `gzip` and `system-proxy` features (`Cargo.lock`: 269 → 260 packages; removing `async-compression`, `compression-codecs`, `system-configuration`, and `core-foundation:0.9`) in favor of bounded `flate2` gzip decompression (`maybe_gunzip`), blocked single-label/dotless hostnames in SSRF checks, sanitized invalid tags, URLs, unknown `--profile` names, and terminal `#tag` badges, fixed OOXML parser depth/heading/path edge cases, and consolidated duplicated logic and test fixtures.

---

## v0.7.16

### Summary

> Replaces `pdf-extract` with `lopdf` and drops `tokio-macros`, eliminates all non-test `.unwrap()`/`.expect()` panics, fixes caching, HTML title, and streaming bugs, and tightens PDF, TLS, symlink, and terminal security.

### Changes
- **Slimmer Dependencies & Zero Non-Test Panics**: Replaced `pdf-extract` with `lopdf` (`default-features = false`) and removed `tokio-macros` via lightweight `block_on`/`join2` helpers (`Cargo.lock`: 279 → 269 crates), removed every non-test `.unwrap()`/`.expect()`, and deduplicated parsing, UI, storage, and config code.
- **Caching, Extraction & Upgrade Fixes**: Fixed `--json` summaries skipping database/cache persistence, fixed `og:title` double HTML-entity decoding, fixed `redb` initialization lock contention and empty-DB prune creation, improved BM25 hyphen query matching and mid-delta `<think>` parsing, and allowed `api.github.com` release lookup redirects in `srz upgrade`.
- **Encrypted PDF & Security Hardening**: Rejected all encrypted PDFs and oversized streams pre-load with panic-free `PdfWalker`, enforced TLS ≥ 1.2 on HTTP clients, pinned `/usr/bin/open` and `/usr/bin/pbcopy` on macOS, tightened ZIP/EPUB/SSE/terminal bounds, and guarded against symlinks in `Cache::clean()` and installer scripts.

---

## v0.7.15

### Summary

> Replaces implicit root target auto-detection with explicit subcommands (`web`, `document`, `book`, `news`, `stdin`) and explicit `srz ask` source flags, keeping format auto-detection scoped strictly inside `web` and `document`.

### Changes
- **Explicit Ingestion Subcommands (`BREAKING`)**: Replaced root `<TARGET>` auto-detection with `srz web <URL>`, `srz document <PATH>`, `srz book <TITLE> [--author <AUTHOR>]`, `srz news <TOPIC|FEED_URL>`, and `srz stdin`, preventing book titles or command typos from misrouting.
- **Scoped Format Detection**: Kept automatic URL routing inside `srz web` (YouTube captions, remote `.pdf` URLs, and generic webpages) and added magic-byte sniffing (`%PDF-`, EPUB ZIP, HTML) alongside extension checks in `srz document`.
- **Explicit `srz ask` Flags & Shell Completions**: Replaced positional `srz ask` target guessing with mutually exclusive `--web`, `--document`, `--book` (`--author`), and `--library` flags (defaulting to the latest read when omitted), updated `srz browse` direct chat handoff, and refreshed shell completions and docs.
- **Dependency Updates**: Upgraded `dom_smoothie` (`0.19` → `0.20`) and refreshed lockfile dependencies.

---

## v0.7.14

### Summary

> Replaces `ratatui` with a pure-`crossterm` TUI, upgrades `redb` to v5 with leaner dependency features and lazy single-thread startup, improves `srz ask`, shell completions, and cache reliability, and hardens networking, parsing, secrets, terminal output, and release pipelines.

### Changes
- **Leaner Binary, `redb` v5 & Faster Startup**: Replaced `ratatui` with a lightweight `crossterm` dashboard for `srz browse`, upgraded `redb` (`4.6.0` → `5.0.0`) and lockfile dependencies, trimmed crate features (`clap`, `tokio`, `reqwest`, `toml`, `crossterm`), and executed offline subcommands and cache hits synchronously before lazily starting a `current_thread` Tokio runtime.
- **CLI, `srz ask` & Storage Improvements**: Derived shell completions directly from the CLI definition, defaulted `--max-tokens` to the active `--style` preset, validated positive limits, unknown `--profile` names, and conflicting `srz ask` flags, improved `srz ask` KV-cache/BM25 retrieval (`--resume` source metadata, `--json`/`-o`, REPL recovery), and fixed bare `srz cache prune`, book URL caching, and canonical `file://` lookups.
- **Network, Document & Secrets Hardening**: Enforced post-DNS SSRF resolution guards and strict LLM URL/credential/redirect checks, redacted `api_key` secrets across logs and `--help` (with `--api-key` warnings, commented starter templates, and exclusive `0600` `srz config init`), pre-flight bounded PDF/EPUB/ZIP decompression, and eliminated quadratic XML and line-chunking bottlenecks.
- **Terminal, Reader & Pipeline Safety**: Buffered split `<think>` tags and fenced untrusted titles in `srz ask`, sanitized terminal escape/BiDi/UNC-link vectors, tightened single-document HTML CSP and view symlink checks, reaped `$PAGER`/browser child processes, hardened TUI TTY/shortcut handling, and strengthened TLS, semver, checksum verification, and secret masking across installers and CI.

---

## v0.7.13

### Summary

> Fixes `redb` `DatabaseAlreadyOpen` lock conflicts across `srz doctor`, `srz ask`, `srz browse`, and `srz cache clean --reset-db`, refines reasoning spinner formatting to fit the live terminal width without wrapping, and cleans up `Cargo.toml` metadata.

### Changes
- **Database Handle Reuse (`DatabaseAlreadyOpen` Fix)**: Reused any open `Cache` database handle in `srz doctor` (`diagnose_database`), `srz ask`, `srz browse`, and `srz cache clean --reset-db` instead of opening a conflicting second `redb` connection to `srz.db`.
- **Reasoning Spinner Cleanup & Terminal Width Fitting**: Updated `extract_reasoning_step` and `ProgressBar` to strip parenthetical notes, normalize internal colons to ` - `, remove the fixed 45-character cap, and dynamically truncate spinner messages at word boundaries (accounting for wide CJK/emoji characters) so single-line redraws never wrap.
- **Package Metadata Cleanup**: Removed the redundant `package.homepage` field from `Cargo.toml`.

---

## v0.7.12

### Summary

> Upgrades document compression to preserve hierarchical outlines and top BM25-salient middle passages in one pass, refines word-wrapped terminal streaming and sentence-case thinking spinners, fixes `srz ask` local-file cache reuse, and hardens search, EPUB path, config, and self-upgrade boundaries alongside a broad codebase and documentation cleanup.

### Changes
- **Hierarchical Salience Compression**: Upgraded `compress_document_stratified` to retain full `#`, `##`, and `###` Markdown outlines (including `[MM:SS]` / `[HH:MM:SS]` YouTube chapters), lead/tail anchors, and top centroid BM25-salient middle paragraphs, while streamlining body segmentation and strict tokenizer-aware truncation (`TextChunker::truncate_to_budget`).
- **Terminal Wrapping, Streaming Fences & Thinking UI**: Added word-boundary terminal wrapping across plain, streamed, and Q&A output (`StreamMarkdownRenderer`), unified CommonMark backtick/tilde code-fence tracking, refined live thinking spinners to show sentence-case reasoning headlines without active elapsed-time churn, and lowercased news timeframe display labels (`today / past 24 hours`, `past week`, `past month`, `all time`).
- **Local-File Cache Reuse & Security Hardening**: Fixed `srz ask` to reuse canonical `file://` page caches populated by `srz <file>`; enforced SSRF validation on DuckDuckGo result URLs and HTTPS-only public-host redirect checks (`validate_upgrade_redirect_url`) in `srz upgrade`; normalized `/` and `\` percent-decoded EPUB ZIP paths; and unified FD-verified bounded file reading (`read_file_bytes_limited`) across config and document loaders.
- **Codebase Simplification & Documentation**: Consolidated duplicated helpers (HTML escaping, case-insensitive matching, `redb` cache cleanup, hardware host JSON, URL domain parsing, and shared storage test fixtures), pruned dead code and redundant tests, ordered the security audit ledger newest-first, disabled unused `book.toml` sidebar folds, and updated architecture and security docs.

---

## v0.7.11

### Summary

> Hardens installer, release, and CI/CD pipelines with pinned action SHAs and post-release verification, upgrades core dependencies, simplifies internal helpers, and consolidates the test suite.

### Changes
- **Dependency Upgrades & Semver Constraints**: Upgraded `redb` (`4.5.0` → `4.6.0`), `toml` (`1.1.8` → `1.2.1`), and `flate2` (`1.1.10` → `1.1.11`), and loosened `Cargo.toml` version constraints to compatible major/minor ranges (`1`, `0.30`, `0.29`, `0.12`).
- **Installer & Script Hardening**: Hardened `scripts/install.sh` (`set -eu`, strict semver validation, signal cleanup traps, atomic `mktemp` binary install) and `scripts/install.ps1` (scoped preference restoration, case-sensitive semver check, PowerShell 5.1/7 compatibility); improved `scripts/release.sh` (`--locked` tests, safe dry-run checks, exact changelog/tag validation) and `.githooks/pre-commit` for partially staged files.
- **CI, Release & Security Pipelines**: Pinned GitHub Actions to commit SHAs with least-privilege permissions, enforced `wildcards = "deny"` in `deny.toml` and packaging dry-runs in CI, and added post-release SLSA provenance and installer/self-upgrade verification.
- **Codebase Simplification & Test Consolidation**: Simplified and deduplicated internal helpers, tightened module visibility and re-exports, pruned dead code, consolidated unit and integration tests into owning `src/` modules and table-driven `tests/integration_tests.rs`, and updated architecture and guide docs.

---

## v0.7.10

### Summary

> Replaces `quick-xml` and `pulldown-cmark` with zero-dependency in-tree parsers, fixes generated shell completions, consolidates core and `redb` helpers, and completes Security Audit #10 hardening across SSRF validation, archive extraction, document loading, terminal streaming, and storage.

### Changes
- **Zero-Dependency XML & Markdown Parsers**: Replaced `quick-xml` and `pulldown-cmark` with lightweight in-tree streaming XML and CommonMark + GFM parsers shared across terminal and HTML5 reader rendering.
- **Shell Completions, Consolidation & Docs**: Fixed generated completions (`bash`, `zsh`, `fish`, `powershell`, `elvish`) to match active subcommands and flags (including `--show-thinking` / `--thinking`), consolidated core and `redb` helpers, pruned dead code, and refreshed documentation.
- **SSRF, Config & Storage Hardening**: Extended public-URL SSRF validation to remote PDFs, direct feeds, and Google News decoded/`batchexecute` URLs (blocking userinfo, IPv6 zone IDs, multicast, and special IPv6 ranges); rejected symlinked or >1 MiB `config.toml` files; bounded `redb` chat session IDs; and hardened CSV formula escaping.
- **Upgrade Archive & Document Loader Safety**: Hardened `.zip` and `.tar.gz` extraction in `srz upgrade` against decompression bombs, entry-size spoofing, non-regular entries, arithmetic overflows, and empty binaries; closed file-read TOCTOU races across PDF, EPUB, and local loaders; and capped extracted PDF text at 50 MiB.
- **Streaming Terminal Safety & Diagnostics**: Sanitized ANSI/control escapes across streaming Markdown, progress spinners, and LLM HTTP error messages; capped SSE reasoning and Markdown stream line buffers; and fixed a multi-byte UTF-8 boundary panic in error truncation.

---

## v0.7.9

### Summary

> Migrates storage to pure-Rust embedded `redb` v4, dramatically slashes binary dependencies (dropping DuckDB, indicatif, termimad, rustyline, zip, tar, tiktoken-rs, scraper, htmd, and clap_complete), hardens web scraping against SSRF, optimizes news relevance ranking, and refines terminal spinner reliability.

### Changes
- **Pure-Rust Storage Migration (`redb` v4)**: Replaced DuckDB with embedded pure-Rust `redb` v4 for caching, library management, and search history, significantly reducing compile times, memory footprint, and C++ toolchain dependencies.
- **Massive Dependency Pruning & Architecture Streamlining**: Dropped 10 heavy external dependencies (`duckdb`, `indicatif`, `termimad`, `rustyline`, `zip`, `tar`, `tiktoken-rs`, `scraper`, `htmd`, `clap_complete`) and trimmed `reqwest` compression features (`brotli`, `deflate`) in favor of lightweight in-tree implementations (native terminal UI, spinners, DEFLATE/ustar extractors, shell completions, and in-process token estimation).
- **Security Hardening (SSRF & Private Network Defense)**: Enforced strict IP validation on URL fetching and HTTP redirects in the scraper, blocking requests to loopback, link-local, carrier-grade NAT, and private network ranges.
- **News Ranking & Relevance Optimization**: Prioritized top-source relevance and recency over network completion speed, expanded candidate buffers, and automated stop-word cleaning for news digest synthesis.
- **Terminal UI & Reliability Fixes**: Resolved spinner state resets in non-TTY/CI environments, aligned reasoning step elapsed formatting with terminal logs, and pruned vestigial shims, hidden subcommands, and obsolete flags.

---

## v0.7.8

### Summary

> Delivers comprehensive architectural simplification and module consolidation, hardens security across ingestion and export vectors (Audit #9), adds self-healing corrupt DuckDB recovery with secondary indexing, refines real-time thinking UI presentation, and optimizes tokenization and terminal session management.

### Changes
- **Architecture Simplification & Codebase Consolidation (`src/`)**: Consolidated fragmented submodules into cohesive domain files (`sources::document`, `engine::budget`, `ui::terminal`, `config::cli`, `commands::dispatch_cli`), unified integration test fixtures in `srz::testing`, pruned unused dead code and obsolete re-exports, and slimmed `src/main.rs` down to a clean 36-line entry point while preserving full backward compatibility.
- **Thinking UI & Reasoning Refinement (`src/engine/sse.rs`, `src/engine/prompts.rs`, `src/engine/chunker.rs`)**: Formatted live thinking step headlines in clean sentence case with colon-aware capitalization, streamlined prompt escaping and XML boundary protection, and simplified hierarchical text chunking.
- **Security & Integrity Hardening (`src/sources/search.rs`, `src/commands/ask.rs`, `src/commands/library.rs`, `src/system/upgrade.rs`, `src/ui/tui.rs`)**: Validated Open Library `work_key` paths against traversal and SSRF, isolated cached file loading to `file` targets, neutralized spreadsheet formula injection (`format_csv_cell`) in SQL CSV exports, sanitized terminal history/chat timestamps, added automated rollback on binary upgrade failures, and introduced an RAII `TerminalSessionGuard` to guarantee raw terminal restoration on TUI exit or panic.
- **DuckDB Self-Healing Recovery & Indexing (`src/storage/db.rs`, `src/storage/cache.rs`)**: Added automated corrupt database file recovery with `.corrupt.bak` archiving, introduced secondary indexes on `library_terms(term)` and `history(cache_key)` for instant lookups, simplified library search filtering, and deduplicated table statistics queries while eliminating redundant mutex locks.
- **Tokenization, Hardware Profiling & Parsers (`src/system/text_util.rs`, `src/system/hardware.rs`, `src/sources/youtube.rs`, `src/commands/ask.rs`)**: Flattened Damerau-Levenshtein distance calculations to a single contiguous allocation, cached host hardware detection via `LazyLock`, added zero-copy ASCII tokenizers, simplified YouTube timedtext parsing, aligned BM25 candidate selection in `srz ask` with model-matched tokenizers (`TokenizerKind`), and bypassed redundant token counting on uncompressed documents.

---

## v0.7.7

### Summary

> Delivers massive end-to-end performance optimizations across all ingestion pipelines, replaces slow serialized Map-Reduce with instant CPU Stratified Salience Compression for guaranteed single-pass streaming, and parallelizes server capability probing with content ingestion.

### Changes
- **CPU Stratified Salience Compression (`src/engine/compressor.rs`, `src/engine/llm.rs`, `src/commands/ask.rs`)**: Replaced slow, serialized Map-Reduce and 5-round hierarchical tree reduction with instant single-pass streaming. Oversized documents, books, and news digests are compressed in <20ms on the CPU using centroid BM25 and structural heading/lead/tail preservation, guaranteeing 15–25s summaries with live terminal streaming while sharing BM25 ranking across `ask` and `summarize`.
- **Book Pipeline Acceleration (`src/commands/summarize.rs`, `src/sources/search.rs`)**: Overlapped candidate discovery with LLM server capability probing, short-circuited DuckDuckGo scraping on confident Wikipedia matches, pre-truncated reference lists, and expanded synopsis extraction to non-fiction books with Open Library description fallback.
- **Web & News Ingestion Optimizations (`src/sources/scraper.rs`, `src/sources/news.rs`)**: Pre-stripped HTML boilerplate tags before DOM parsing, enforced 5-second per-article scrape timeouts, and bypassed web scrapes when feed items provide rich content.
- **YouTube Caption Resolution (`src/sources/youtube.rs`)**: Prioritized fast `fmt=json3` timedtext streaming, short-circuited watch page fallbacks, and filtered automatic audio filler cues (`[Music]`, `[Applause]`).
- **PDF Reference Stripping & Caching (`src/sources/pdf.rs`, `src/commands/summarize.rs`)**: Stripped trailing bibliography sections and inline citations to reduce prompt tokens by 20–35%, and cached extracted PDF text in DuckDB to accelerate repeat operations.
- **Server Probing Concurrency (`src/main.rs`, `src/engine/llm.rs`)**: Parallelized `/props` and `/tokenize` probes via `tokio::join!`, overlapped probe latency with content ingestion, enabled HTTP compression, and deferred opportunistic cache pruning off the critical path.
- **Style-Aware Token Allocation (`src/engine/budget.rs`, `src/engine/llm.rs`)**: Scaled output token reservations by summary style preset, expanding single-pass threshold capacity by 26–41% to maximize uncompressed context headroom.

---

## v0.7.6

### Summary

> Preserves each model thinking step on its own line during analytical reasoning, adds a live progress spinner with real-time generation metrics during buffered inference, and enables instant sub-millisecond caching for live news briefings with a 2-hour TTL.

### Changes
- **Hierarchical Text Chunking & Context Invariant (`src/engine/chunker.rs`, `src/engine/llm.rs`, `src/sources/pdf.rs`)**: Replaced strict double-newline-only chunking with hierarchical multi-level decomposition (paragraphs $\to$ lines $\to$ sentences $\to$ words $\to$ character slices) to prevent context window overflow when ingesting monolithic documents, PDFs without blank lines, or single-newline transcripts. Added defensive emergency chunking fallback and bounded all prompt templates to `single_pass_threshold`.
- **Context Limit Error Diagnostics (`src/engine/llm.rs`)**: Added targeted HTTP 400 error detection and actionable remediation advice (`--context-window <N>`) when an external LLM server's physical context window is exceeded.
- **Streamlined Thinking & Generation UI (`src/engine/llm.rs`)**: Eliminated live telemetry clutter (live seconds, token counts, and token rates) from terminal spinners, keeping a clean steady spinner (`💭 Thinking: <Step>...` and `Generating summary with local LLM...`) that settles into the collapsible total duration dropdown (`💭 Thought for Xs ›`).
- **News Briefing Caching & Fast-Path (`src/main.rs`, `src/commands/summarize.rs`, `src/storage/cache.rs`)**: Added sub-millisecond cache hits for news queries within the 2-hour news TTL (`news_ttl_hours`), eliminating redundant LLM re-synthesis on repeated invocations while preserving `--no-cache` refresh support.

---

## v0.7.5

### Summary

> Unifies caching and persistence into a single DuckDB store (`srz.duckdb`), adds pure SQL windowed LRU pruning, shortens news caching to 2 hours, makes reader view file exports strictly opt-in, and adds intuitive cache clear aliases.

### Changes
- **Unified DuckDB Storage (`src/storage/`)**: Consolidated all caching into `srz.duckdb` and eliminated redundant cache tables in favor of indexed library lookups, removing cross-database locking overhead.
- **Pure SQL LRU Pruning (`src/storage/cache.rs`)**: Replaced in-memory sorting with windowed SQL eviction in DuckDB, reclaiming disk space atomically with zero memory allocations.
- **2-Hour News TTL (`src/sources/news.rs`, `src/config/file.rs`)**: Shortened news and feed caching to 2 hours (`news_ttl_hours`) to keep briefings fresh while preserving fast repeat lookups.
- **Opt-In View Exports (`src/main.rs`)**: Made standalone HTML and Markdown file generation in `views/` strictly opt-in via `--open` or `--output`, keeping disk storage clean.
- **Cache Clear Aliases (`src/config/cli.rs`, `src/storage/cache.rs`)**: Added `srz cache clear` (along with `purge` and `wipe`), invalidating cached summaries and server capabilities while keeping user reading history intact.

---

## v0.7.4

### Summary

> Introduces an Antigravity/Gemini-style compact thinking UI with live one-liner step summaries and collapsible dropdowns, native zero-dependency EPUB book extraction, sub-millisecond cache fast-paths and offline chat management, dynamic per-turn BM25 grounding in interactive Q&A, calibrated single-pass token chunking, and deterministic release CI builds.

### Changes
- **Compact Thinking UI (`src/engine/llm.rs`, `src/ui/render.rs`)**: Replaced multi-line raw thinking trace dumps with a live, real-time one-liner spinner summary (`💭 Thinking: <Step> (Xs)...`) and an Antigravity/Gemini-style collapsible dropdown indicator (`💭 Thought for Xs ›`), preserving the full chain-of-thought in HTML reader views and opt-in `--show-thinking` CLI streaming.
- **Native EPUB Ingestion (`src/sources/epub.rs`, `src/sources/document.rs`)**: Pure-Rust zero-dependency EPUB book extraction and chapter stitching in reading order using existing zip and XML dependencies.
- **Cache Fast-Paths & Offline Chat (`src/main.rs`, `src/commands/ask.rs`)**: Instantaneous sub-millisecond cache hit delivery for web, books, and local files before initializing network or LLM engines, complete reasoning trace preservation, and offline chat management (`--chats`, `--show-chat`, `--delete-chat`).
- **Dynamic BM25 Grounding & Index Filtering (`src/commands/ask.rs`, `src/storage/db.rs`)**: Re-ranks grounding context dynamically per turn in interactive Q&A, optimizes single-pass BM25 chunk scoring, and filters stop words and short tokens in the library search index to prevent table bloat.
- **Engine & Streaming Fixes (`src/engine/llm.rs`, `src/ui/printer.rs`)**: Calibrated single-pass tokenization ratios eliminating N+1 `/tokenize` loops, aligned tree reduction tokens with active profiles, and preserved line buffering in `StreamMarkdownRenderer` when color is disabled.
- **Security Hardening (`src/storage/db.rs`, `src/sources/youtube.rs`)**: Sanitized YAML frontmatter scalars and filename collisions in Markdown vault exports, validated SQL attachment identifiers, and hardened YouTube transcript parsing against malformed escapes.
- **Build & CI Pipeline (`.github/workflows/release.yml`)**: Streamlined release workflow using `rust-cache` for deterministic, reliable release artifact generation.

---

## v0.7.3

### Summary

> Delivers major performance, UX, and architectural upgrades: in-process hardware profiling with `sysinfo`, semantic HTML-to-Markdown scraping with `htmd`, crash-safe atomic file persistence, strict XDG data directory compliance, seamless in-TUI grounded chat (`a` in `srz browse`), user-facing DuckDB SQL analytics (`srz query`), multi-format library vault exports (`srz export`), unified URL context fetching, and RAG/cache optimizations.

### Changes
- **Hardware & Scraping Modernization (`src/system/`, `src/sources/`)**: Replaced subprocess inspection with pure-Rust `sysinfo` hardware profiling, and integrated `htmd` for semantic Markdown scraping preserving headings, tables, and code fences.
- **Storage & XDG Architecture (`src/system/fs_util.rs`, `src/storage/db.rs`)**: Migrated user database and chats to `XDG_DATA_HOME` (`~/.local/share/srz`) with automatic migration from legacy cache paths, and hardened writes with atomic tempfiles and `0600` permissions.
- **Interactive Tools & Analytics (`src/commands/`, `src/ui/tui.rs`)**: Added `srz query` for analytical SQL queries, `srz export` for Obsidian/Logseq Markdown vaults, JSON, CSV, and Parquet, and the `a` keybinding in `srz browse` for instant grounded chat.
- **Unified Ingestion (`src/commands/`)**: Unified URL fetching so `srz ask <url>` natively supports YouTube video transcripts and remote PDFs alongside web articles.
- **RAG & Cache Optimizations (`src/engine/chunker.rs`, `src/storage/cache.rs`, `src/ui/render.rs`)**: Eliminated redundant BPE passes during context selection (cutting tokenization passes by ~67%), bypassed startup DDL for existing caches, batched LRU evictions in a single transaction, and pre-allocated HTML card buffers.
- **Correctness & Safety (`src/commands/library.rs`, `src/config/cli.rs`, `src/main.rs`)**: Sanitized terminal tables and guarded against multi-byte UTF-8 slice panics in `handle_query`, registered missing typo suggestions for `query`/`export`, and removed unreachable CLI match arms.

---

## v0.7.2

### Summary

> Introduces intelligent local model diagnostics and CLI typo suggestions, week-by-default news search recency with empty-feed guidance, comprehensive Security Audit #5 hardening, simplified Llama GUI model recommendations, and dynamic token budgeting up to 128k context.

### Changes
- **News Recency Defaults & Guidance (`srz news`)**: Defaults news search recency to `week` (past 7 days) across CLI options and natural queries to prevent empty feeds on niche topics, and adds actionable diagnostic tips suggesting `-t month` or `-t all` when feeds return no results.
- **Local Model Diagnostics & Command Typo Guidance (`src/engine/llm.rs`, `src/config/cli.rs`)**: Replaces raw JSON dumps with clear 'Local model not detected' diagnostics on model mismatch, suggests closest available models from the backend via string similarity, and offers command typo suggestions (e.g. `srz doctur` -> `doctor`).
- **Security Audit #5 Hardening (Findings 26–31)**: Enforces input bounds across JSON responses, syndication feeds, and config files; neutralizes dangerous URI schemes in markdown; sanitizes control codes in terminal outputs; and adds symlink guards to database initialization.
- **Static Analysis & Session ID Disambiguation (`src/commands/ask.rs`)**: Disambiguated chat session IDs to clear CodeQL `rust/cleartext-logging` false positives.
- **Dual Model Naming Strategy (`srz recommend`, `src/config/cli.rs`)**: Retains full verbose model IDs (`ggml-org/gemma-4-E4B-it-GGUF:Q8_0`) for CLI defaults, configuration templates, and backend API requests while providing concise Llama GUI model cards (`gemma-4` with `E4B` / `26B-A4B` badges and `Q8_0` quant) in `srz recommend` and diagnostic tips.
- **Dynamic Token Budget Precision (`format_untrusted_section`)**: Honors dynamic token budgets (e.g., 28k–56k on 32k–64k servers) up to 128k context rather than clamping to legacy 16,000 token limits.
- **Storage & Ingestion Deduplication (`src/storage/`, `src/system/`, `src/sources/`)**: Centralized URL helpers, unified DuckDB query constants (`select_library_base_sql`), consolidated hardened DuckDB connection opening (`open_hardened_duckdb_file`), optimized feed parsing, removed vestigial `no_search` cache parameters, and unified HTML and plain-text fallback parsing into `DocumentLoader::normalize_or_plain_text`.
- **Allocation & Streaming Optimizations (`src/ui/`, `src/engine/`, `src/commands/`)**: Implemented zero-allocation terminal text sanitization with `Cow<'_, str>` for streaming SSE tokens, eliminated double allocations in `SseStreamState::new`, removed repeated ASCII lowercasing in error diagnostics, and cached per-turn token counts in interactive multi-turn chat sessions to eliminate $O(N^2)$ recalculation overhead.

---

## v0.7.1

### Summary

> Fixes cross-platform compiler and Clippy warnings on Linux and Windows targets, and removes the `rust-version` constraint to allow Cargo to freely resolve the latest dependencies.

### Changes
- **Cross-Platform Compatibility & Clippy Fixes**: Resolved target-specific unused import warnings under `-D warnings` on Linux (`std::process::Command` in `hardware.rs`) and Windows (`super::*` in `fs_util.rs`), expanding cross-platform unit test coverage.
- **Dependency Resolution**: Removed the explicit `rust-version` constraint from `Cargo.toml` to allow Cargo's 2024 resolver to freely select the latest SemVer-compatible releases (including `uuid` v1.29.0) without holding packages back or emitting MSRV warnings.

---

## v0.7.0

### Summary

> Introduces intelligent hardware-based model recommendations, server capability discovery with dynamic token budgeting, direct syndication feed ingestion in `srz news`, and normalized DuckDB storage.

### Changes
- **Hardware Advisor & Tailored Setup (`srz recommend`)**: Inspects host RAM tier to recommend optimal Gemma 4 Q8_0 models, launch commands, and context windows (with `--json` support); `srz config init` now auto-populates hardware-tailored defaults and provides connection error guidance.
- **Dynamic Token Budgeting (`DynamicBudget`)**: Automatically detects server context window (`n_ctx`) and slot capacity to mathematically size prompt budgets, chunk overlap, and completion headroom without manual tuning or OOMs.
- **Server-Native Tokenization (`POST /tokenize`)**: Queries native `/tokenize` endpoints in `llama.cpp`, `Ollama`, and `vLLM` for exact token counting across code and multilingual text, cached in DuckDB for instant startup.
- **Syndication Feed Ingestion (`srz news`)**: Supports direct RSS, Atom, and JSON feed URLs with feed auto-detection, concurrent article scraping, and offline caching.
- **Storage & Engine Performance**: Unified DuckDB SQL LRU cache eviction, eliminated dual-writes, and added `--context-window`, `--max-tokens`, and `--concurrency` flags for fine-grained runtime control.

---

## v0.6.2

### Summary

> Expands project documentation with the official mdBook static website, brand logo assets, and architectural and learning guides.

### Changes
- **Documentation Website**: Launched official mdBook documentation site at `https://newguy012.github.io/srz/` with complete CLI guides and tutorials.
- **Book Refresh & Logo**: Synchronized all `book/src` documentation with current CLI features, updated configuration schemas, and added the official logo banner to the landing page.
- **Rust Guide & Security Audit**: Added `RUST_LEARNING_GUIDE.md` systems architecture case study and `SECURITY_AUDIT.md`.
- **README & Overview References**: Integrated doc site links across `README.md` and `docs/OVERVIEW.md`.

---

## v0.6.1

### Summary

> Updates core dependencies to their latest major releases (`feed-rs` v3, `dom_smoothie` v0.19, `tiktoken-rs` v0.12, `rustyline` v19, `quick-xml` v0.42), modernizes CI crates.io release workflows, and improves development tooling.

### Changes
- **Dependency Upgrades**: Upgraded parsing and ingestion libraries (`feed-rs` 3, `dom_smoothie` 0.19, `tiktoken-rs` 0.12, `rustyline` 19, `quick-xml` 0.42, and `html-escape` 0.3) for improved feed compatibility, token budgeting, and terminal prompt ergonomics.
- **CI / Crates.io Release Hardening**: Modernized Cargo token configuration to `CARGO_REGISTRY_TOKEN` and added idempotent crates.io publishing to ensure reliable automated releases and retry resilience.
- **Release Automation**: Updated `./scripts/release.sh` to default to patch version increments (`0.6.0` -> `0.6.1`).
- **Developer Experience**: Added standard Git pre-commit hooks and format-on-save configuration enforcing `cargo fmt` across all staged Rust sources.

---

## v0.6.0

### Summary

> Upgrades core content ingestion with industry-standard Rust parsers (`feed-rs`, `dom_smoothie`, `tiktoken-rs`, `pulldown-cmark`, `quick-xml`, `rustyline`) and streamlines runtime pipelines for faster, zero-allocation processing and single-pass cache management.

### Changes
- **Universal News & Syndication Feeds (`srz news`)**: Integrated `feed-rs` for robust parsing of RSS 0.9/1.0/2.0, Atom, and JSON feeds alongside automated Google News query resolution and URL un-obfuscation.
- **Readability Web Extraction**: Integrated Mozilla Readability DOM density scoring via `dom_smoothie`, cleanly stripping ads, navigation bars, cookie prompts, and sidebars before LLM synthesis.
- **BPE Token Budgeting & Fast Chunking**: Adopted OpenAI `cl100k_base` BPE token counting via `tiktoken-rs` with unified paragraph chunking and an $O(1)$ fast-path that avoids redundant tokenization for short documents.
- **Interactive Chat Line Editing (`srz ask -i`)**: Upgraded the interactive Q&A REPL with `rustyline` for in-line arrow-key editing, command history, Ctrl+C/Ctrl+D handling, and exact session ID display for easy resumption.
- **GitHub Flavored Markdown & Web Views**: Switched Markdown-to-HTML rendering to `pulldown-cmark` for standards-compliant tables, task lists, and strikethrough, opened cross-platform via `open::that_detached`.
- **Streaming YouTube Captions**: Replaced manual caption tag matching with `quick-xml` streaming event parsing and multi-client Innertube player fallbacks.
- **Optimized Cache Pruning**: Refactored cache retention to collect surviving file metadata in a single pass, running LRU size evictions completely in memory without redundant disk re-scans.
- **Zero-Allocation Text & Query Processing**: Replaced ad-hoc string parsing with zero-allocation ASCII case-insensitive matching in CLI routing, term search, and HTML entity decoding (`html-escape`).

---

## v0.5.0

### Summary

> Expands DuckDB utilization across the engine with offline BM25 library search, reading habit and model telemetry in `srz stats`, persistent multi-turn chat sessions with resumption for `srz ask`, consolidated DuckDB caching, and CI/workflow modernization.

### Changes
- **BM25 Full-Text Search (`srz find`)**: Implemented an offline inverted term index table (`library_terms`) in DuckDB with $2.5\times$ title boosting, term frequency saturation ($k_1=1.2, b=0.75$), and Robertson-Sparck Jones IDF calculation for relevance-ranked search results and snippet extraction.
- **Habit & Model Telemetry (`srz stats`)**: Added analytics for active reading days, reading streaks, estimated reading time saved (225 wpm baseline), top source domains, and model P50/P95 token throughput percentiles using pure DuckDB SQL.
- **Persistent Multi-Turn Chat Sessions (`srz ask`)**: Added chat session storage in DuckDB (`chat_sessions`, `chat_messages`) supporting `--chats` (list sessions), `--resume <ID>` (continue conversation), `--show-chat <ID>` (transcript review), and `--delete-chat <ID>`.
- **DuckDB Cache Consolidation & Millisecond TTL Pruning**: Consolidated ephemeral disk caches (pages, search metadata, summaries) into embedded `cache.duckdb` with atomic transactions, millisecond-accurate TTL pruning via `epoch_ms(cached_at)`, and transparent JSON fallback.
- **Search & Render Performance**: Optimized `LibraryItem::matches_query` with early metadata short-circuiting, implemented zero-copy `Cow::Borrowed` multi-byte HTML escaping (`escape_html_cow`), and unified canonical target metadata formatting.
- **Prompt Framing & Delimiter Consolidation**: Replaced fragmented manual tag escaping with a centralized `format_untrusted_section` helper across all LLM pipelines.
- **Centralized Text Utilities (`system::text_util`)**: Unified HTML entity decoding and ASCII case-insensitive search into `src/system/text_util.rs`.
- **CLI Flag & Subcommand Simplification**: Streamlined CLI interface by hiding redundant subcommands (`web`, `book`, `file`) from `--help` in favor of primary root arguments (`srz <TARGET>`), and removed legacy flags.
- **CI & Workflow Modernization**: Upgraded GitHub Actions workflows to Node 24 (`actions/checkout@v5`, `mozilla-actions/sccache-action@v0.0.11`), fixed `rust-cache` action inputs, pinned stable `ubuntu-24.04` runners, and fixed cache TTL test flakiness on Windows runners.
- **License & Dependency Audits (`deny.toml`)**: Configured `cargo-deny` with allowed licenses (MPL-2.0, CDLA-Permissive-2.0) and dependency multi-version allowances.

---

## v0.4.0

### Summary

> Introduces automated cache retention policies and LRU pruning, expands news aggregation with dedicated RSS parsing, upgrades YouTube ingestion via Innertube API, and completes comprehensive security and performance hardening across all subsystems.

### Changes
- **Cache Retention & Storage Management**: Added configurable TTL expiration (`pages_ttl_days`, `search_ttl_days`, `max_size_mb`), opportunistic auto-pruning, and the `srz cache prune` subcommand with `--older-than` and `--max-size` flags while keeping DuckDB library records safe.
- **Cryptographic Cache Hashing**: Upgraded cache key hashing across all namespaces to 256-bit SHA-256 for persistent, collision-free, toolchain-independent indexing.
- **Live News Ingestion**: Implemented a streaming XML RSS parser resolving HTML5 void-element stripping and expanded default aggregation to 5 articles.
- **YouTube Transcripts & SSRF Defense**: Integrated YouTube's Innertube Player API supporting format 3 (`srv3`) XML/JSON3 captions, enforced strict YouTube host authority validation, and pinned caption downloads to HTTPS `api/timedtext`.
- **Prompt Injection Defense**: Hardened closing tag delimiter escaping (`escape_closing_tag`) against case and whitespace variations, sanitized prompt metadata headers, and encapsulated map-reduce synthesis chunks.
- **Terminal Display & BiDi Sanitization**: Enhanced terminal sanitization to strip 8-bit C1 controls, string-type sequences (OSC, DCS, SOS, PM, APC), and Unicode Bidirectional (BiDi) override controls across all direct output paths.
- **Resource Limits & Security Hardening**: Enforced 1 MB SSE line buffers and 10 MB content buffers, added HTTP client timeouts, rejected filesystem symlinks in `fs_util`, and enforced semver validation in installer scripts.
- **Performance & Architectural Refinements**: Eliminated duplicate search RAM in `srz browse`, introduced `Database::with_transaction` for ACID safety, and reorganized repository root into `assets/`, `docs/`, and `scripts/`.

---

## v0.3.0

### Summary

> Introduces an interactive terminal library explorer (`srz browse`), grounded document Q&A (`srz ask`), YouTube caption ingestion, native PDF extraction, and completes Phase 3 security hardening.

### Changes
- **Interactive TUI Explorer**: Added `srz browse`, a full-screen terminal interface powered by `ratatui` with live search filtering, library inspection, and reader view.
- **Grounded Q&A**: Added `srz ask` for targeted single-turn queries and multi-turn chat grounded in summarized document context.
- **YouTube Ingestion**: Added support for summarizing YouTube video URLs with automatic timed-text closed-caption extraction.
- **Native PDF Extraction**: Implemented pure-Rust in-memory PDF extraction without external dependencies.
- **Terminal Markdown & Paging**: Added syntax highlighting and rich markdown formatting in terminal output with automatic `less` pager integration.
- **Security Hardening**: Restored 100% safe Rust, added prompt delimiter framing for untrusted text, sanitized ANSI/OSC terminal escapes, and enforced bounded HTTP stream readers.
- **Architecture & Performance**: Modularized codebase into dedicated domain directories (`commands`, `sources`, `storage`, `ui`), introduced shared HTTP connection pooling, and optimized streaming markdown rendering.

---

## v0.2.0

### Summary

> Adds an in-place self-updater (`srz upgrade`), automated Homebrew tap integration, and cross-platform support for Windows PowerShell.

### Changes
- **Self-Update Utility**: Added `srz upgrade` for in-place binary upgrades with automatic GitHub Release checks, SHA-256 verification, and atomic replacement.
- **Install Origin Detection**: Added environment detection to determine if `srz` was installed via Homebrew, Linuxbrew, or direct binary download.
- **Windows Support**: Added `x86_64-pc-windows-msvc` target builds and a one-line PowerShell installer (`install.ps1`).
- **Automation & Pipelines**: Added automated formula bumping for `NewGuy012/homebrew-tap` and dynamic release version resolution.
- **Network Resilience**: Added automatic HTTP redirect handling for release binary downloads.

---

## v0.1.0

### Summary

> Initial public release of `srz`: a modular CLI to summarize webpages, documents, books, and live news using local LLMs.

### Changes
- **Multi-Source Summarization**: Added support for summarizing URLs, local text files, and piped standard input (`srz file.txt`, `cat doc.txt | srz -`).
- **Live News Search**: Added `srz news` to query and summarize real-time articles via Google News RSS.
- **Book Metadata Resolution**: Added automatic metadata enrichment via Open Library and Wikipedia OpenSearch.
- **Streaming Telemetry**: Implemented Server-Sent Events (SSE) streaming with live token throughput tracking and thinking counters.
- **Embedded Database**: Integrated DuckDB for local reading history, token consumption metrics, and full-text library search.
- **Summary Styles**: Added presets for `concise`, `detailed`, `tldr`, `critique`, `eli5`, and `flashcards`.
- **Export & Viewing**: Added automatic styled HTML/Markdown view generation and standalone library dashboard (`srz index`).
- **Configuration & Tooling**: Added profile configuration (`~/.config/srz/config.toml`), shell completion generation (`srz completions`), and JSON output mode (`--json`).
