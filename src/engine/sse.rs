use crate::ui::{Ui, format_duration_short};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::{self, Write};
use std::time::{Duration, Instant};

const MAX_SSE_LINE_BYTES: usize = 1024 * 1024;
const MAX_SSE_STREAM_BYTES: usize = 64 * 1024 * 1024;
const MAX_CONTENT_BUFFER_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const MAX_HTTP_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
const MAX_SSE_IGNORED_LINES: usize = 10_000;

#[derive(Serialize)]
pub(crate) struct StreamOptions {
    pub(crate) include_usage: bool,
}

#[derive(Serialize)]
pub(crate) struct ChatCompletionRequest<'a> {
    pub(crate) model: &'a str,
    pub(crate) messages: &'a [RequestMessage<'a>],
    pub(crate) max_tokens: u32,
    pub(crate) stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stream_options: Option<StreamOptions>,
}

#[derive(Serialize)]
pub struct RequestMessage<'a> {
    pub role: &'static str,
    pub content: &'a str,
}

#[derive(Deserialize)]
struct SseErrorPayload<'a> {
    #[serde(borrow)]
    message: Option<Cow<'a, str>>,
}

impl SseErrorPayload<'_> {
    fn into_sanitized_message(self) -> String {
        self.message
            .as_deref()
            .map(crate::ui::sanitize_title)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Upstream stream error".to_string())
    }
}

#[derive(Deserialize)]
struct ChatCompletionChunk<'a> {
    #[serde(default, borrow)]
    choices: Vec<ChunkChoice<'a>>,
    usage: Option<TokenUsage>,
    #[serde(borrow)]
    error: Option<SseErrorPayload<'a>>,
}

#[derive(Deserialize)]
struct ChunkChoice<'a> {
    #[serde(borrow)]
    delta: ChunkDelta<'a>,
    #[serde(borrow)]
    finish_reason: Option<Cow<'a, str>>,
}

#[derive(Deserialize, Default)]
struct ChunkDelta<'a> {
    #[serde(borrow)]
    content: Option<Cow<'a, str>>,
    #[serde(borrow, alias = "reasoning")]
    reasoning_content: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct ChatCompletionResponse<'a> {
    #[serde(default)]
    choices: Vec<ChatChoice>,
    usage: Option<TokenUsage>,
    #[serde(borrow)]
    error: Option<SseErrorPayload<'a>>,
}

#[derive(Clone, Copy, Deserialize)]
struct TokenUsage {
    prompt_tokens: Option<u32>,
    completion_tokens: Option<u32>,
    total_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ResponseMessage,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ResponseMessage {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, alias = "reasoning")]
    reasoning_content: Option<String>,
}

#[derive(Clone, Copy)]
pub enum StreamMode<'a> {
    Stdout { header_title: &'a str },
    JsonLines,
    Buffered,
}

#[derive(Serialize)]
struct JsonStreamEvent<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    text: &'a str,
}

