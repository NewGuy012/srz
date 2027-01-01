<p align="center">
  <img src="assets/logo.svg" alt="srz — Rust CLI for summarizing webpages, documents, books, and streams" width="760">
</p>

<p align="center">
  <a href="https://newguy012.github.io/srz/"><img src="https://img.shields.io/badge/Docs-Read_the_Book-2563eb?style=for-the-badge&logo=mdbook&logoColor=white" alt="Docs: Read the Book"></a>
  <a href="https://crates.io/crates/srz"><img src="https://img.shields.io/crates/v/srz?style=for-the-badge&logo=rust&logoColor=white&label=Crates.io&color=f74c00" alt="Crates.io"></a>
  <a href="https://github.com/NewGuy012/srz/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/NewGuy012/srz/ci.yml?branch=master&style=for-the-badge&logo=githubactions&logoColor=white&label=CI" alt="CI Status"></a>
  <a href="https://github.com/NewGuy012/srz/blob/master/LICENSE"><img src="https://img.shields.io/github/license/NewGuy012/srz?style=for-the-badge&logo=opensourceinitiative&logoColor=white&color=475569" alt="License: BSD-3-Clause"></a>
</p>

<p align="center">
  <a href="https://github.com/NewGuy012/srz/blob/master/Cargo.toml"><img src="https://img.shields.io/badge/Rust-%3E%3D1.91-dea584?style=flat&logo=rust&logoColor=white" alt="Rust >=1.91"></a>
  <a href="https://github.com/NewGuy012/srz/blob/master/src/lib.rs"><img src="https://img.shields.io/badge/Unsafe-forbidden-3178c6?style=flat" alt="Unsafe: forbidden"></a>
</p>

# `srz`

A fast, local-first Rust CLI that summarizes webpages, YouTube videos, documents, books, news feeds, and piped text—and lets you ask grounded follow-up questions—using any OpenAI-compatible LLM server.

```mermaid
%%{init: {"flowchart": {"htmlLabels": true, "minNodeWidth": 210, "minNodeHeight": 54, "wrappingWidth": 400}}}%%
flowchart LR
    subgraph Sources["     Input Sources"]
        S1["🌐 Web & YouTube URLs"]
        S2["📄 PDFs & Documents"]
        S3["📚 Book Synopses"]
        S4["📰 Live News Feeds"]
    end

    subgraph Core["    srz Core (100% Private)"]
        C["⚡ Ingest & Chunking Pipeline<br/>🔒 100% Local LLM Inference<br/>📝 Summary Presets & Synthesis"]
    end

    subgraph Highlights["     Key Highlights"]
        H1["⚡ Rich Terminal Paging"]
        H2["💬 Grounded Q&A Chat"]
        H3["🖥️ TUI Dashboard View"]
        H4["📖 Clean Reader Views"]
    end

    S1 --> C
    S2 --> C
    S3 --> C
    S4 --> C

    C --> H1
    C --> H2
    C --> H3
    C --> H4
```

## ✨ Highlights

- 🔒 **Local & private**: Runs on your device with zero telemetry and no required API keys.
- 🌐 **Many sources**: Web, YouTube, PDF, EPUB, Office, text, books, feeds, and `stdin`.
- 💬 **Grounded Q&A**: Chat over files, URLs, or saved summaries with `[#ID]` citations.
- 🎯 **Flexible output**: Built-in and custom styles, plus `--focus` and `--lang`.
- ⚡ **Automatic context sizing**: Detects `n_ctx` and trims long inputs to fit.
- 🖥️ **Searchable library**: Browse, search, filter, and export to Markdown, JSON, or CSV.

<p align="center">
  <img src="assets/usage-cli.png" alt="Summarizing a PDF and asking a follow-up question with srz" width="760">
</p>

<p align="center">
  <img src="assets/usage-browse.png" alt="Interactive srz browse terminal dashboard" width="760">
</p>

## 📦 Install

**macOS & Linux**:

```bash
curl -LsSf https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.sh | sh
```

