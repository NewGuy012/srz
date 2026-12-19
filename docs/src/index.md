<p align="center">
  <img src="assets/logo.svg" alt="srz — Rust CLI for summarizing webpages, documents, books, and streams" width="760">
</p>

# `srz` (Summarize)

A fast, local-first Rust CLI that summarizes webpages, YouTube videos, documents (`.pdf`, `.epub`, `.docx`, `.pptx`, HTML, Markdown, JSON, text), books, news feeds, and piped text—and supports grounded follow-up Q&A—using any OpenAI-compatible LLM server.

- **Private by default**: Extraction, token counting, and your reading library (`srz.db`) stay on your machine with zero telemetry.
- **One CLI for any source**: Explicit subcommands (`web`, `document`, `book`, `news`, `stdin`) handle boilerplate removal and format detection automatically.
- **Built-in offline search**: Saved summaries are indexed locally so you can browse, search, and export anytime—even offline.

> **Guide map**: Start below to install and run your first summary. For all flags, keybindings, and `config.toml` options, see the [Reference](reference.md). For internals, see [Architecture & Design](architecture.md).

---

## 1. Install

### Quick Install Script

**macOS & Linux**:

```bash
# Latest release (~/.local/bin/srz)
curl -LsSf https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.sh | sh

# Custom directory or pinned version
curl -LsSf https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.sh | INSTALL_DIR=/usr/local/bin sh
curl -LsSf https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.sh | VERSION=0.8.2 sh
```

**Windows (PowerShell)**:

```powershell
# Latest release ($env:USERPROFILE\.local\bin\srz.exe, added to PATH)
powershell -ExecutionPolicy ByPass -c "irm https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.ps1 | iex"

# Pinned version
$env:VERSION="0.8.2"; irm https://raw.githubusercontent.com/NewGuy012/srz/master/scripts/install.ps1 | iex
```

### Homebrew (macOS & Linux)

```bash
brew install NewGuy012/tap/srz
brew update && brew upgrade srz   # Upgrade later
```

### Cargo (From Source)

Requires Rust `>=1.91` (recommended on Intel Macs):

```bash
cargo install srz

# Or from a local clone
git clone https://github.com/NewGuy012/srz.git && cd srz
cargo install --path .
```

### Prebuilt Binaries