fn emit_json_stream_event(kind: &str, text: &str) {
    if let Ok(line) = serde_json::to_string(&JsonStreamEvent { kind, text }) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

pub struct LlmOutput {
    pub content: String,
    pub reasoning: Option<String>,
    pub truncated: bool,
    pub warning: Option<String>,
    pub streamed_to_stdout: bool,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub duration_ms: u64,
    pub tokens_per_second: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThinkingState {
    Detecting,
    Thinking { in_tag: bool },
    Finished,
}

struct SseStreamState {
    content_buf: String,
    reasoning_buf: String,
    output_tokens: usize,
    started_visible: bool,
    thinking: ThinkingState,
    streamed_thinking: bool,
    pending_tag: String,
    truncated: bool,
    saw_done: bool,
    saw_finish_reason: bool,
    ignored_lines: usize,
    upstream_error: Option<String>,
    last_usage: Option<TokenUsage>,
    needs_stdout_flush: bool,
    stream_renderer: Option<crate::ui::StreamMarkdownRenderer>,
    last_spinner_update: Instant,
    thinking_start: Option<Instant>,
    show_thinking_stream: bool,
}

impl SseStreamState {
    pub(crate) fn new(start_time: std::time::Instant, show_thinking_stream: bool) -> Self {
        Self {
            content_buf: String::with_capacity(2048),
            reasoning_buf: String::with_capacity(1024),
            output_tokens: 0,
            started_visible: false,
            thinking: ThinkingState::Detecting,
            streamed_thinking: false,
            pending_tag: String::new(),
            truncated: false,
            saw_done: false,
            saw_finish_reason: false,
            ignored_lines: 0,
            upstream_error: None,
            last_usage: None,
            needs_stdout_flush: false,
            stream_renderer: None,
            last_spinner_update: start_time,
            thinking_start: None,
            show_thinking_stream,
        }
    }

    fn close_thinking_banner(&mut self) {
        if self.streamed_thinking {
            self.streamed_thinking = false;
            eprintln!(
                "{}",
                if Ui::use_color() {
                    "\n\x1b[0m"
                } else {
                    "\n----------------"
                }
            );
        }
    }

    pub(crate) fn flush_renderer(&mut self) {
        self.close_thinking_banner();
        if let Some(ref mut renderer) = self.stream_renderer {
            renderer.flush();
            let _ = io::stdout().flush();
        }
    }
}

impl Default for SseStreamState {
    fn default() -> Self {
        Self::new(std::time::Instant::now(), false)
    }
}

fn trailing_tag_prefix(haystack: &str, needle: &str) -> usize {
    let max_k = haystack.len().min(needle.len().saturating_sub(1));
    (1..=max_k)
        .rev()
        .find(|&k| haystack.ends_with(&needle[..k]))
        .unwrap_or(0)
}

impl SseStreamState {
    pub(crate) fn into_output(
        mut self,
        elapsed: Duration,
        streamed_to_stdout: bool,
        usage: Option<TokenUsage>,
        warning: Option<String>,
        fallback_chunk_tokens: bool,
    ) -> LlmOutput {
        let trimmed_len = self.content_buf.trim_end().len();
        self.content_buf.truncate(trimmed_len);
        let reasoning =
            (!self.reasoning_buf.trim().is_empty()).then(|| self.reasoning_buf.trim().to_string());
        let prompt_tokens = usage.and_then(|u| u.prompt_tokens);
        let completion_tokens = usage
            .and_then(|u| u.completion_tokens)
            .or_else(|| fallback_chunk_tokens.then_some(self.output_tokens as u32));

        LlmOutput {
            content: self.content_buf,
            reasoning,
            truncated: self.truncated,
            warning,
            streamed_to_stdout,
            prompt_tokens,
            completion_tokens,
            duration_ms: elapsed.as_millis() as u64,
            tokens_per_second: compute_tokens_per_second(completion_tokens, elapsed),
        }
    }

    fn record_ignored_line(&mut self) -> bool {
        self.ignored_lines += 1;
        if self.ignored_lines > MAX_SSE_IGNORED_LINES {
            self.upstream_error =
                Some("LLM stream exceeded maximum keepalive/ignored line limit".to_string());
            return true;
        }
        false
    }

    pub(crate) fn process_line(
        &mut self,
        line_bytes: &[u8],
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) -> bool {
        let Some(payload) = std::str::from_utf8(line_bytes)
            .ok()
            .and_then(|s| s.trim().strip_prefix("data:"))
            .map(str::trim)
        else {
            return self.record_ignored_line();
        };
        if payload == "[DONE]" {
            self.saw_done = true;
            self.ignored_lines = 0;
            return true;
        }
        let Ok(event) = serde_json::from_str::<ChatCompletionChunk<'_>>(payload) else {
            return self.record_ignored_line();
        };
        if let Some(err) = event.error {
            self.upstream_error = Some(err.into_sanitized_message());
            return true;
        }

        let mut progressed = event.usage.is_some();
        if progressed {
            self.last_usage = event.usage;
        }
        if let Some(choice) = event.choices.first() {
            if let Some(reason) = choice.finish_reason.as_deref() {
                self.saw_finish_reason = true;
                progressed = true;
                if reason == "length" {
                    self.truncated = true;
                }
            }
            let r = choice
                .delta
                .reasoning_content
                .as_deref()
                .filter(|s| !s.is_empty());
            let c = choice.delta.content.as_deref().filter(|s| !s.is_empty());
            if progressed || r.is_some() || c.is_some() {
                self.ignored_lines = 0;
                return self.process_delta_parts(r, c, pb, spinner_label, mode);
            }
        }
        if progressed {
            self.ignored_lines = 0;
            return false;
        }
        self.record_ignored_line()
    }

    pub(crate) fn process_delta_parts(
        &mut self,
        reasoning_delta: Option<&str>,
        content_delta: Option<&str>,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) -> bool {
        if let Some(reasoning) = reasoning_delta
            && !reasoning.is_empty()
            && !self.started_visible
            && self.append_reasoning_delta(reasoning, false, pb, mode)
        {
            return true;
        }

        if let Some(delta_text) = content_delta
            && !delta_text.is_empty()
            && self.process_content_delta(delta_text, pb, spinner_label, mode)
        {
            return true;
        }

        false
    }

    fn hold_trailing_tag<'a>(&mut self, rest: &'a str, tag: &str) -> &'a str {
        let hold = trailing_tag_prefix(rest, tag);
        if hold > 0 {
            self.pending_tag.push_str(&rest[rest.len() - hold..]);
        }
        &rest[..rest.len() - hold]
    }

    fn process_content_delta(
        &mut self,
        delta_text: &str,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) -> bool {
        if self.pending_tag.is_empty()
            && self.started_visible
            && matches!(self.thinking, ThinkingState::Finished)
        {
            return self.try_append_content_delta(delta_text, pb, spinner_label, mode);
        }

        let working: Cow<'_, str> = if self.pending_tag.is_empty() {
            Cow::Borrowed(delta_text)
        } else {
            let mut combined = std::mem::take(&mut self.pending_tag);
            combined.push_str(delta_text);
            Cow::Owned(combined)
        };

        let mut offset = 0;
        while offset < working.len() {
            let rest = &working[offset..];
            if matches!(self.thinking, ThinkingState::Thinking { in_tag: true }) {
                if let Some(end_idx) = rest.find("</think>") {
                    if !rest[..end_idx].is_empty()
                        && self.append_reasoning_delta(&rest[..end_idx], true, pb, mode)
                    {
                        return true;
                    }
                    self.thinking = ThinkingState::Thinking { in_tag: false };
                    offset += end_idx + 8;
                    continue;
                }
                let emit = self.hold_trailing_tag(rest, "</think>");
                if !emit.is_empty() && self.append_reasoning_delta(emit, true, pb, mode) {
                    return true;
                }
                break;
            }

            if !self.started_visible
                && matches!(
                    self.thinking,
                    ThinkingState::Detecting | ThinkingState::Thinking { in_tag: false }
                )
            {
                if let Some(tag_idx) = rest.find("<think>") {
                    let before = &rest[..tag_idx];
                    if !before.trim().is_empty() {
                        if self.try_append_content_delta(before, pb, spinner_label, mode) {
                            return true;
                        }
                        let after = &rest[tag_idx..];
                        return !after.is_empty()
                            && self.try_append_content_delta(after, pb, spinner_label, mode);
                    }
                    self.thinking = ThinkingState::Thinking { in_tag: true };
                    offset += tag_idx + 7;
                    continue;
                }
                let emit = self.hold_trailing_tag(rest, "<think>");
                if !emit.is_empty() && self.try_append_content_delta(emit, pb, spinner_label, mode)
                {
                    return true;
                }
                break;
            }

            if self.try_append_content_delta(rest, pb, spinner_label, mode) {
                return true;
            }
            break;
        }

        false
    }

    pub(crate) fn finish_stream(
        &mut self,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) {
        if !self.pending_tag.is_empty() {
            let leftover = std::mem::take(&mut self.pending_tag);
            if matches!(self.thinking, ThinkingState::Thinking { in_tag: true }) {
                let _ = self.append_reasoning_delta(&leftover, true, pb, mode);
            } else {
                let _ = self.try_append_content_delta(&leftover, pb, spinner_label, mode);
            }
        }
        self.finish_thinking_ui(pb, spinner_label, mode);
    }

    fn try_append_content_delta(
        &mut self,
        text: &str,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) -> bool {
        if self.content_buf.len().saturating_add(text.len()) > MAX_CONTENT_BUFFER_BYTES {
            self.truncated = true;
            return true;
        }
        self.append_content_delta(text, pb, spinner_label, mode);
        false
    }

    fn append_reasoning_delta(
        &mut self,
        text: &str,
        in_tag: bool,
        pb: &crate::ui::ProgressBar,
        mode: StreamMode<'_>,
    ) -> bool {
        if self.reasoning_buf.len().saturating_add(text.len()) > MAX_CONTENT_BUFFER_BYTES {
            self.truncated = true;
            return true;
        }
        if in_tag || self.thinking == ThinkingState::Detecting {
            self.thinking = ThinkingState::Thinking { in_tag };
        }
        let now = std::time::Instant::now();
        let is_first_thinking = self.thinking_start.is_none();
        if is_first_thinking {
            self.thinking_start = Some(now);
        }
        self.reasoning_buf.push_str(text);

        if matches!(mode, StreamMode::JsonLines) {
            emit_json_stream_event("thinking", text);
            return false;
        }

        if (!pb.is_hidden() || self.show_thinking_stream) && !Ui::is_quiet() {
            if self.show_thinking_stream {
                if !self.streamed_thinking {
                    self.streamed_thinking = true;
                    pb.finish_and_clear();
                    if Ui::use_color() {
                        eprint!("\x1b[2m💭 Thinking...\n  │ ");
                    } else {
                        eprintln!("--- Thinking ---");
                    }
                }
                let safe_chunk = crate::ui::sanitize_terminal_text(text);
                if Ui::use_color() {
                    eprint!("{}", safe_chunk.replace('\n', "\n  │ "));
                } else {
                    eprint!("{safe_chunk}");
                }
                let _ = io::stderr().flush();
            } else if is_first_thinking
                || now.duration_since(self.last_spinner_update) >= Duration::from_millis(100)
            {
                self.last_spinner_update = now;
                let msg = match extract_reasoning_step(&self.reasoning_buf) {
                    Some(s) => format!("💭 Thinking: {s}..."),
                    None => "💭 Thinking...".to_string(),
                };
                pb.set_message(msg);
            }
        }

        false
    }

    fn finish_thinking_ui(
        &mut self,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) {
        if !matches!(self.thinking, ThinkingState::Thinking { .. }) {
            self.thinking = ThinkingState::Finished;
            return;
        }
        self.thinking = ThinkingState::Finished;

        if Ui::is_quiet() || (pb.is_hidden() && !self.show_thinking_stream) {
            return;
        }

        if self.show_thinking_stream {
            self.close_thinking_banner();
        } else if let Some(started) = self.thinking_start {
            let thought_line = format!(
                "💭 Thought for {}",
                format_duration_short(started.elapsed())
            );
            match mode {
                StreamMode::Buffered | StreamMode::JsonLines => pb.println(thought_line),
                StreamMode::Stdout { .. } => {
                    pb.finish_and_clear();
                    eprintln!("{thought_line}");
                }
            }
        }

        if !pb.is_hidden()
            && matches!(mode, StreamMode::Buffered)
            && !spinner_label.trim().is_empty()
        {
            if pb.is_finished() {
                pb.reset();
            }
            update_generating_spinner(pb, spinner_label);
        }
    }

    fn append_content_delta(
        &mut self,
        delta_text: &str,
        pb: &crate::ui::ProgressBar,
        spinner_label: &str,
        mode: StreamMode<'_>,
    ) {
        let is_first = !self.started_visible;
        let text_to_emit = if is_first {
            let clean = delta_text.trim_start();
            if clean.is_empty() {
                return;
            }
            self.started_visible = true;
            clean
        } else {
            delta_text
        };

        self.finish_thinking_ui(pb, spinner_label, mode);
        self.output_tokens += 1;
        self.content_buf.push_str(text_to_emit);

        match mode {
            StreamMode::Stdout { header_title } => {
                if is_first {
                    pb.finish_and_clear();
                    Ui::header(&crate::ui::format_section_header(header_title));
                    self.stream_renderer = Some(crate::ui::StreamMarkdownRenderer::new());
                }
                if let Some(ref mut renderer) = self.stream_renderer {
                    renderer.feed(text_to_emit);
                }
                self.needs_stdout_flush = true;
            }
            StreamMode::JsonLines => {
                emit_json_stream_event("delta", text_to_emit);
            }
            StreamMode::Buffered => {
                if is_first && !spinner_label.trim().is_empty() {
                    update_generating_spinner(pb, spinner_label);
                }
            }
        }
    }
}