**Windows**:

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.ps1 | iex"
```

**Homebrew** (macOS & Linux):

```bash
brew install NewGuy012/tap/srz
```

**From source** (Rust `>=1.91`):

```bash
cargo install --path .
```

## 🍎 macOS Menu Bar App

Prefer a quick desktop interface? Install the lightweight native macOS menu bar app (`srz.app`), inspired by [Llama-macOS](https://github.com/ggml-org/Llama-macOS).

<p align="center">
  <img src="assets/macos-menubar.png" alt="srz macOS menu bar app showing quick input, recent history, live Markdown summary, and follow-up Q&A" width="760">
</p>

- ⚡ **Always one shortcut away**: Press `⌥⌘S` anywhere to summarize links, PDFs, clipboard text, books, or news.
- 💬 **Live summaries & follow-ups**: Watch formatted summaries stream in, ask follow-up questions, or expand into a full Reader window.
- 📚 **Built-in history & model switching**: Search past summaries and switch local models right from your menu bar.

**Download** (Apple Silicon, macOS 14+):

Download [`srz-aarch64-apple-darwin.dmg`](https://github.com/NewGuy012/srz/releases/latest/download/srz-aarch64-apple-darwin.dmg) (or pick a versioned `.dmg` and `.sha256` from [GitHub Releases](https://github.com/NewGuy012/srz/releases/latest)), open it, and drag `srz.app` into **Applications**.

> [!NOTE]
> `srz.app` is currently ad-hoc signed. If macOS blocks the first launch, allow it under **System Settings → Privacy & Security → Open Anyway**, or run `xattr -dr com.apple.quarantine /Applications/srz.app`.

**Or build from source** (macOS 14+ with Xcode):

```bash
./scripts/build-macos-app.sh --install --open
```

## ⚙️ Configure an LLM Backend

`srz` works with any OpenAI-compatible API. Local models are recommended for privacy, offline use, and zero cost.

- **macOS / Windows**: Install [Llama-macOS](https://github.com/ggml-org/Llama-macOS) or [Llama-Windows](https://github.com/ggml-org/Llama-Windows) and load any model. `srz` connects to `http://localhost:9931/v1` by default.
- **Linux**: Run `llama-server` from [llama.cpp](https://github.com/ggml-org/llama.cpp).
- **Other backends**: Ollama, LM Studio, vLLM, or cloud APIs (OpenAI, Anthropic, Google Gemini, Groq, etc.).
- **Recommended models**: See the [Hardware Tier Reference Matrix](https://newguy012.github.io/srz/#hardware-tier-reference-matrix) for up-to-date `llama.cpp` (`ggml-org`) picks by RAM tier.

> [!NOTE]
> When `model` is omitted, `srz` auto-detects the active model from `/v1/models` (or prompts if multiple are available) and leaves sampling defaults such as `temperature` to your server.

### 🛠️ Hardware-Tailored Config

Generate `~/.config/srz/config.toml` sized to your machine's RAM and CPU:

```bash
srz config init
```

See the [Configuration reference](https://newguy012.github.io/srz/reference.html#configuration) for `config.toml` options, named `--profile` presets, and environment variables (`OPENAI_BASE_URL`, `OPENAI_MODEL`, `OPENAI_API_KEY`).

## 🚀 Usage

| Media type | Command | Supported inputs |
| :--- | :--- | :--- |
| 🌐 **Web & Video** | `srz web <url>` | Webpages, YouTube transcripts, remote PDFs |
| 📄 **Documents** | `srz document <path>` | PDF, EPUB, `.docx`, `.pptx`, HTML, Markdown, JSON, plain text |
| 📚 **Books** | `srz book <title>` | Synopses & metadata (optional `--author`) |
| 📰 **News & Feeds** | `srz news <target>` | Search topics, RSS/Atom/JSON feeds, `@bundle` presets, `--opml` |
| ⌨️ **Text Streams** | `srz stdin` | Piped text, logs, or diffs |

### 📝 Summarize

```bash
srz web "https://youtu.be/5C_HPTJg5ek"
srz document assets/document.pdf
srz book "The Rust Programming Language"
srz news "Rust language updates"
git diff | srz stdin
```

> [!NOTE]
> Customize any summary with `--style` (`concise`, `bullets`, `detailed`), `--focus`, `--lang`, or `--tag`.

### 💬 Ask & Chat

```bash
srz ask "What are the key takeaways?"  # Latest summary (or --web, --document, --book, --tag)
srz ask -i                             # Interactive chat
```

### 📚 Library & Utilities

```bash
srz browse                             # Interactive TUI dashboard
srz find "rust"                        # Search saved summaries (also: history, show, stats)
srz export -o notes/                   # Export to Markdown, JSON, or CSV (--format)
srz doctor                             # Check setup (also: recommend, cache clean)
```

Run `srz --help` for all commands and flags.

## 📖 Documentation

Full guides, configuration details, architecture notes, and command references are available at [**newguy012.github.io/srz**](https://newguy012.github.io/srz/).
