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
# Instant model and context window recommendation
srz recommend

# Full connectivity, cache health, and database diagnostics
srz doctor

# List models reported by the backend
srz models
```

---

## 2. Recommended Models & Context Length by Hardware

Before running your first summary, you can easily determine which model and context window to select based on your computer's RAM.

### 1-Command Auto-Advisor: `srz recommend`

Run `srz recommend` to inspect your host hardware and receive customized model and context length recommendations:

```bash
srz recommend
```

```text
=== srz Recommended Model & Context Length ===

Host Machine:
  • Device: Apple M5 Pro
  • Memory: 24.0 GB RAM (24–36 GB Tier (High-End Pro / Max Laptop))

Recommended Local LLM Setup (Llama GUI / llama.cpp):
  • Model:         gemma-4
  • Size:          E4B
  • Quant:         Q8_0
  • Disk Size:     ~8.6 GB
  • Context:       64k ctx
  • Estimated RAM: ~10 GB
```

### Hardware Tier Reference Matrix

<div class="wide-table" style="overflow-x: auto; width: 100%;">

| Host Memory | Typical Devices | Backend Model ID (Default) | Parameters | Quantization | Disk Size | Context Window & RAM | Total RAM Usage (Total = Disk Size + Context Window) | Llama GUI Selection |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **8 GB RAM** | MacBook Air 8GB, Thin-and-light Laptops | `ggml-org/gemma-4-E4B-it-GGUF:Q8_0` | **~4B** (Effective) | **`Q8_0`** | **~8.6 GB** | **`8k ctx`** (~0.3 GB) | **~8.9 GB** | `gemma-4 \| E4B \| Q8_0 \| 8k ctx` |
| **16 GB RAM** | MacBook Pro/Air 16GB, Standard PC Laptops | `ggml-org/gemma-4-E4B-it-GGUF:Q8_0` | **~4B** (Effective) | **`Q8_0`** | **~8.6 GB** | **`32k ctx`** (~0.8 GB) | **~9.4 GB** | `gemma-4 \| E4B \| Q8_0 \| 32k ctx` |
| **24–36 GB RAM** | MacBook Pro M Pro / Max, 32GB PCs | `ggml-org/gemma-4-E4B-it-GGUF:Q8_0` | **~4B** (Effective) | **`Q8_0`** | **~8.6 GB** | **`64k ctx`** (~1.4 GB) | **~10.0 GB** | `gemma-4 \| E4B \| Q8_0 \| 64k ctx` |
| **64+ GB RAM** | MacBook Pro M Max, Mac Studio, Workstations | `ggml-org/gemma-4-26B-A4B-it-GGUF:Q8_0` | **26B Total / ~4B Active** (MoE) | **`Q8_0`** | **~28.0 GB** | **`128k ctx`** (~2.0–4.0 GB) | **~30–32 GB** | `gemma-4 \| 26B-A4B \| Q8_0 \| 128k ctx` |

</div>

> 💡 **Total RAM Calculation**:  
> `Total RAM Usage` = **Disk Size** (base model weights loaded into memory) + **Context RAM** (KV cache memory allocated for the active context window `n_ctx`). This reflects the actual physical memory footprint when running summaries in local LLM runners (Llama GUI / llama.cpp).

### Single-Pass & CPU Stratified Salience Compression

How `srz` processes your document depends on the relationship between document token length and the server's active context budget (`DynamicBudget`).

When a document fits inside `single_pass_threshold` (roughly 70% of the context window after reserving completion tokens, a 500-token system margin, and a 5% cushion), `srz` synthesizes the text directly in a single pass (`1-Pass Mode`). This mode yields the highest-quality summaries because the model maintains complete narrative and thematic awareness simultaneously.

When a document exceeds that threshold—such as a long book, transcript, or multi-chapter research report—`srz` automatically applies **CPU Stratified Salience Compression** (`compress_document_stratified`). Rather than running slow, multi-pass Map-Reduce loops that tie up local GPU memory, `srz` anchors the opening premise and closing conclusion, preserves a Markdown heading outline (`#`, `##`, `###`, plus timestamped YouTube chapters), and fills remaining budget with the highest-salience middle paragraphs ranked via centroid BM25 on the CPU—generating the final summary in one fast streaming pass.

### Why Google Gemma 4 (`Q8_0`) on Laptops

Selecting the appropriate local model requires balancing comprehension quality with battery efficiency and RAM usage. For everyday reading on laptops and workstations, `srz` recommends Google's Gemma 4 series with 8-bit quantization (`Q8_0`).

Gemma 4 models offer exceptional reasoning density and instruction adherence per parameter, outperforming earlier-generation 7B and 8B models while drawing less electrical power. While 4-bit quantizations (`Q4_K_M`) reduce download sizes, they often degrade nuanced arguments and introduce hallucinations during long-form synthesis. In contrast, 8-bit `Q8_0` preserves near-lossless precision, fits comfortably in unified memory, and scales natively to 128k context windows without degradation. In addition, in-process model-aware tokenizer profiles (`TokenizerKind` covering `Gemma`, `Llama3`, and `Cl100k`) estimate context budgets locally with zero network roundtrips.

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
