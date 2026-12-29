use anyhow::Result;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use std::fmt::Write as _;
use std::io::{IsTerminal, Stdout, Write, stdin, stdout};
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cache::Cache;
use crate::render;
use crate::storage::db::{Database, LibraryItem};
use crate::ui::terminal::{
    TermToken, fit_prefix_cols, is_bidi_control, next_term_token, update_sgr, visible_width,
    wrap_terminal_text,
};

const MAX_FILTER_QUERY_BYTES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusPane {
    List,
    Preview,
}

struct PreviewCache {
    item_id: i64,
    width: usize,
    wrapped: String,
    line_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TargetFilter(usize);

impl TargetFilter {
    const ALL: Self = Self(0);

    fn next(self) -> Self {
        Self((self.0 + 1) % (render::TARGET_TYPES.len() + 1))
    }

    fn label(self) -> &'static str {
        self.0
            .checked_sub(1)
            .and_then(|i| render::TARGET_TYPES.get(i))
            .map_or("All", |&(_, _, _, plural)| plural)
    }

    fn matches(self, target_type: &str) -> bool {
        self.0
            .checked_sub(1)
            .and_then(|i| render::TARGET_TYPES.get(i))
            .is_none_or(|&(key, ..)| target_type == key)
    }
}

struct AppState {
    items: Vec<LibraryItem>,
    filtered_indices: Vec<usize>,
    selected: Option<usize>,
    list_offset: usize,
    scroll_offset: u16,
    filter_query: String,
    target_filter: TargetFilter,
    is_filtering: bool,
    focus: FocusPane,
    pending_delete: Option<i64>,
    status_message: Option<(String, Instant)>,
    views_dir: PathBuf,
    preview_cache: Option<PreviewCache>,
}

impl AppState {
    fn new(mut items: Vec<LibraryItem>, views_dir: PathBuf) -> Self {
        for item in &mut items {
            let meta = &mut item.meta;
            for field in [
                &mut meta.title,
                &mut meta.model,
                &mut meta.style,
                &mut meta.created_at,
            ] {
                *field = crate::ui::sanitize_title(field);
            }
            for opt in [&mut meta.author, &mut meta.url].into_iter().flatten() {
                *opt = crate::ui::sanitize_title(opt);
            }
            for tag in &mut meta.tags {
                *tag = crate::ui::sanitize_title(tag);
            }
            item.summary = crate::ui::sanitize_terminal_text(&item.summary).into_owned();
        }

        let indices: Vec<usize> = (0..items.len()).collect();
        let selected = (!indices.is_empty()).then_some(0);
        Self {
            items,
            filtered_indices: indices,
            selected,
            list_offset: 0,
            scroll_offset: 0,
            filter_query: String::new(),
            target_filter: TargetFilter::ALL,
            is_filtering: false,
            focus: FocusPane::List,
            pending_delete: None,
            status_message: None,
            views_dir,
            preview_cache: None,
        }
    }

    fn apply_filter(&mut self) {
        let q = self.filter_query.trim();
        self.filtered_indices.clear();
        for (idx, item) in self.items.iter().enumerate() {
            if self.target_filter.matches(&item.target_type)
                && (q.is_empty() || item.matches_query(q))
            {
                self.filtered_indices.push(idx);
            }
        }
        self.selected = (!self.filtered_indices.is_empty()).then_some(0);
        self.list_offset = 0;
        self.scroll_offset = 0;
    }

    fn selected_idx(&self) -> Option<usize> {
        self.selected
            .and_then(|sel| self.filtered_indices.get(sel).copied())
    }

    fn selected_item(&self) -> Option<&LibraryItem> {
        self.selected_idx().and_then(|idx| self.items.get(idx))
    }