Download archives and checksums from [GitHub Releases](https://github.com/NewGuy012/srz/releases):

| Platform | Architecture | Archive |
| :--- | :--- | :--- |
| **macOS** | Apple Silicon (`aarch64`) | `srz-v*-aarch64-apple-darwin.tar.gz` |
| **Linux** | `x86_64` / `aarch64` | `srz-v*-{x86_64,aarch64}-unknown-linux-gnu.tar.gz` |
| **Windows** | `x86_64` | `srz-v*-x86_64-pc-windows-msvc.zip` |

Verify SLSA Build Level 3 provenance with the GitHub CLI:

```bash
gh attestation verify srz-v0.8.2-aarch64-apple-darwin.tar.gz --repo NewGuy012/srz
```

Release archives include shell completions under `completions/`. For self-upgrades (`srz upgrade`) and shell setup (`srz completions`), see [Reference — System and Maintenance](reference.md#system-and-maintenance).

---

## 2. Connect an LLM

Local LLMs are recommended for privacy, offline use, and zero cost. By default, `srz` connects to `http://localhost:9931/v1`.

- **macOS / Windows**: Install [Llama-macOS](https://github.com/ggml-org/Llama-macOS) or [Llama-Windows](https://github.com/ggml-org/Llama-Windows), load any GGUF model, and start summarizing immediately.
- **Linux**: Run `llama-server` from [llama.cpp](https://github.com/ggml-org/llama.cpp):
  ```bash
  llama-server -m model.gguf --port 9931
  # Or point to port 8080: export OPENAI_BASE_URL="http://localhost:8080/v1"
  ```
- **Other backends**:
  ```bash
  # Ollama (port 11434)
  export OPENAI_BASE_URL="http://localhost:11434/v1" OPENAI_MODEL="mistral"

  # LM Studio (port 1234)
  export OPENAI_BASE_URL="http://localhost:1234/v1"

  # Cloud OpenAI-compatible APIs
  export OPENAI_BASE_URL="https://api.openai.com/v1" OPENAI_MODEL="gpt-4o-mini" OPENAI_API_KEY="sk-..."
  ```

Verify your setup:

```bash
srz recommend   # Hardware tier & recommended context window
srz doctor      # Backend connectivity, n_ctx, database & cache checks
srz models      # Models reported by the backend
```

When `model` is unset, `srz` auto-detects the active model from `/v1/models` (or prompts in interactive terminals if multiple are available). Sampling defaults such as `temperature` are left to your server.

---

## 3. Context Sizing

Run `srz recommend` (or `srz config init` to generate a tailored `~/.config/srz/config.toml`) to pick a context length for your machine's RAM:

### Hardware Tier Reference Matrix

| Host Memory | Typical Devices | Recommended Context |
| :--- | :--- | :--- |
| **8 GB RAM** | MacBook Air 8 GB, thin-and-light laptops | `8k` (`8192`) |
| **16 GB RAM** | MacBook Pro/Air 16 GB, standard PC laptops | `32k` (`32768`) |
| **24–36 GB RAM** | MacBook Pro M Pro/Max, 32 GB PCs | `64k` (`65536`) |
| **64+ GB RAM** | MacBook Pro M Max, Mac Studio, workstations | `128k` (`131072`) |

Pick a model and quantization whose weights plus KV cache fit comfortably in RAM/VRAM.

- **Single-pass vs. long inputs**: Documents that fit inside the usable context window (roughly 70% of `n_ctx` after output and safety margins) run in a single pass. Longer inputs are automatically compressed on CPU—preserving the opening, closing, heading outline, and highest-salience middle paragraphs—so summaries still stream in one pass.
- **Reasoning models**: `srz` handles both `reasoning_content` and `<think>...</think>` blocks automatically. Thinking tokens count against `max_tokens`; if a `concise` (`1536`) or `bullets` (`2048`) summary truncates, pass `--max-tokens 8192` or set `max_tokens = 8192` in `config.toml`.

---

## 4. Quick Examples

### Summarize

```bash
srz web "https://en.wikipedia.org/wiki/Rust_(programming_language)"  # Web article (Readability)
srz web "https://youtu.be/5C_HPTJg5ek"                               # YouTube transcript
srz document assets/document.pdf                                     # PDF, EPUB, DOCX, PPTX, HTML, MD, JSON, TXT
git diff | srz stdin                                                 # Piped output, logs, or diffs
srz book "Dune" --author "Frank Herbert"                             # Book metadata & synopsis
srz news "Rust language updates" -t day                              # Topic digest (day, week, month, all)
srz news "https://blog.rust-lang.org/feed.xml"                       # Direct RSS, Atom, or JSON feed
```

### Ask & Chat

```bash
srz ask "What are the main findings?"                                # Latest saved summary
srz ask --document assets/document.pdf "What are the conclusions?"   # Specific local file
srz ask --web "https://youtu.be/5C_HPTJg5ek" "Key points?"           # URL, YouTube video, or remote PDF
srz ask --book "Dune" --author "Frank Herbert" "Role of Arrakis?"    # Book context
srz ask --library "rust history" "When did Rust 1.0 ship?"           # Saved summary
srz ask -i                                                           # Interactive multi-turn REPL
srz ask --chats                                                      # List saved sessions (--resume <ID> to continue)
```

### Browse, Search & Maintain

```bash
srz browse         # Full-screen terminal dashboard
srz find "safety"  # Offline search across saved summaries
srz history        # Recent reads and word counts
srz stats          # Streaks, time saved, and model throughput
srz cache size     # Disk usage breakdown
srz cache prune    # Enforce configured cache budget
```

---

## Next Steps

- [**Reference**](reference.md): Every subcommand, flag, TUI keybinding, and `config.toml` option.
- [**Architecture & Design**](architecture.md): Pipelines, context budgeting, `redb` schema, and security model.
- [**Rust Learning Guide**](rust_learning_guide.md): Systems programming walkthrough using `srz` as a case study.
- [**Changelog**](changelog.md): Release history and breaking changes.