fn update_generating_spinner(pb: &crate::ui::ProgressBar, spinner_label: &str) {
    let clean_label = spinner_label.trim_end_matches('.');
    let gen_label = if clean_label.eq_ignore_ascii_case("thinking") {
        "Generating response"
    } else {
        clean_label
    };
    pb.set_message(format!("{gen_label}..."));
}

fn extract_reasoning_step(reasoning: &str) -> Option<String> {
    let tail = &reasoning[reasoning.floor_char_boundary(reasoning.len().saturating_sub(4096))..];
    let ends_with_nl = tail.ends_with('\n');

    tail.rsplit('\n')
        .take(20)
        .enumerate()
        .find_map(|(idx, raw)| {
            let t = raw.trim_end_matches(['\r', ' ', '\t']);
            if t.is_empty()
                || t.starts_with([' ', '\t'])
                || t.starts_with("- ")
                || t.starts_with("+ ")
                || (t.starts_with('*') && !t.starts_with("**"))
            {
                return None;
            }
            let cand = if (idx > 0 || ends_with_nl) && t.starts_with('#') {
                t.trim_start_matches('#').trim()
            } else {
                let no_num = t.trim_start_matches(|c: char| c.is_ascii_digit());
                let after_num = if no_num.len() < t.len() {
                    no_num
                        .strip_prefix(". ")
                        .or_else(|| no_num.strip_prefix(") "))
                        .map_or(t, str::trim_start)
                } else {
                    t
                };
                let rest = after_num.strip_prefix("**")?;
                rest[..rest.find("**")?].trim()
            };
            let cleaned = cand
                .trim_matches(|c: char| {
                    c.is_whitespace() || matches!(c, '*' | '#' | ':' | '.' | '…')
                })
                .trim();
            (cleaned.chars().count() >= 4).then(|| cleaned.to_string())
        })
}