    fn ensure_preview_wrapped(&mut self, item_idx: usize, width: usize) -> (&str, usize) {
        let item = &self.items[item_idx];
        let cache = match self.preview_cache.take() {
            Some(c) if c.item_id == item.id && c.width == width => c,
            _ => {
                let rendered = super::markdown::render_markdown_presanitized(&item.summary);
                let wrapped = wrap_terminal_text(&rendered, width);
                let line_count = wrapped.lines().count();
                PreviewCache {
                    item_id: item.id,
                    width,
                    wrapped,
                    line_count,
                }
            }
        };
        let cache = self.preview_cache.insert(cache);
        (&cache.wrapped, cache.line_count)
    }

    fn step_selection(&mut self, forward: bool) {
        let len = self.filtered_indices.len();
        if len == 0 {
            return;
        }
        let current = self.selected.unwrap_or(0);
        let next = if forward {
            (current + 1) % len
        } else if current > 0 {
            current - 1
        } else {
            len - 1
        };
        self.selected = Some(next);
        self.scroll_offset = 0;
    }

    fn set_status(&mut self, msg: impl AsRef<str>) {
        self.status_message = Some((crate::ui::sanitize_title(msg.as_ref()), Instant::now()));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TuiAction {
    #[default]
    Exit,
    Ask {
        id: i64,
    },
}

static RAW_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_ONCE: Once = Once::new();

fn restore_terminal() {
    if RAW_MODE_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let mut out = stdout();
        let _ = execute!(out, LeaveAlternateScreen, cursor::Show);
    }
}

struct TerminalSessionGuard;

impl TerminalSessionGuard {
    fn new() -> Result<Self> {
        PANIC_HOOK_ONCE.call_once(|| {
            let prev = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal();
                prev(info);
            }));
        });
        enable_raw_mode()?;
        RAW_MODE_ACTIVE.store(true, Ordering::SeqCst);
        let guard = Self;
        let mut out = stdout();
        execute!(out, EnterAlternateScreen, cursor::Hide)?;
        Ok(guard)
    }
}

impl Drop for TerminalSessionGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub(crate) fn run_tui(db: &Database, cache: &Cache) -> Result<TuiAction> {
    if !stdin().is_terminal() || !stdout().is_terminal() {
        anyhow::bail!("Interactive library TUI requires a terminal (TTY)");
    }
    let items = db.get_all_library_items()?;
    let _guard = TerminalSessionGuard::new()?;
    let mut out = stdout();
    let mut state = AppState::new(items, cache.views_dir());
    run_loop(&mut out, &mut state, db)
}

enum KeyOutcome {
    Continue,
    Done(TuiAction),
}

