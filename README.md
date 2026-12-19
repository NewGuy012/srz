<p align="center">
  <img src="assets/logo.svg" alt="srz - Rust CLI for Summarizing Webpages, Books, and Streams" width="760">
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
  <a href="https://crates.io/crates/redb"><img src="https://img.shields.io/badge/redb-%3E%3D5.0-38bdf8?style=flat" alt="redb >=5.0"></a>
  <a href="#configuring-your-llm-backend"><img src="https://img.shields.io/badge/LLM-Local--First-0f766e?style=flat" alt="LLM: Local-First"></a>
  <a href="#usage"><img src="https://img.shields.io/badge/Formats-.pdf%20%C2%B7%20.epub%20%C2%B7%20.docx%20%C2%B7%20.pptx%20%C2%B7%20.md-7c3aed?style=flat" alt="Formats: .pdf, .epub, .docx, .pptx, .md"></a>
  <a href="#installation"><img src="https://img.shields.io/badge/OS-macOS%20%C2%B7%20Linux%20%C2%B7%20Win-ea580c?style=flat" alt="OS: macOS, Linux, Windows"></a>
</p>

# `srz` (Summarize)

`srz` (Summarize) is a high-performance, modular Rust CLI tool for extracting and synthesizing structured summaries using local OpenAI-compliant LLMs (such as **llama.cpp**, **Ollama**, **LM Studio**, or **vLLM**) from:

- 🌐 **Webpages & articles**
- 📚 **Books**
- 📰 **Live news digests & universal RSS/Atom feeds**
- 📺 **YouTube video transcripts**
- 📄 **PDF documents, EPUB ebooks, Word (`.docx`), PowerPoint (`.pptx`), & local files**
- ⌨️ **Unix stdin streams**

<p align="center">
  <img src="assets/usage-cli.png" alt="Sample terminal session summarizing assets/document.pdf and asking a follow-up question with srz" width="760">
</p>

<p align="center">
  <img src="assets/usage-browse.png" alt="Interactive srz browse terminal dashboard displaying saved summaries, telemetry, and preview" width="760">
</p>

## Highlights

> 💡 **What makes `srz` different?** Unlike cloud-dependent AI tools that require subscriptions and upload private reading data, `srz` runs 100% locally with zero telemetry—pairing instant streaming synthesis and unified multi-format ingestion with embedded offline search and storage.