fn compute_tokens_per_second(completion_tokens: Option<u32>, elapsed: Duration) -> Option<f64> {
    completion_tokens.and_then(|c| {
        let s = elapsed.as_secs_f64();
        if s > 0.05 { Some(c as f64 / s) } else { None }
    })
}

fn build_truncation_warning(truncated: bool, usage: Option<&TokenUsage>) -> Option<String> {
    if !truncated {
        return None;
    }
    let usage_detail = usage
        .and_then(|u| {
            let p = u.prompt_tokens?;
            let c = u.completion_tokens?;
            let total = u.total_tokens.unwrap_or_else(|| p.saturating_add(c));
            Some(format!(
                " (prompt: {p} tokens, generated: {c} tokens, total: {total} tokens)"
            ))
        })
        .unwrap_or_default();
    Some(format!(
        "Output reached the token limit{usage_detail}. You can increase it with `--max-tokens <NUM>` or increase your model's context length."
    ))
}

struct StreamGuard<'a> {
    state: &'a mut SseStreamState,
    pb: &'a crate::ui::ProgressBar,
    active: bool,
}

impl Drop for StreamGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            self.pb.finish_and_clear();
            self.state.flush_renderer();
        }
    }
}

fn feed_sse_chunk(
    state: &mut SseStreamState,
    line_buf: &mut Vec<u8>,
    total_bytes: &mut usize,
    chunk: &[u8],
    pb: &crate::ui::ProgressBar,
    spinner_label: &str,
    mode: StreamMode<'_>,
) -> Result<bool> {
    *total_bytes = total_bytes.saturating_add(chunk.len());
    if *total_bytes > MAX_SSE_STREAM_BYTES {
        anyhow::bail!("LLM SSE stream exceeded maximum total size limit (64 MB)");
    }
    state.needs_stdout_flush = false;
    let mut slice = chunk;
    let mut stream_done = false;

    while let Some(nl) = slice.iter().position(|&b| b == b'\n') {
        if line_buf.len().saturating_add(nl) > MAX_SSE_LINE_BYTES {
            anyhow::bail!("LLM SSE stream exceeded maximum line buffer limit (1 MB)");
        }
        let line = if line_buf.is_empty() {
            &slice[..nl]
        } else {
            line_buf.extend_from_slice(&slice[..nl]);
            line_buf.as_slice()
        };
        let stop = state.process_line(line, pb, spinner_label, mode);
        line_buf.clear();
        slice = &slice[nl + 1..];
        if stop {
            stream_done = true;
            break;
        }
    }
    if !stream_done && !slice.is_empty() {
        if line_buf.len().saturating_add(slice.len()) > MAX_SSE_LINE_BYTES {
            anyhow::bail!("LLM SSE stream exceeded maximum line buffer limit (1 MB)");
        }
        line_buf.extend_from_slice(slice);
    }
    if state.needs_stdout_flush {
        let _ = io::stdout().flush();
    }
    Ok(stream_done)
}