fn handle_key_event(
    key: KeyEvent,
    state: &mut AppState,
    mut delete_item: impl FnMut(i64) -> bool,
) -> KeyOutcome {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('c') | KeyCode::Char('d') | KeyCode::Char('q') => {
                return KeyOutcome::Done(TuiAction::Exit);
            }
            KeyCode::Char('u') if state.is_filtering => {
                state.filter_query.clear();
                state.apply_filter();
            }
            _ => {}
        }
        return KeyOutcome::Continue;
    }

    if let Some(target_id) = state.pending_delete.take() {
        if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('d')) {
            let title = state
                .items
                .iter()
                .find(|it| it.id == target_id)
                .map(|it| it.title.clone())
                .unwrap_or_else(|| format!("#{target_id}"));
            if delete_item(target_id) {
                if let Some(pos) = state.items.iter().position(|it| it.id == target_id) {
                    state.items.remove(pos);
                }
                state.preview_cache = None;
                state.apply_filter();
                state.set_status(format!("✓ Deleted '{title}'"));
            } else {
                state.set_status("⚠ Failed to delete item from database");
            }
        } else {
            state.set_status("Delete cancelled");
        }
        return KeyOutcome::Continue;
    }

    if state.is_filtering {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => state.is_filtering = false,
            KeyCode::Backspace => {
                state.filter_query.pop();
                state.apply_filter();
            }
            KeyCode::Char(c)
                if !c.is_control()
                    && !is_bidi_control(c)
                    && state.filter_query.len() + c.len_utf8() <= MAX_FILTER_QUERY_BYTES =>
            {
                state.filter_query.push(c);
                state.apply_filter();
            }
            _ => {}
        }
        return KeyOutcome::Continue;
    }

    match key.code {
        KeyCode::Char('q') => return KeyOutcome::Done(TuiAction::Exit),
        KeyCode::Esc => {
            if !state.filter_query.is_empty() {
                state.filter_query.clear();
                state.apply_filter();
                state.set_status("Filter cleared");
            } else if state.target_filter != TargetFilter::ALL {
                state.target_filter = TargetFilter::ALL;
                state.apply_filter();
                state.set_status("Filter: All");
            } else {
                return KeyOutcome::Done(TuiAction::Exit);
            }
        }
        KeyCode::Char('f') => {
            state.target_filter = state.target_filter.next();
            state.apply_filter();
            state.set_status(format!("Filter: {}", state.target_filter.label()));
        }
        KeyCode::Char('a') => {
            if let Some(item) = state.selected_item() {
                return KeyOutcome::Done(TuiAction::Ask { id: item.id });
            }
        }
        KeyCode::Char('/') => state.is_filtering = true,
        KeyCode::Tab => {
            state.focus = match state.focus {
                FocusPane::List => FocusPane::Preview,
                FocusPane::Preview => FocusPane::List,
            };
        }
        KeyCode::Up | KeyCode::Char('k') => match state.focus {
            FocusPane::List => state.step_selection(false),
            FocusPane::Preview => {
                state.scroll_offset = state.scroll_offset.saturating_sub(2);
            }
        },
        KeyCode::Down | KeyCode::Char('j') => match state.focus {
            FocusPane::List => state.step_selection(true),
            FocusPane::Preview => {
                state.scroll_offset = state.scroll_offset.saturating_add(2);
            }
        },
        KeyCode::PageUp | KeyCode::Char('K') => {
            state.scroll_offset = state.scroll_offset.saturating_sub(10);
        }
        KeyCode::PageDown | KeyCode::Char('J') => {
            state.scroll_offset = state.scroll_offset.saturating_add(10);
        }
        KeyCode::Char('y') | KeyCode::Char('c') => {
            if let Some(item) = state.selected_item() {
                if copy_to_clipboard(&item.summary).is_ok() {
                    state.set_status("✓ Summary copied to clipboard");
                } else {
                    state.set_status("⚠ Clipboard unavailable");
                }
            }
        }
        KeyCode::Enter | KeyCode::Char('b') => {
            if let Some(item) = state.selected_item() {
                let files = render::ensure_view_files_unique(
                    &state.views_dir,
                    &item.title,
                    &item.summary,
                    item.url.as_deref(),
                    item.reasoning.as_deref(),
                    false,
                );
                match files {
                    Ok(files) => {
                        if render::open_in_browser(&files.html_path).is_ok() {
                            state.set_status(format!("✓ Opened {}", item.title));
                        } else {
                            state.set_status("⚠ Could not open default browser");
                        }
                    }
                    Err(err) => state.set_status(format!("⚠ Failed to write view: {err}")),
                }
            }
        }
        KeyCode::Char('d') => {
            if let Some((id, title)) = state
                .selected_item()
                .map(|item| (item.id, item.title.clone()))
            {
                state.pending_delete = Some(id);
                state.set_status(format!(
                    "Delete '{title}'? Press [y]/[d] to confirm, any other key to cancel"
                ));
            }
        }
        _ => {}
    }

    KeyOutcome::Continue
}

