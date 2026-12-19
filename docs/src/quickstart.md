# Quick Start

`srz` connects to any OpenAI API-compliant LLM server. While cloud provider APIs are supported, running a **local LLM is strongly preferred** for complete privacy, zero subscription fees, and offline capability.

> 💡 **New to Local LLMs?**  
> A local LLM runner (such as **Llama GUI**, **llama.cpp**, or **Ollama**) is an application that runs language models directly on your computer's CPU or GPU. This ensures 100% privacy—no text, summaries, transcripts, or personal reading habits ever leave your machine.

---

## 1. LLM Backend Setup

### Recommended Local Backends (Default Port `9931`)

`srz` connects by default to `http://localhost:9931/v1`, requiring zero configuration for official desktop runners:

* **macOS**: Install [Llama-macOS](https://github.com/ggml-org/Llama-macOS). Launch the application, load any GGUF model, and `srz` connects immediately.
* **Windows**: Install [Llama-Windows](https://github.com/ggml-org/Llama-Windows). Launch the application, load a model, and start summarizing.
* **Linux**: Build or run [llama.cpp](https://github.com/ggml-org/llama.cpp):
  ```bash
  # Start llama-server on port 9931 for zero configuration:
  llama-server -m model.gguf --port 9931

  # Or on default port 8080:
  llama-server -m model.gguf --port 8080
  export OPENAI_BASE_URL="http://localhost:8080/v1"
  ```

### Other Local & Cloud Backends

* **Ollama**: `ollama run mistral` (connects on port `11434`):
  ```bash
  export OPENAI_BASE_URL="http://localhost:11434/v1" OPENAI_MODEL="mistral"
  ```
* **LM Studio**: Start Local Server on port `1234`:
  ```bash
  export OPENAI_BASE_URL="http://localhost:1234/v1"
  ```
* **Cloud Providers (OpenAI, Anthropic, Google, Groq)**:
  ```bash
  export OPENAI_BASE_URL="https://api.openai.com/v1" OPENAI_MODEL="gpt-4o-mini" OPENAI_API_KEY="sk-..."
  ```

### Verify Connectivity & Recommendations

Get an instant recommendation for your hardware and test connection health:

```bash
# Instant context window recommendation
srz recommend

# Full connectivity, cache health, and database diagnostics
srz doctor

# List models reported by the backend
srz models
```

---

## 2. Recommended Context Length by Hardware

`srz` works with any OpenAI-compatible model and auto-detects the active model from `/v1/models` (preferring a uniquely `loaded` model in llama.cpp router mode, or the sole model returned). When multiple models are available and none is uniquely loaded, interactive terminal runs let you choose from a numbered list for that run; piped, `--quiet`, and `--json` runs ask you to pass `--model` or set `model` in `config.toml`.

### 1-Command Auto-Advisor: `srz recommend`

Run `srz recommend` to inspect your host hardware and receive a recommended context length and generic launch commands:

```bash
srz recommend
```

```text
=== srz Recommended Context Length ===

Host Machine:
  • Device: Apple M5 Pro
  • Memory: 24.0 GB RAM (24–36 GB Tier (High-End Pro / Max Laptop))

Recommended Context Window:
  • Context:      64k ctx
  • llama-server: llama-server -m <model.gguf> -c 65536 --port 9931
  • Ollama:       OLLAMA_CONTEXT_LENGTH=65536 ollama run <model>
```

### Hardware Tier Reference Matrix

| Host Memory | Typical Devices | Recommended Context |
| :--- | :--- | :--- |
| **8 GB RAM** | MacBook Air 8GB, Thin-and-light Laptops | **`8k ctx`** (`8192`) |
| **16 GB RAM** | MacBook Pro/Air 16GB, Standard PC Laptops | **`32k ctx`** (`32768`) |
| **24–36 GB RAM** | MacBook Pro M Pro / Max, 32GB PCs | **`64k ctx`** (`65536`) |
| **64+ GB RAM** | MacBook Pro M Max, Mac Studio, Workstations | **`128k ctx`** (`131072`) |

> 💡 **Model & Quantization Choice**: Choose any model and quantization whose weights plus KV cache for the target context window fit comfortably in RAM/VRAM. `srz` omits `temperature` from `/chat/completions` so each backend uses its own model sampling defaults.

### Single-Pass & CPU Stratified Salience Compression

How `srz` processes your document depends on the relationship between document token length and the server's active context budget (`DynamicBudget`).

When a document fits inside `single_pass_threshold` (roughly 70% of the context window after reserving completion tokens, a 500-token system margin, and a 5% cushion), `srz` synthesizes the text directly in a single pass (`1-Pass Mode`). This mode yields the highest-quality summaries because the model maintains complete narrative and thematic awareness simultaneously.

When a document exceeds that threshold—such as a long book, transcript, or multi-chapter research report—`srz` automatically applies **CPU Stratified Salience Compression** (`compress_document_stratified`). Rather than running slow, multi-pass Map-Reduce loops that tie up local GPU memory, `srz` anchors the opening premise and closing conclusion, preserves a Markdown heading outline (`#`, `##`, `###`, plus timestamped YouTube chapters), and fills remaining budget with the highest-salience middle paragraphs ranked via centroid BM25 on the CPU—generating the final summary in one fast streaming pass.

### Model-Agnostic Token Budgeting

Context budgets are estimated locally in memory using a single conservative token estimator (`118%` safety margin) with zero network roundtrips, and `srz` handles both `reasoning_content` and inline `<think>...</think>` blocks automatically across reasoning models. Note that thinking tokens count against `max_tokens`; if a reasoning model truncates before finishing a `concise` (`1536`) or `bullets` (`2048`) summary, set `max_tokens = 8192` in `config.toml` or pass `--max-tokens 8192`.

---

## 3. Basic Usage Examples

### Summarize a Webpage, YouTube Video, or Remote PDF
Pass any HTTP(S) URL to `srz web`. It automatically routes YouTube links to timed-text captions, `.pdf` URLs to the binary PDF extractor, and standard articles through Mozilla Readability:

```bash
# Web article
srz web "https://en.wikipedia.org/wiki/Rust_(programming_language)"

# YouTube video
srz web "https://youtu.be/5C_HPTJg5ek"
```

### Summarize a Local Document (PDF, EPUB, DOCX, PPTX, HTML, Markdown, Text)
Pass any local file path to `srz document`. It automatically detects PDF, EPUB, DOCX, PPTX, HTML, Markdown, JSON, and plain text by extension and magic bytes:

```bash
srz document assets/document.pdf
```

### Summarize Unix Standard Input
Pipe terminal command output, logs, or git diffs directly into `srz stdin`:

```bash
git diff | srz stdin
cat server.log | srz stdin
```

### Summarize a Book by Title
`srz book` queries Open Library and Wikipedia to enrich book metadata and synopses before summarizing:

```bash
srz book "The Rust Programming Language" --open
srz book "Dune" --author "Frank Herbert"
```

### Summarize Live News & RSS Feeds
Aggregate and synthesize news stories from Google News RSS or summarize direct syndication feeds:

```bash
# Latest news on a topic (`all` timeframe by default)
srz news "Rust language updates"

# Filter by recency (day, week, month, all)
srz news "artificial intelligence" -t day

# Or summarize any RSS, Atom, or JSON feed directly
srz news "https://blog.rust-lang.org/feed.xml"
```

---

## 4. Interactive Grounded Q&A (`srz ask`)

Ask targeted questions or start an interactive chat session grounded directly in document text (persisted to local storage):

```bash
# Ask a question about your most recently summarized item
srz ask "What are the main findings?"

# Ask a question about a specific document, URL, book, or saved summary
srz ask --document assets/document.pdf "What are the primary conclusions?"
srz ask --web "https://youtu.be/5C_HPTJg5ek" "What are the key points?"
srz ask --book "Dune" --author "Frank Herbert" "What is the role of Arrakis?"
srz ask --library "rust history" "When was Rust 1.0 released?"

# Launch an interactive multi-turn chat REPL (type 'exit' or Ctrl+D to quit)
srz ask -i

# Inspect and resume saved chat sessions from local database
srz ask --chats
srz ask --resume 1
srz ask --show-chat 1
```

---

## 5. Terminal Explorer & Offline Library Search

### Full-Screen Terminal Dashboard (`srz browse`)
Explore your reading history, filter items by category, copy summaries to clipboard, or read in fullscreen:

```bash
srz browse
```

### Fast Offline Library Search (`srz find`)
Search across saved titles and summaries in `srz.db` (10× title boost, stop-word filtered) without network access:

```bash
srz find "memory safety"
```

### Analytics & Maintenance
```bash
srz history        # View recent reads and word counts
srz stats          # Reading streak, time saved, and model token speeds
srz cache size     # View disk usage
srz cache prune    # Evict items older than 14 days
```