pub(crate) async fn read_non_streaming_output(
    response: reqwest::Response,
    pb: &crate::ui::ProgressBar,
    done_label: &str,
    start_time: Instant,
) -> Result<LlmOutput> {
    let bytes = crate::scraper::read_response_bytes_limited(response, MAX_HTTP_RESPONSE_BYTES)
        .await
        .context("Failed to read LLM response")?;
    let completion: ChatCompletionResponse<'_> =
        serde_json::from_slice(&bytes).context("Failed to parse LLM JSON response")?;
    if let Some(err) = completion.error {
        anyhow::bail!("LLM returned error: {}", err.into_sanitized_message());
    }
    let choice = completion
        .choices
        .first()
        .context("LLM returned empty choices")?;
    Ui::finish_spinner(pb, done_label);

    let mut state = SseStreamState::default();
    let hidden_pb = crate::ui::ProgressBar::hidden();
    state.process_delta_parts(
        choice.message.reasoning_content.as_deref(),
        choice.message.content.as_deref(),
        &hidden_pb,
        "",
        StreamMode::Buffered,
    );
    state.finish_stream(&hidden_pb, "", StreamMode::Buffered);
    state.truncated = choice.finish_reason.as_deref() == Some("length");
    let warning = build_truncation_warning(state.truncated, completion.usage.as_ref());
    Ok(state.into_output(
        start_time.elapsed(),
        false,
        completion.usage,
        warning,
        false,
    ))
}