fn run_loop(out: &mut Stdout, state: &mut AppState, db: &Database) -> Result<TuiAction> {
    let mut needs_redraw = true;
    loop {
        if needs_redraw {
            let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
            let frame = render_frame(cols as usize, rows as usize, state);
            out.write_all(frame.as_bytes())?;
            out.flush()?;
            needs_redraw = false;
        }

        // Keep confirmation prompts visible indefinitely and block with zero CPU when idle.
        let maybe_event = match (&state.status_message, state.pending_delete) {
            (Some((_, created)), None) => {
                let remaining = Duration::from_secs(3).saturating_sub(created.elapsed());
                if remaining.is_zero() {
                    state.status_message = None;
                    needs_redraw = true;
                    continue;
                }
                if event::poll(remaining)? {
                    Some(event::read()?)
                } else {
                    state.status_message = None;
                    needs_redraw = true;
                    None
                }
            }
            _ => Some(event::read()?),
        };

        if let Some(ev) = maybe_event {
            match ev {
                Event::Resize(_, _) => needs_redraw = true,
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    needs_redraw = true;
                    if let KeyOutcome::Done(action) =
                        handle_key_event(key, state, |id| db.delete_library_item(id).is_ok())
                    {
                        return Ok(action);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Formats `text` (preserving CSI SGR escapes) to fit cleanly within `max_cols` display columns,
/// truncating with `…` on overflow, padding trailing spaces, and resetting styles at line end.
fn fit_padded_line(text: &str, max_cols: usize, row_bg: Option<&str>) -> String {
    let mut out = String::with_capacity(text.len() + max_cols + 16);
    if max_cols == 0 {
        return out;
    }
    let mut active_sgr = String::new();
    if let Some(bg) = row_bg {
        out.push_str(bg);
        active_sgr.push_str(bg);
    }

    let mut i = 0;
    let mut col = 0;
    let mut trunc_byte_len = out.len();
    let mut trunc_col = 0;
    let mut trunc_has_sgr = !active_sgr.is_empty();
    let limit = max_cols.saturating_sub(1);
    let mut overflowed = false;

    while i < text.len() {
        let (step, tok) = next_term_token(text, i);
        match tok {
            TermToken::Csi { seq, is_sgr } => {
                if is_sgr {
                    out.push_str(seq);
                    update_sgr(&mut active_sgr, seq);
                    if active_sgr.is_empty()
                        && let Some(bg) = row_bg
                    {
                        out.push_str(bg);
                        active_sgr.push_str(bg);
                    }
                }
                i += step;
            }
            TermToken::Char { ch, width: cw } => {
                if col + cw <= max_cols {
                    if ch == '\t' {
                        out.push_str("  ");
                    } else {
                        out.push(ch);
                    }
                    col += cw;
                    if col <= limit {
                        trunc_byte_len = out.len();
                        trunc_col = col;
                        trunc_has_sgr = !active_sgr.is_empty();
                    }
                    i += step;
                } else if ch.is_whitespace() && visible_width(&text[i..], false) == 0 {
                    break;
                } else {
                    overflowed = true;
                    break;
                }
            }
        }
    }

    if overflowed {
        out.truncate(trunc_byte_len);
        out.push('…');
        col = trunc_col + 1;
    }

    out.extend(std::iter::repeat_n(' ', max_cols.saturating_sub(col)));
    if if overflowed {
        trunc_has_sgr
    } else {
        !active_sgr.is_empty()
    } {
        out.push_str("\x1b[0m");
    }
    out
}

fn render_box<S: AsRef<str>>(
    width: usize,
    height: usize,
    title: &str,
    border_ansi: &str,
    rows: impl IntoIterator<Item = (S, Option<&'static str>)>,
) -> Vec<String> {
    let mut lines = Vec::with_capacity(height);
    if width < 2 || height < 2 {
        return lines;
    }
    let inner_w = width - 2;
    let inner_h = height - 2;

    let mut top = String::with_capacity(width * 2);
    top.push_str(border_ansi);
    top.push('┌');
    let (title_end, title_cols) = fit_prefix_cols(title, inner_w);
    top.push_str(&title[..title_end]);
    top.extend(std::iter::repeat_n('─', inner_w.saturating_sub(title_cols)));
    top.push_str("┐\x1b[0m");
    lines.push(top);

    let mut row_iter = rows.into_iter();
    for _ in 0..inner_h {
        let (content, bg) = row_iter
            .next()
            .map_or((None, None), |(s, bg)| (Some(s), bg));
        let padded = fit_padded_line(content.as_ref().map_or("", S::as_ref), inner_w, bg);
        lines.push(format!(
            "{border_ansi}│\x1b[0m{padded}{border_ansi}│\x1b[0m"
        ));
    }

    let mut bottom = String::with_capacity(width * 2);
    bottom.push_str(border_ansi);
    bottom.push('└');
    bottom.extend(std::iter::repeat_n('─', inner_w));
    bottom.push_str("┘\x1b[0m");
    lines.push(bottom);
    lines
}

fn render_frame(cols: usize, rows: usize, state: &mut AppState) -> String {
    let mut frame = String::with_capacity(cols * rows * 2);
    if cols < 24 || rows < 12 {
        for r in 0..rows {
            let msg = if r == 0 {
                "Terminal too small (min 24x12)"
            } else {
                ""
            };
            let _ = write!(
                frame,
                "\x1b[{};1H{}",
                r + 1,
                fit_padded_line(msg, cols, None)
            );
        }
        return frame;
    }

    const CYAN: &str = "\x1b[36m";
    const DARK: &str = "\x1b[90m";

    let header_line = format!(
        "\x1b[1;30;46m srz \x1b[0;1;36m Library Explorer \x1b[0;90m({}/{} summaries)\x1b[0m",
        state.filtered_indices.len(),
        state.items.len()
    );
    let header_rows = render_box(cols, 3, "", DARK, [(&header_line, None)]);

    let main_h = rows - 4;
    let left_w = (cols * 38 / 100).max(16).min(cols.saturating_sub(18));
    let right_w = cols - left_w;

    let search_title = if state.is_filtering {
        " Search (Type to filter, Enter/Esc to finish) "
    } else {
        " Search (Press '/' to filter) "
    };
    let search_border = if state.is_filtering { "\x1b[33m" } else { DARK };
    let search_body = if state.filter_query.is_empty() && !state.is_filtering {
        "\x1b[90mAll items\x1b[0m".to_string()
    } else if state.is_filtering {
        format!("\x1b[97m{}▌\x1b[0m", state.filter_query)
    } else {
        format!("\x1b[97m{}\x1b[0m", state.filter_query)
    };
    let search_rows = render_box(
        left_w,
        3,
        search_title,
        search_border,
        [(&search_body, None)],
    );

    let list_h = main_h.saturating_sub(3);
    let list_inner_h = list_h.saturating_sub(2);
    let visible_slots = (list_inner_h / 3).max(1);
    if let Some(sel) = state.selected {
        if sel < state.list_offset {
            state.list_offset = sel;
        } else if sel >= state.list_offset + visible_slots {
            state.list_offset = sel + 1 - visible_slots;
        }
    } else {
        state.list_offset = 0;
    }

    let mut list_owned: Vec<(String, Option<&'static str>)> = Vec::with_capacity(list_inner_h);
    let end = (state.list_offset + visible_slots).min(state.filtered_indices.len());
    for pos in state.list_offset..end {
        if let Some(item) = state
            .filtered_indices
            .get(pos)
            .and_then(|&idx| state.items.get(idx))
        {
            let is_sel = state.selected == Some(pos);
            let bg = is_sel.then_some("\x1b[44m");
            let prefix = if is_sel { "▶ " } else { "  " };
            let badge = render::target_badge(&item.target_type);
            let date = &item.created_at[..item.created_at.floor_char_boundary(10)];
            list_owned.push((
                format!("{prefix}\x1b[33m{badge} \x1b[1;97m{}\x1b[0m", item.title),
                bg,
            ));
            let tag_suffix = if item.tags.is_empty() {
                String::new()
            } else {
                format!(" \x1b[35m{}", render::format_tags(&item.tags))
            };
            list_owned.push((
                format!(
                    "    \x1b[32m[{}]\x1b[90m {date} • {} words{tag_suffix}\x1b[0m",
                    item.style, item.word_count
                ),
                bg,
            ));
            list_owned.push((String::new(), None));
        }
    }
    let list_border = if state.focus == FocusPane::List {
        CYAN
    } else {
        DARK
    };
    let list_title = if state.target_filter == TargetFilter::ALL {
        " Summaries ".to_string()
    } else {
        format!(" Summaries [{}] ", state.target_filter.label())
    };
    let list_rows = render_box(left_w, list_h, &list_title, list_border, list_owned);

    let meta_h = 7usize.min(main_h.saturating_sub(3));
    let preview_h = main_h.saturating_sub(meta_h);
    let preview_inner_w = right_w.saturating_sub(2).max(1);
    let preview_inner_h = preview_h.saturating_sub(2);

    let (meta_rows, preview_rows) = if let Some(item_idx) = state.selected_idx() {
        let item = &state.items[item_idx];
        let source = item
            .author
            .as_deref()
            .or(item.url.as_deref())
            .unwrap_or("N/A");
        let tokens = match (item.prompt_tokens, item.completion_tokens) {
            (Some(p), Some(c)) => format!(
                "{p} prompt + {c} comp = {} total",
                u64::from(p) + u64::from(c)
            ),
            _ => "N/A".to_string(),
        };
        let speed = item
            .tokens_per_second
            .map(|tps| format!("{tps:.1} tok/s"))
            .unwrap_or_else(|| "N/A".to_string());
        let tags_line = if item.tags.is_empty() {
            String::new()
        } else {
            format!(
                "  \x1b[36mTags: \x1b[35m{}",
                render::format_tags(&item.tags)
            )
        };
        let meta_owned = [
            format!("\x1b[36mTitle:     \x1b[1;97m{}\x1b[0m", item.title),
            format!("\x1b[36mSource:    \x1b[90m{source}\x1b[0m"),
            format!(
                "\x1b[36mModel:     \x1b[33m{}  \x1b[36mStyle: \x1b[32m{}\x1b[0m",
                item.model, item.style
            ),
            format!("\x1b[36mTokens:    \x1b[97m{tokens}  \x1b[36mSpeed: \x1b[33m{speed}\x1b[0m"),
            format!(
                "\x1b[36mGenerated: \x1b[90m{}{tags_line}\x1b[0m",
                item.created_at
            ),
        ];
        let meta_box = render_box(
            right_w,
            meta_h,
            " Telemetry & Details ",
            DARK,
            meta_owned.into_iter().map(|s| (s, None)),
        );

        let focus = state.focus;
        let requested_scroll = state.scroll_offset as usize;
        let (preview_box, clamped_scroll) = {
            let (wrapped, line_count) = state.ensure_preview_wrapped(item_idx, preview_inner_w);
            let max_scroll = line_count.saturating_sub(preview_inner_h);
            let scroll = requested_scroll.min(max_scroll);
            let preview_border = if focus == FocusPane::Preview {
                CYAN
            } else {
                DARK
            };
            (
                render_box(
                    right_w,
                    preview_h,
                    " Summary Content (Tab to focus, J/K to scroll) ",
                    preview_border,
                    wrapped
                        .lines()
                        .skip(scroll)
                        .take(preview_inner_h)
                        .map(|l| (l, None)),
                ),
                scroll,
            )
        };
        state.scroll_offset = clamped_scroll.min(u16::MAX as usize) as u16;
        (meta_box, preview_box)
    } else {
        let meta_box = render_box(
            right_w,
            meta_h,
            " Telemetry & Details ",
            DARK,
            std::iter::empty::<(&str, Option<&'static str>)>(),
        );
        let preview_box = render_box(
            right_w,
            preview_h,
            " Summary Content ",
            DARK,
            [("No summary selected or library is empty.", None)],
        );
        (meta_box, preview_box)
    };

    let footer_raw = if let Some((msg, _)) = &state.status_message {
        let bg = if state.pending_delete.is_some() {
            "43"
        } else {
            "42"
        };
        format!("\x1b[1;30;{bg}m {msg} \x1b[0m")
    } else {
        "\x1b[36m [↑/↓/j/k]\x1b[0m Nav \x1b[36m[/]\x1b[0m Search \x1b[36m[f]\x1b[0m Type \x1b[36m[Tab]\x1b[0m Focus \x1b[36m[a]\x1b[0m Ask \x1b[36m[Enter/b]\x1b[0m Open \x1b[36m[y]\x1b[0m Copy \x1b[36m[d]\x1b[0m Del \x1b[36m[q]\x1b[0m Quit ".to_string()
    };
    let footer_line = fit_padded_line(&footer_raw, cols, None);

    for (idx, line) in header_rows.into_iter().enumerate() {
        let _ = write!(frame, "\x1b[{};1H{line}", idx + 1);
    }
    let left_all = search_rows.into_iter().chain(list_rows);
    let right_all = meta_rows.into_iter().chain(preview_rows);
    for (idx, (l, r)) in left_all.zip(right_all).enumerate() {
        let _ = write!(frame, "\x1b[{};1H{l}{r}", idx + 4);
    }
    let _ = write!(frame, "\x1b[{rows};1H{footer_line}");
    frame
}

fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        super::terminal::pipe_to_command("/usr/bin/pbcopy", &[], None, text, false, true, true)
    }

    #[cfg(target_os = "windows")]
    {
        let clip = crate::fs_util::system_root_bin("clip.exe");
        super::terminal::pipe_to_command(
            &clip.to_string_lossy(),
            &[],
            None,
            text,
            false,
            true,
            true,
        )
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        for (cmd, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            if super::terminal::pipe_to_command(cmd, args, None, text, false, true, true).is_ok() {
                return Ok(());
            }
        }
        Err(std::io::Error::other(
            "No clipboard tool found (tried wl-copy, xclip, xsel)",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(id: i64, target_type: &str, title: &str, summary: &str) -> LibraryItem {
        LibraryItem {
            meta: crate::db::HistoryEntry {
                id,
                target_type: target_type.into(),
                title: title.into(),
                author: Some("Author\u{202E}\x1b]0;t\x07".into()),
                url: Some("https://example.com/\x1b[2Ja\nb".into()),
                style: "concise\r\n".into(),
                model: "gemma\x07".into(),
                word_count: 500,
                prompt_tokens: None,
                completion_tokens: None,
                duration_ms: 100,
                tokens_per_second: None,
                created_at: "2026-10-28 12:00".into(),
                tags: Vec::new(),
            },
            summary: summary.into(),
            reasoning: None,
        }
    }

    #[test]
    fn test_app_state_sanitization_filter_and_ctrl_keys() {
        let mut dirty = make_item(
            1,
            "web",
            "\x1b[31mRed Title\x1b[0m\nSecond",
            "Malicious \x1b[31;1mANSI\x1b[0m and \u{202E}BiDi",
        );
        dirty.meta.tags = vec!["rust".into()];
        let dune = make_item(2, "book", "Dune", "Spice and sandworms on Arrakis");
        let mut state = AppState::new(vec![dirty, dune], PathBuf::from("/tmp"));

        assert_eq!(state.items[0].title, "Red Title Second");
        assert!(!state.items[0].author.as_ref().unwrap().contains('\u{202E}'));
        assert!(!state.items[0].url.as_ref().unwrap().contains('\n'));
        assert!(!state.items[0].summary.contains("\x1b[31;1m"));
        assert!(!state.items[0].summary.contains('\u{202E}'));
        assert_eq!(state.items[0].style, "concise");

        for (q, expected) in [
            ("arrakis", Some("Dune")),
            ("#rust", Some("Red Title Second")),
            ("missing", None),
        ] {
            state.filter_query = q.into();
            state.apply_filter();
            assert_eq!(state.selected_item().map(|i| i.title.as_str()), expected);
        }

        state.filter_query.clear();
        state.apply_filter();
        handle_key_event(KeyEvent::from(KeyCode::Char('f')), &mut state, |_| true);
        assert_eq!(state.target_filter.label(), "Books");
        assert_eq!(state.filtered_indices.len(), 1);
        handle_key_event(KeyEvent::from(KeyCode::Char('f')), &mut state, |_| true);
        assert_eq!(state.target_filter.label(), "Web");
        assert_eq!(state.filtered_indices.len(), 1);
        handle_key_event(KeyEvent::from(KeyCode::Esc), &mut state, |_| true);
        assert_eq!(state.target_filter, TargetFilter::ALL);
        assert_eq!(state.filtered_indices.len(), 2);
        state.filter_query = "missing".into();
        state.apply_filter();

        for ch in ['c', 'd'] {
            let ev = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL);
            assert!(matches!(
                handle_key_event(ev, &mut state, |_| true),
                KeyOutcome::Done(TuiAction::Exit)
            ));
        }
        state.is_filtering = true;
        handle_key_event(
            KeyEvent::from(KeyCode::Char('\u{202E}')),
            &mut state,
            |_| true,
        );
        assert_eq!(state.filter_query, "missing");

        state.set_status("⚠ Failed: \x1b]0;evil\x07\n\u{202E}bad");
        assert_eq!(
            state.status_message.as_ref().map(|(m, _)| m.as_str()),
            Some("⚠ Failed: bad")
        );
    }

    #[test]
    fn test_render_frame_preview_cache_and_fit_padded_line() {
        let fitted = fit_padded_line("\x1b[36mHello 世界\x1b[0m", 8, None);
        assert!(fitted.ends_with("\x1b[0m") && fitted.contains('…'));

        assert_eq!(
            fit_padded_line("\x1b[36mHello\x1b[0m", 5, None),
            "\x1b[36mHello\x1b[0m"
        );
        let cut_before_reset = fit_padded_line("\x1b[36mHello\x1b[0m world", 6, None);
        assert!(cut_before_reset.ends_with("\x1b[0m"));

        let mut item = make_item(1, "book", "Dune", "**Arrakis**");
        item.meta.prompt_tokens = Some(u32::MAX);
        item.meta.completion_tokens = Some(u32::MAX);
        let mut state = AppState::new(vec![item], PathBuf::from("/tmp"));
        let frame = render_frame(140, 30, &mut state);
        assert!(
            frame.contains("Library Explorer")
                && frame.contains("Dune")
                && frame.contains("Arrakis")
                && frame.contains("8589934590 total")
        );
        assert!(state.preview_cache.as_ref().is_some_and(|c| c.item_id == 1));
        assert!(render_frame(20, 10, &mut state).contains("Terminal too small"));
    }

    #[test]
    fn test_tui_two_step_delete_confirmation() {
        let mut state = AppState::new(
            vec![
                make_item(1, "book", "Dune", "Arrakis"),
                make_item(2, "web", "Rust", "Ownership"),
            ],
            PathBuf::from("/tmp"),
        );
        let deleted = std::cell::RefCell::new(Vec::new());
        let mut del = |id| {
            deleted.borrow_mut().push(id);
            true
        };

        // First `d` only arms confirmation; Esc cancels without exiting or deleting.
        assert!(matches!(
            handle_key_event(KeyEvent::from(KeyCode::Char('d')), &mut state, &mut del),
            KeyOutcome::Continue
        ));
        assert_eq!(state.pending_delete, Some(1));
        assert!(deleted.borrow().is_empty());
        assert!(matches!(
            handle_key_event(KeyEvent::from(KeyCode::Esc), &mut state, &mut del),
            KeyOutcome::Continue
        ));
        assert_eq!(state.pending_delete, None);
        assert!(deleted.borrow().is_empty());
        assert_eq!(state.items.len(), 2);

        // `d` then `y` deletes the armed item.
        handle_key_event(KeyEvent::from(KeyCode::Char('d')), &mut state, &mut del);
        handle_key_event(KeyEvent::from(KeyCode::Char('y')), &mut state, &mut del);
        assert_eq!(*deleted.borrow(), vec![1]);
        assert_eq!(
            state.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            vec![2]
        );

        // `d` then `d` also confirms deletion.
        handle_key_event(KeyEvent::from(KeyCode::Char('d')), &mut state, &mut del);
        handle_key_event(KeyEvent::from(KeyCode::Char('d')), &mut state, &mut del);
        assert_eq!(*deleted.borrow(), vec![1, 2]);
        assert!(state.items.is_empty());
    }
}
