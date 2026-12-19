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
- 🌐 **Many sources**: Handles webpages, YouTube transcripts, PDF, EPUB, `.docx`, `.pptx`, HTML/Markdown/JSON/text files, books, RSS/Atom/OPML feeds, and `stdin`.
- 💬 **Grounded Q&A**: Chat over a document, URL, topic bundle, or up to 10 tagged saved summaries with `[#ID]` citations.
- 🎯 **Flexible output**: Built-in styles (`concise`, `bullets`, `detailed`), custom `[styles.*]` presets, `--focus`, and `--lang`.
- ⚡ **Automatic context sizing**: Probes the server's `n_ctx` and trims long inputs to key sections so requests fit in memory.
- 🖥️ **Searchable library**: Browse, filter (`f`), search, read, and export past summaries to Markdown or JSON.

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

## ⚙️ Configure an LLM Backend

`srz` works with any OpenAI-compatible API. Local models are recommended for privacy, offline use, and zero cost.

- **macOS / Windows**: Install [Llama-macOS](https://github.com/ggml-org/Llama-macOS) or [Llama-Windows](https://github.com/ggml-org/Llama-Windows) and load any model. `srz` connects to `http://localhost:9931/v1` by default.
- **Linux**: Run `llama-server` from [llama.cpp](https://github.com/ggml-org/llama.cpp).
- **Other backends**: Ollama, LM Studio, vLLM, or cloud APIs (OpenAI, Anthropic, Google Gemini, Groq, etc.).

When `model` is omitted, `srz` auto-detects the active model from `/v1/models` (or prompts if multiple are available) and leaves sampling defaults such as `temperature` to your server.

### 🛠️ Hardware-Tailored Config

Generate `~/.config/srz/config.toml` based on your machine's RAM and CPU:

```bash
srz config init
```

```toml
base_url = "http://localhost:9931/v1"
# model = "<model-id>"  # Auto-detected from /v1/models when omitted
context_window = 32768

# Optional cloud profile:
# [profiles.cloud]
# base_url = "https://api.openai.com/v1"
# model = "<model-id>"
# api_key = "sk-..."    # Prefer OPENAI_API_KEY env var or 0600 permissions
```

Switch profiles per command with `--profile` (for example, `srz book "The Rust Programming Language" --profile cloud`), or configure a cloud provider directly with environment variables:

```bash
export OPENAI_BASE_URL="https://api.openai.com/v1" OPENAI_MODEL="gpt-4o-mini" OPENAI_API_KEY="sk-..."
```

## 🚀 Usage

### 📝 Summarize

```bash
srz web "https://en.wikipedia.org/wiki/Rust_(programming_language)" --tag rust
srz web "https://youtu.be/5C_HPTJg5ek"                  # YouTube transcript
srz document assets/document.pdf                        # PDF, EPUB, DOCX, PPTX, HTML, MD, JSON, TXT
srz book "The Rust Programming Language"                # Book synopsis & metadata
srz news "Rust language updates"                        # Live news digest
srz news @morning                                       # Named [feeds.morning] bundle
srz news --opml subscriptions.opml                      # Digest from an OPML export
git diff | srz stdin --focus "security risks" --lang English
```

### 💬 Ask & Chat

```bash
srz ask "What are the main findings?"                      # Ask the latest summary
srz ask --document assets/document.pdf "Summary"           # Ask a local document
srz ask --web "https://youtu.be/5C_HPTJg5ek" "Key points?" # Ask a web URL, YouTube video, or PDF
srz ask --tag rust --sources 5 "Compare memory models"     # Cross-document Q&A over saved summaries
srz ask -i                                                 # Interactive chat
```

### 📚 Library & Export

```bash
srz browse                                      # Terminal dashboard ('a' chat, 'f' cycle type filter)
srz find "keyword" --tag rust                   # Search summaries (query optional with --tag)
srz history --tag rust                          # Recent reads filtered by tag
srz show 42                                     # Show a saved summary by ID
srz stats                                       # Library and LLM telemetry
srz export --format markdown -o ~/Notes/Vault/  # Export for Obsidian / Logseq
srz export --format json -o library.json        # Export as JSON
```

### 🩺 Diagnostics & Cache

```bash
srz recommend    # Suggest context window and launch flags for your hardware
srz doctor       # Check backend connectivity
srz cache clean  # Clear cached files
```

Run `srz --help` for all commands and flags.

## 📖 Documentation

Full guides, configuration details, architecture notes, and command references are available at [**newguy012.github.io/srz**](https://newguy012.github.io/srz/).