```mermaid
%%{init: {"flowchart": {"minNodeWidth": 210, "minNodeHeight": 54}}}%%
flowchart LR
    subgraph Sources["     Input Sources"]
        S1["🌐 Web & YouTube URLs"]
        S2["📄 PDFs & Documents"]
        S3["📚 Book Synopses"]
        S4["📰 Live News Feeds"]
    end

    subgraph Core["    srz Core (100% Private)"]
        C["⚡ Ingest & Chunking Pipeline\n🔒 100% Local LLM Inference\n📝 Summary Presets & Synthesis"]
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

- 🔒 **100% Local & Private**: Runs on your device with zero fees and no API keys.
- 🎯 **Custom Styles, Focus & Translation**: Built-in presets (`concise`, `bullets`, `detailed`), user-defined `[styles.*]`, `--focus`, and `--lang`.
- ⚡ **Zero-Worry Dynamic Sizing**: Automatically probes server context (`n_ctx`) to size inputs with CPU heading-skeleton + BM25 salience compression and eliminate OOM crashes.
- 💬 **Single & Multi-Document Grounded Q&A**: Chat across a document, topic bundle, or up to 10 tagged library summaries with `[#ID]` citations.
- 🖥️ **Terminal Dashboard**: Browse, filter by tag/source (`f`), search, and read past summaries.


## Prerequisites: LLM Backend Server

`srz` requires an OpenAI API-compliant LLM server. While cloud provider APIs (OpenAI, Anthropic, Google, Groq, etc.) are supported, running a **local LLM is strongly preferred** for complete privacy, zero subscription fees, and offline capability:

- **macOS**: [Llama-macOS](https://github.com/ggml-org/Llama-macOS) (recommended local default; connects out-of-the-box on port `9931`).
- **Windows**: [Llama-Windows](https://github.com/ggml-org/Llama-Windows) (recommended local default; connects out-of-the-box on port `9931`).
- **Linux**: [llama.cpp](https://github.com/ggml-org/llama.cpp) (recommended local default; run `llama-server`).
- **Other Backends**: Compatible with Ollama, LM Studio, vLLM, or cloud providers (OpenAI, Anthropic, Google Gemini, Groq, etc.).

See [Configuring Your LLM Backend](#configuring-your-llm-backend) below for step-by-step setup instructions and profile templates.


## Installation

### Quick Install

**macOS & Linux**:

```bash
curl -LsSf https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.sh | sh
```

**Windows**:

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.ps1 | iex"
```

### Homebrew (macOS & Linux)

```bash
brew install NewGuy012/tap/srz
```

### Build from Source (Cargo)

If you prefer building with Rust from source:

```bash
cargo install --path .
```


## Usage

### Hardware Recommendation
Run `srz recommend` to inspect your system's RAM/CPU and get the recommended context window and launch flags:
```bash
srz recommend
```

### Summarize
```bash
srz web "https://en.wikipedia.org/wiki/Rust_(programming_language)" --tag rust # Web article with tag
srz web "https://youtu.be/5C_HPTJg5ek"                  # YouTube video
srz document assets/document.pdf                        # Local doc (PDF, EPUB, DOCX, PPTX, HTML, MD, JSON, TXT)
srz book "The Rust Programming Language"                # Book synopsis & metadata
srz news "Rust language updates"                        # Live news digest
srz news @morning                                       # Named [feeds.morning] bundle from config.toml
srz news --opml subscriptions.opml                      # Digest from an OPML feed export
git diff | srz stdin --focus "security risks" --lang English # Focused/translated stdin summary
```

### Ask & Chat
```bash
srz ask "What are the main findings?"                      # Ask latest read
srz ask --document assets/document.pdf "Summary"           # Ask local document
srz ask --web "https://youtu.be/5C_HPTJg5ek" "Key points?" # Ask web URL / YouTube / PDF
srz ask --tag rust --sources 5 "Compare memory models"     # Cross-document Q&A over saved summaries
srz ask -i                                                 # Interactive chat
```

### Library, Search & Telemetry
```bash
srz browse                                      # Terminal dashboard ('a' chat, 'f' cycle type filter)
srz find "keyword" --tag rust                   # Search past summaries (or omit query with --tag)
srz history --tag rust                          # Recent reads filtered by tag
srz show 42                                     # Display a saved summary by entry ID
srz stats                                       # Library and LLM telemetry
srz export --format markdown -o ~/Notes/Vault/  # Export vault for Obsidian / Logseq (with YAML tags)
srz export --format json -o library.json        # Export as structured JSON
```

### Cache & Storage Maintenance
```bash
srz cache clean    # Clean cache files
srz doctor         # Backend diagnostics
```

Run `srz --help` to see all available subcommands and flags.


## Configuring Your LLM Backend

`srz` connects to any OpenAI-compatible API. Local inference is preferred for privacy and zero cost, but cloud providers are fully supported.

### Local LLMs (Preferred)

- **macOS & Windows (Default)**: Install [Llama-macOS](https://github.com/ggml-org/Llama-macOS) (macOS) or [Llama-Windows](https://github.com/ggml-org/Llama-Windows) (Windows). Launch the app and load any model—`srz` connects to `http://localhost:9931/v1` and auto-detects the active model from `/v1/models` (preferring a uniquely `loaded` model, or prompting interactively in the terminal when multiple models are available). Sampling defaults (such as `temperature`) are left to your backend/model unless configured server-side.

### Cloud Providers (Optional)

`srz` works with any OpenAI-compatible provider (OpenAI, Gemini, Groq, Anthropic):

```bash
export OPENAI_BASE_URL="https://api.openai.com/v1" OPENAI_MODEL="gpt-4o-mini" OPENAI_API_KEY="sk-..."
```

### Hardware-Tailored Configuration (`srz config init`)

Run `srz config init` to auto-generate a `~/.config/srz/config.toml` tailored to your machine's hardware:

```toml
base_url = "http://localhost:9931/v1"
# model = "<model-id>"  # Auto-detected from /v1/models when omitted
context_window = 32768

# Example cloud profile:
# [profiles.cloud]
# base_url = "https://api.openai.com/v1"
# model = "<model-id>"
# api_key = "sk-..." # Prefer OPENAI_API_KEY env var or ensure 0600 permissions
```

Switch profiles on the fly with `--profile`:

```bash
srz book "The Rust Programming Language" --profile cloud
```


## Documentation

For full guides, tutorials, architecture specifications, and complete command references, visit the [**srz Documentation Site**](https://newguy012.github.io/srz/).