pub(crate) async fn drive_sse_stream(
    mut response: reqwest::Response,
    pb: &crate::ui::ProgressBar,
    spinner_label: &str,
    done_label: &str,
    mode: StreamMode<'_>,
    start_time: Instant,
    show_thinking: bool,
) -> Result<LlmOutput> {
    let mut state = SseStreamState::new(start_time, show_thinking);
    let mut guard = StreamGuard {
        state: &mut state,
        pb,
        active: true,
    };
    let state_ref = &mut *guard.state;
    let mut line_buf = Vec::with_capacity(512);
    let (mut total_bytes, mut stream_done) = (0usize, false);
    while !stream_done {
        let Some(chunk) = response.chunk().await.context("Error reading LLM stream")? else {
            break;
        };
        stream_done = feed_sse_chunk(
            state_ref,
            &mut line_buf,
            &mut total_bytes,
            chunk.as_ref(),
            pb,
            spinner_label,
            mode,
        )?;
    }

    if !stream_done && !line_buf.is_empty() {
        let _ = state_ref.process_line(&line_buf, pb, spinner_label, mode);
    }
    if let Some(err) = state_ref.upstream_error.take() {
        anyhow::bail!("LLM stream returned error: {err}");
    }
    if !state_ref.saw_done && !state_ref.saw_finish_reason {
        if state_ref.content_buf.is_empty() && state_ref.reasoning_buf.is_empty() {
            anyhow::bail!("LLM SSE stream ended unexpectedly without output or [DONE]");
        }
        state_ref.truncated = true;
    }

    guard.active = false;
    drop(guard);
    state.finish_stream(pb, spinner_label, mode);
    state.flush_renderer();

    let streamed_to_stdout = matches!(mode, StreamMode::Stdout { .. }) && state.started_visible;
    if streamed_to_stdout {
        println!("\n");
    } else {
        pb.finish_and_clear();
    }
    if !done_label.trim().is_empty() {
        Ui::success_with_elapsed(done_label, start_time.elapsed());
    }

    let warning = build_truncation_warning(state.truncated, state.last_usage.as_ref());
    let usage = state.last_usage;
    Ok(state.into_output(
        start_time.elapsed(),
        streamed_to_stdout,
        usage,
        warning,
        true,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chat_completion_request_omits_temperature() {
        let msgs = [RequestMessage {
            role: "user",
            content: "hi",
        }];
        let req = ChatCompletionRequest {
            model: "test-model",
            messages: &msgs,
            max_tokens: 128,
            stream: true,
            stream_options: None,
        };
        let json = serde_json::to_value(&req).unwrap();
        assert!(json.get("temperature").is_none());
    }

    #[test]
    fn test_sse_stream_lifecycle_leading_ws_think_error_and_ping_cap() {
        let mut state = SseStreamState::default();
        let pb = crate::ui::ProgressBar::hidden();
        let feed =
            |st: &mut SseStreamState, b: &[u8]| st.process_line(b, &pb, "T", StreamMode::Buffered);

        // Leading whitespace before `<think>` must NOT disable think-tag detection
        for line in [
            br#"data: {"choices":[{"delta":{"content":"\n  "}}]}"#.as_slice(),
            br#"data: {"choices":[{"delta":{"content":"<thi"}}]}"#,
            br#"data: {"choices":[{"delta":{"content":"nk>Step 1 & done</th"}}]}"#,
            br#"data: {"choices":[{"delta":{"content":"ink>Hello "}}]}"#,
            br#"data: {"choices":[{"delta":{"content":"World!"}}]}"#,
            br#"data: {"choices":[{"finish_reason":"length","delta":{}}],"usage":{"prompt_tokens":10,"completion_tokens":20,"total_tokens":30}}"#,
        ] {
            assert!(!feed(&mut state, line));
        }
        assert!(feed(&mut state, b"data: [DONE]"));
        assert!(!feed(&mut state, b": ping"));
        assert!(!feed(&mut state, b"data: {bad json"));

        state.finish_stream(&pb, "T", StreamMode::Buffered);
        assert_eq!(state.reasoning_buf, "Step 1 & done");
        assert_eq!(state.content_buf, "Hello World!");
        assert!(state.truncated && state.saw_done && state.saw_finish_reason);

        // `<think>` appearing after visible content in the same delta stays literal content
        let mut mid = SseStreamState::default();
        assert!(!feed(
            &mut mid,
            br#"data: {"choices":[{"delta":{"content":"Say <think>x</think>"}}]}"#
        ));
        mid.finish_stream(&pb, "T", StreamMode::Buffered);
        assert_eq!(mid.content_buf, "Say <think>x</think>");
        assert!(mid.reasoning_buf.is_empty());

        let event = serde_json::to_value(JsonStreamEvent {
            kind: "thinking",
            text: "plan",
        })
        .unwrap();
        assert_eq!(
            event,
            serde_json::json!({"type": "thinking", "text": "plan"})
        );

        let mut js_state = SseStreamState::default();
        assert!(!js_state.process_line(
            br#"data: {"choices":[{"delta":{"reasoning":"r","content":"hi"}}]}"#,
            &pb,
            "",
            StreamMode::JsonLines,
        ));
        js_state.finish_stream(&pb, "", StreamMode::JsonLines);
        assert_eq!(js_state.reasoning_buf, "r");
        assert_eq!(js_state.content_buf, "hi");

        let mut err_state = SseStreamState::default();
        assert!(feed(
            &mut err_state,
            br#"data: {"error":{"message":"Context full"}}"#
        ));
        assert_eq!(err_state.upstream_error.as_deref(), Some("Context full"));

        // Infinite ping flood stops at MAX_SSE_IGNORED_LINES
        let mut ping_state = SseStreamState::default();
        for _ in 0..MAX_SSE_IGNORED_LINES {
            assert!(!feed(&mut ping_state, b": ping"));
        }
        assert!(feed(&mut ping_state, b": ping"));
        assert!(ping_state.upstream_error.is_some());
    }

    #[test]
    fn test_extract_reasoning_step() {
        let trace = "Thinking:\n\n1.  **Analyze the Request:**\n    *   **Topic:** Nvidia\n";
        assert_eq!(
            extract_reasoning_step(trace).as_deref(),
            Some("Analyze the Request")
        );
        assert_eq!(
            extract_reasoning_step("### 2. Comparing the US and LLM Stories\nBody").as_deref(),
            Some("2. Comparing the US and LLM Stories")
        );
        assert_eq!(extract_reasoning_step("### Halfway"), None);
        assert_eq!(extract_reasoning_step("**Unclosed"), None);
        assert_eq!(extract_reasoning_step("Mentions **Nvidia** inline."), None);
    }

    #[test]
    fn test_sse_stream_state_bounds_reasoning_and_content() {
        let pb = crate::ui::ProgressBar::hidden();
        let huge = "R".repeat(MAX_CONTENT_BUFFER_BYTES + 1024);

        for (field, prefix, check_content) in [
            ("reasoning_content", "", false),
            ("content", "<think>", false),
            ("content", "<think>short</think>", true),
        ] {
            let mut state = SseStreamState::default();
            let payload =
                format!(r#"data: {{"choices":[{{"delta":{{"{field}":"{prefix}{huge}"}}}}]}}"#);
            assert!(state.process_line(payload.as_bytes(), &pb, "", StreamMode::Buffered));
            assert!(state.truncated);
            let buf_len = if check_content {
                state.content_buf.len()
            } else {
                state.reasoning_buf.len()
            };
            assert!(buf_len <= MAX_CONTENT_BUFFER_BYTES);
        }
    }

    #[test]
    fn test_feed_sse_chunk_framing_bounds_and_reasoning_alias() {
        fn feed(
            st: &mut SseStreamState,
            buf: &mut Vec<u8>,
            tot: &mut usize,
            c: &[u8],
        ) -> Result<bool> {
            let pb = crate::ui::ProgressBar::hidden();
            feed_sse_chunk(st, buf, tot, c, &pb, "", StreamMode::Buffered)
        }
        let (mut st, mut buf, mut tot) = (SseStreamState::default(), Vec::new(), 0usize);
        let part1 = br#"data: {"choices":[{"delta":{"reasoning":"plan ","content":"Hi"#;
        assert!(!feed(&mut st, &mut buf, &mut tot, part1).unwrap());
        assert!(feed(&mut st, &mut buf, &mut tot, b"\"}}]}\ndata: [DONE]\n").unwrap());
        assert!(st.saw_done && st.content_buf == "Hi" && st.reasoning_buf == "plan ");

        let non_stream: ChatCompletionResponse<'_> = serde_json::from_str(
            r#"{"choices":[{"message":{"reasoning":"step","content":"ok"}}]}"#,
        )
        .unwrap();
        assert_eq!(
            non_stream.choices[0].message.reasoning_content.as_deref(),
            Some("step")
        );

        let huge = vec![b'a'; MAX_SSE_LINE_BYTES + 1];
        assert!(
            feed(
                &mut SseStreamState::default(),
                &mut Vec::new(),
                &mut 0,
                &huge
            )
            .is_err()
        );
        let mut cap = MAX_SSE_STREAM_BYTES;
        assert!(
            feed(
                &mut SseStreamState::default(),
                &mut Vec::new(),
                &mut cap,
                b"x"
            )
            .is_err()
        );
    }
}
