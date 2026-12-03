use std::borrow::Cow;
use std::collections::HashMap;

use crate::chunker::{TextChunker, TokenizerKind};
use crate::system::text_util::is_stop_word;

const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;

#[inline]
fn bm25_idf(n_docs: usize, df: usize) -> f64 {
    if df == 0 {
        return 0.0;
    }
    (((n_docs.saturating_sub(df)) as f64 + 0.5) / (df as f64 + 0.5) + 1.0)
        .ln()
        .max(0.1)
}

fn for_each_word_token(text: &str, scratch: &mut String, mut f: impl FnMut(&str)) {
    for raw in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let tok = raw.trim_end_matches('_');
        if tok.is_empty() {
            continue;
        }
        scratch.clear();
        if tok.is_ascii() {
            scratch.push_str(tok);
            scratch.make_ascii_lowercase();
        } else {
            scratch.extend(tok.chars().flat_map(char::to_lowercase));
        }
        f(scratch.as_str());
    }
}

fn accumulate_bm25_postings(
    scores: &mut [f64],
    norm_lens: &[f64],
    n_docs: usize,
    df: usize,
    postings: &[(usize, usize)],
) {
    let idf = bm25_idf(n_docs, df);
    for &(seg_idx, tf_usize) in postings {
        let tf = tf_usize as f64;
        scores[seg_idx] += idf * (tf * (BM25_K1 + 1.0)) / (tf + BM25_K1 * norm_lens[seg_idx]);
    }
}

fn bm25_norm_lens(
    lengths: impl Iterator<Item = usize>,
    total_tokens: usize,
    n_docs: usize,
) -> Vec<f64> {
    let avgdl = (total_tokens as f64 / n_docs as f64).max(1.0);
    lengths
        .map(|len| 1.0 - BM25_B + BM25_B * (len as f64 / avgdl))
        .collect()
}

fn fit_assembled_to_budget<'a>(
    mut evictable: Vec<usize>,
    selected: &mut [bool],
    token_estimate: impl Fn(usize) -> usize,
    assemble: impl Fn(&[bool]) -> String,
    max_tokens: usize,
    tok_kind: TokenizerKind,
) -> Cow<'a, str> {
    let mut out = assemble(selected);
    let mut selected_count = selected.iter().filter(|&&s| s).count();
    loop {
        let cur_tokens = tok_kind.count_tokens(&out);
        if cur_tokens <= max_tokens {
            return Cow::Owned(out);
        }
        if selected_count <= 1 || evictable.is_empty() {
            return Cow::Owned(
                TextChunker::truncate_to_budget(&out, max_tokens, tok_kind).to_string(),
            );
        }
        let target_shed = cur_tokens.saturating_sub(max_tokens);
        let mut shed = 0usize;
        while selected_count > 1 && shed < target_shed {
            let Some(drop_idx) = evictable.pop() else {
                break;
            };
            if selected[drop_idx] {
                selected[drop_idx] = false;
                selected_count -= 1;
                shed = shed.saturating_add(token_estimate(drop_idx).max(1));
            }
        }
        out = assemble(selected);
    }
}

fn build_query_terms(question: &str) -> Option<HashMap<String, usize>> {
    let mut scratch = String::with_capacity(32);
    let mut all_terms: HashMap<String, usize> = HashMap::new();
    let mut non_stop: HashMap<String, usize> = HashMap::new();
    for_each_word_token(question, &mut scratch, |tok| {
        if !all_terms.contains_key(tok) {
            let id = all_terms.len();
            all_terms.insert(tok.to_string(), id);
        }
        if !is_stop_word(tok) && !non_stop.contains_key(tok) {
            let id = non_stop.len();
            non_stop.insert(tok.to_string(), id);
        }
    });
    if all_terms.is_empty() {
        None
    } else if non_stop.is_empty() {
        Some(all_terms)
    } else {
        Some(non_stop)
    }
}

fn score_chunks_bm25<'a>(
    chunks: impl Iterator<Item = (&'a str, usize)>,
    n_docs: usize,
    total_tokens: usize,
    term_index: &HashMap<String, usize>,
) -> Vec<f64> {
    let mut scratch = String::with_capacity(32);
    let mut term_postings: Vec<Vec<(usize, usize)>> = vec![Vec::new(); term_index.len()];
    let mut doc_counts = vec![0usize; term_index.len()];
    let mut lengths = Vec::with_capacity(n_docs);

    for (doc_idx, (chunk, tokens)) in chunks.enumerate() {
        lengths.push(tokens);
        doc_counts.fill(0);
        for_each_word_token(chunk, &mut scratch, |tok| {
            if let Some(&tid) = term_index.get(tok) {
                doc_counts[tid] += 1;
            }
        });
        for (tid, &tf) in doc_counts.iter().enumerate() {
            if tf > 0 {
                term_postings[tid].push((doc_idx, tf));
            }
        }
    }

    let mut scores = vec![0.0f64; n_docs];
    let norm_lens = bm25_norm_lens(lengths.into_iter(), total_tokens, n_docs);
    for postings in &term_postings {
        accumulate_bm25_postings(&mut scores, &norm_lens, n_docs, postings.len(), postings);
    }
    scores
}

/// Selects the most relevant sections of `content` when it exceeds `max_tokens` using BM25 ranking.
pub(crate) fn select_relevant_context_bm25<'a>(
    content: &'a str,
    question: Option<&str>,
    max_tokens: usize,
    tokenizer_kind: TokenizerKind,
) -> Cow<'a, str> {
    if max_tokens == 0 {
        return Cow::Borrowed("");
    }
    if tokenizer_kind.fits_within(content, max_tokens) {
        return Cow::Borrowed(content);
    }

    let Some(term_index) = question.and_then(build_query_terms) else {
        return compress_document_stratified(content, max_tokens, tokenizer_kind);
    };

    let max_chunk_cap = (max_tokens / 2).clamp(16, 2000);
    let chunk_size = (max_tokens / 8).clamp(64, 2000).min(max_chunk_cap);
    let chunk_overlap = (chunk_size / 12).clamp(8, 150).min(chunk_size / 3);
    let chunks_with_counts = TextChunker::chunk_by_tokens_with_counts_and_kind(
        content,
        chunk_size,
        chunk_overlap,
        tokenizer_kind,
    );
    let total_tokens: usize = chunks_with_counts.iter().map(|(_, t)| *t).sum();
    if chunks_with_counts.len() <= 1 || total_tokens <= max_tokens {
        return Cow::Borrowed(TextChunker::truncate_to_budget(
            content,
            max_tokens,
            tokenizer_kind,
        ));
    }

    let n_docs = chunks_with_counts.len();
    let scores = score_chunks_bm25(
        chunks_with_counts.iter().map(|(c, t)| (c.as_ref(), *t)),
        n_docs,
        total_tokens,
        &term_index,
    );

    let mut scored: Vec<(usize, f64, usize)> = chunks_with_counts
        .iter()
        .enumerate()
        .map(|(idx, (_, tokens))| (idx, scores[idx] + if idx == 0 { 0.5 } else { 0.0 }, *tokens))
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let sep_tokens = tokenizer_kind.count_tokens("...");
    let mut selected_indices = Vec::new();
    let mut selected = vec![false; n_docs];
    let mut token_sum = 0usize;
    for &(idx, _, tokens) in &scored {
        let extra = if selected_indices.is_empty() {
            0
        } else {
            sep_tokens
        };
        let cost = tokens.saturating_add(extra);
        if token_sum.saturating_add(cost) <= max_tokens {
            selected_indices.push(idx);
            selected[idx] = true;
            token_sum = token_sum.saturating_add(cost);
        }
    }
    if selected_indices.is_empty()
        && let Some(&(best_idx, _, _)) = scored.first()
    {
        return Cow::Owned(
            TextChunker::truncate_to_budget(
                chunks_with_counts[best_idx].0.as_ref(),
                max_tokens,
                tokenizer_kind,
            )
            .to_string(),
        );
    }

    fit_assembled_to_budget(
        selected_indices,
        &mut selected,
        |idx| chunks_with_counts[idx].1,
        |sel| {
            let mut out = String::new();
            for (i, (chunk, _)) in chunks_with_counts.iter().enumerate() {
                if !sel[i] {
                    continue;
                }
                if !out.is_empty() {
                    out.push_str("\n\n...\n\n");
                }
                out.push_str(chunk.as_ref());
            }
            out
        },
        max_tokens,
        tokenizer_kind,
    )
}

/// Selects and attributes passages across multiple `(id, title, content)` sources using BM25.
pub(crate) fn select_multi_source_context_bm25(
    sources: &[(i64, String, String)],
    question: Option<&str>,
    max_tokens: usize,
    tokenizer_kind: TokenizerKind,
) -> String {
    use std::fmt::Write as _;

    if sources.is_empty() || max_tokens == 0 {
        return String::new();
    }

    let headers: Vec<String> = sources
        .iter()
        .map(|(id, title, _)| format!("[Source #{id}: {title}]"))
        .collect();
    let header_tokens: Vec<usize> = headers
        .iter()
        .map(|h| tokenizer_kind.count_tokens(h) + 2)
        .collect();

    // Fast path: emit all sources intact when total fits comfortably within budget.
    let raw_total: usize = sources
        .iter()
        .enumerate()
        .map(|(i, (_, _, content))| header_tokens[i] + tokenizer_kind.count_tokens(content) + 2)
        .sum();
    if raw_total <= max_tokens {
        let mut full = String::new();
        for (i, (_, _, content)) in sources.iter().enumerate() {
            if !full.is_empty() {
                full.push_str("\n\n");
            }
            let _ = write!(full, "{}\n{}", headers[i], content.trim());
        }
        if tokenizer_kind.fits_within(&full, max_tokens) {
            return full;
        }
    }

    let max_chunk_cap = (max_tokens / 2).clamp(16, 1200);
    let chunk_size = (max_tokens / 8).clamp(64, 1000).min(max_chunk_cap);
    let chunk_overlap = (chunk_size / 12).clamp(8, 120).min(chunk_size / 3);

    let mut all_chunks: Vec<(usize, usize, Cow<'_, str>, usize)> = Vec::new();
    let mut total_tokens = 0usize;
    for (src_idx, (_, _, content)) in sources.iter().enumerate() {
        let pieces = TextChunker::chunk_by_tokens_with_counts_and_kind(
            content,
            chunk_size,
            chunk_overlap,
            tokenizer_kind,
        );
        for (local_idx, (chunk, tok_cnt)) in pieces.into_iter().enumerate() {
            total_tokens = total_tokens.saturating_add(tok_cnt);
            all_chunks.push((src_idx, local_idx, chunk, tok_cnt));
        }
    }
    if all_chunks.is_empty() {
        return String::new();
    }

    let n_docs = all_chunks.len();
    let term_index = question.and_then(build_query_terms);
    let scores = match &term_index {
        Some(terms) => {
            let mut s = score_chunks_bm25(
                all_chunks.iter().map(|(_, _, c, t)| (c.as_ref(), *t)),
                n_docs,
                total_tokens,
                terms,
            );
            // Slight boost when query words appear in the source title or leading passage.
            let mut scratch = String::with_capacity(32);
            let title_boosts: Vec<f64> = sources
                .iter()
                .map(|(_, title, _)| {
                    let mut hits = 0usize;
                    for_each_word_token(title, &mut scratch, |tok| {
                        if terms.contains_key(tok) {
                            hits += 1;
                        }
                    });
                    hits as f64 * 0.4
                })
                .collect();
            for (idx, (src_idx, local_idx, _, _)) in all_chunks.iter().enumerate() {
                s[idx] += title_boosts[*src_idx] + if *local_idx == 0 { 0.25 } else { 0.0 };
            }
            s
        }
        None => all_chunks
            .iter()
            .map(|(src_idx, local_idx, _, _)| {
                1000.0 - (*local_idx as f64 * 10.0) - (*src_idx as f64 * 0.01)
            })
            .collect(),
    };

    let mut ranked: Vec<(usize, f64)> = scores.iter().copied().enumerate().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    // Reserve one top-scoring chunk per source first (ordered by source max relevance) so one verbose doc cannot crowd out others.
    let mut best_per_src: Vec<(usize, usize, f64)> = Vec::new();
    let mut seen_src = vec![false; sources.len()];
    for &(chunk_idx, score) in &ranked {
        let src_idx = all_chunks[chunk_idx].0;
        if !seen_src[src_idx] {
            seen_src[src_idx] = true;
            best_per_src.push((chunk_idx, src_idx, score));
        }
    }

    let sep_tokens = tokenizer_kind.count_tokens("...");
    let mut selected = vec![false; n_docs];
    let mut src_selected = vec![false; sources.len()];
    let mut selected_order = Vec::with_capacity(n_docs);
    let mut token_sum = 0usize;

    let try_select = |chunk_idx: usize,
                      selected: &mut [bool],
                      src_selected: &mut [bool],
                      selected_order: &mut Vec<usize>,
                      token_sum: &mut usize| {
        if selected[chunk_idx] {
            return;
        }
        let (src_idx, _, _, chunk_toks) = all_chunks[chunk_idx];
        let hdr_cost = if src_selected[src_idx] {
            sep_tokens
        } else {
            header_tokens[src_idx] + usize::from(!selected_order.is_empty()) * 2
        };
        let cost = chunk_toks.saturating_add(hdr_cost);
        if token_sum.saturating_add(cost) <= max_tokens {
            selected[chunk_idx] = true;
            src_selected[src_idx] = true;
            selected_order.push(chunk_idx);
            *token_sum = token_sum.saturating_add(cost);
        }
    };

    for (chunk_idx, _, _) in best_per_src {
        try_select(
            chunk_idx,
            &mut selected,
            &mut src_selected,
            &mut selected_order,
            &mut token_sum,
        );
    }
    for &(chunk_idx, _) in &ranked {
        try_select(
            chunk_idx,
            &mut selected,
            &mut src_selected,
            &mut selected_order,
            &mut token_sum,
        );
    }

    if selected_order.is_empty()
        && let Some(&(best_idx, _)) = ranked.first()
    {
        let src_idx = all_chunks[best_idx].0;
        let single = format!("{}\n{}", headers[src_idx], all_chunks[best_idx].2.as_ref());
        return TextChunker::truncate_to_budget(&single, max_tokens, tokenizer_kind).to_owned();
    }

    fit_assembled_to_budget(
        selected_order,
        &mut selected,
        |idx| all_chunks[idx].3,
        |sel| {
            let mut out = String::new();
            let mut active_src: Option<usize> = None;
            for (idx, (src_idx, _, chunk, _)) in all_chunks.iter().enumerate() {
                if !sel[idx] {
                    continue;
                }
                if active_src != Some(*src_idx) {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(&headers[*src_idx]);
                    out.push('\n');
                    active_src = Some(*src_idx);
                } else {
                    out.push_str("\n\n...\n\n");
                }
                out.push_str(chunk.as_ref());
            }
            out
        },
        max_tokens,
        tokenizer_kind,
    )
    .into_owned()
}

struct Segment<'a> {
    text: &'a str,
    tokens: usize,
    heading_level: Option<u8>,
    after_heading: bool,
}

fn parse_heading_level(raw_line: &str) -> Option<u8> {
    if raw_line.starts_with('\t') || raw_line.starts_with("    ") {
        return None;
    }

    let mut line = raw_line.trim_start_matches(' ').trim_end();
    if let Some(rest) = line.strip_prefix('[')
        && let Some((ts, after)) = rest.split_once(']')
        && !ts.is_empty()
        && ts.contains(':')
        && ts.bytes().all(|b| b.is_ascii_digit() || b == b':')
    {
        line = after.trim_start_matches([' ', '\t']);
    }

    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let title = &line[hashes..];
    (title.starts_with([' ', '\t']) && !title.trim().is_empty()).then_some(hashes as u8)
}

fn push_body_segment<'a>(
    block: &'a str,
    max_seg_tokens: usize,
    tok_kind: TokenizerKind,
    after_heading: &mut bool,
    segments: &mut Vec<Segment<'a>>,
) {
    let text = block.trim();
    if text.is_empty() {
        return;
    }
    let tokens = tok_kind.count_tokens(text);
    if tokens <= max_seg_tokens {
        segments.push(Segment {
            text,
            tokens,
            heading_level: None,
            after_heading: *after_heading,
        });
        *after_heading = false;
        return;
    }

    let mut split_chunks = Vec::new();
    TextChunker::decompose_line(text, max_seg_tokens, tok_kind, &mut split_chunks);
    for (i, (piece, piece_tokens)) in split_chunks.into_iter().enumerate() {
        segments.push(Segment {
            text: piece,
            tokens: piece_tokens,
            heading_level: None,
            after_heading: i == 0 && *after_heading,
        });
    }
    *after_heading = false;
}

fn parse_document_segments<'a>(
    content: &'a str,
    max_seg_tokens: usize,
    tok_kind: TokenizerKind,
) -> Vec<Segment<'a>> {
    let mut segments = Vec::new();
    let mut body: Option<(usize, usize, usize)> = None;
    let mut fence: Option<(u8, usize)> = None;
    let mut after_heading = false;
    let mut offset = 0;

    let flush_body = |body: &mut Option<(usize, usize, usize)>,
                      after_h: &mut bool,
                      segs: &mut Vec<Segment<'a>>| {
        if let Some((s, e, _)) = body.take() {
            push_body_segment(&content[s..e], max_seg_tokens, tok_kind, after_h, segs);
        }
    };

    for raw in content.split_inclusive('\n') {
        let line_start = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();

        if let Some((fc, flen)) = fence {
            if trimmed.is_empty() {
                continue;
            }
            if crate::ui::markdown::is_fence_close(trimmed, fc, flen) {
                fence = None;
            }
        } else if trimmed.is_empty() {
            flush_body(&mut body, &mut after_heading, &mut segments);
            continue;
        } else if !line.starts_with('\t')
            && !line.starts_with("    ")
            && let Some((fc, flen, _)) = crate::ui::markdown::parse_fence_open(trimmed)
        {
            fence = Some((fc, flen));
        } else if let Some(level) = parse_heading_level(line) {
            flush_body(&mut body, &mut after_heading, &mut segments);
            segments.push(Segment {
                text: trimmed,
                tokens: tok_kind.count_tokens(trimmed),
                heading_level: Some(level),
                after_heading: false,
            });
            after_heading = true;
            continue;
        }

        let cs = line_start + (line.len() - line.trim_start().len());
        let ce = line_start + line.trim_end().len();
        let lt = tok_kind.count_tokens(trimmed);
        if body.is_some_and(|(_, _, bt)| bt.saturating_add(lt) > max_seg_tokens) {
            flush_body(&mut body, &mut after_heading, &mut segments);
        }
        body = Some(match body {
            Some((s, _, bt)) => (s, ce, bt.saturating_add(lt)),
            None => (cs, ce, lt),
        });
    }

    flush_body(&mut body, &mut after_heading, &mut segments);
    segments
}

fn score_segments_centroid_bm25(segments: &[Segment<'_>]) -> Vec<f64> {
    const MAX_CENTROID_TERMS: usize = 48;
    const MAX_VOCAB: usize = 50_000;

    struct TermEntry {
        df: usize,
        weight: f64,
        in_heading: bool,
        in_anchor: bool,
        postings: Vec<(usize, usize)>,
    }

    let n_docs = segments.len();
    if n_docs == 0 {
        return Vec::new();
    }

    let anchor_window = (n_docs / 20).clamp(1, 4);
    let mut vocab: HashMap<String, TermEntry> = HashMap::new();
    let mut scratch = String::with_capacity(48);
    let mut total_tokens = 0usize;

    for (seg_idx, seg) in segments.iter().enumerate() {
        total_tokens = total_tokens.saturating_add(seg.tokens);
        let is_heading = seg.heading_level.is_some();
        let is_anchor = seg_idx < anchor_window || seg_idx >= n_docs.saturating_sub(anchor_window);
        let weight_inc = if is_heading {
            3.0
        } else if is_anchor {
            2.0
        } else {
            1.0
        };

        for_each_word_token(seg.text, &mut scratch, |tok| {
            if tok.len() < 2 || !tok.chars().any(char::is_alphabetic) || is_stop_word(tok) {
                return;
            }
            if let Some(e) = vocab.get_mut(tok) {
                e.weight += weight_inc;
                e.in_heading |= is_heading;
                e.in_anchor |= is_anchor;
                if let Some(last) = e.postings.last_mut().filter(|p| p.0 == seg_idx) {
                    last.1 += 1;
                } else {
                    e.df += 1;
                    e.postings.push((seg_idx, 1));
                }
            } else if vocab.len() < MAX_VOCAB {
                vocab.insert(
                    tok.to_string(),
                    TermEntry {
                        df: 1,
                        weight: weight_inc,
                        in_heading: is_heading,
                        in_anchor: is_anchor,
                        postings: vec![(seg_idx, 1)],
                    },
                );
            }
        });
    }

    if vocab.is_empty() {
        return vec![0.0; n_docs];
    }

    let mut ranked: Vec<(f64, TermEntry)> = vocab
        .into_values()
        .map(|e| {
            let idf = bm25_idf(n_docs, e.df);
            let spread = if n_docs >= 8 && e.df == 1 && !e.in_heading && !e.in_anchor {
                0.35
            } else {
                1.0
            };
            let mult = if e.in_heading { 2.0 } else { 1.0 } * if e.in_anchor { 2.0 } else { 1.0 };
            (e.weight.ln_1p() * idf * spread * mult, e)
        })
        .collect();

    if ranked.len() > MAX_CENTROID_TERMS {
        ranked.select_nth_unstable_by(MAX_CENTROID_TERMS, |a, b| b.0.total_cmp(&a.0));
        ranked.truncate(MAX_CENTROID_TERMS);
    }

    let norm_lens = bm25_norm_lens(segments.iter().map(|s| s.tokens), total_tokens, n_docs);
    let mut scores = vec![0.0f64; n_docs];
    for (_, entry) in ranked {
        accumulate_bm25_postings(&mut scores, &norm_lens, n_docs, entry.df, &entry.postings);
    }
    for (idx, score) in scores.iter_mut().enumerate() {
        if segments[idx].after_heading {
            *score *= 1.15;
        }
        if segments[idx].tokens < 6 {
            *score *= 0.25;
        }
    }
    scores
}

fn assemble_segments(segments: &[Segment<'_>], selected: &[bool]) -> String {
    let mut out = String::new();
    let mut prev_idx: Option<usize> = None;
    for (idx, seg) in segments.iter().enumerate() {
        if !selected[idx] {
            continue;
        }
        if let Some(prev) = prev_idx {
            out.push_str(if idx == prev + 1 {
                "\n\n"
            } else {
                "\n\n...\n\n"
            });
        }
        out.push_str(seg.text);
        prev_idx = Some(idx);
    }
    out
}

/// Compresses an oversized document to `max_tokens` retaining lead/tail, `#`..`###` headings,
/// and centroid BM25-salient paragraphs.
pub(crate) fn compress_document_stratified<'a>(
    content: &'a str,
    max_tokens: usize,
    tok_kind: TokenizerKind,
) -> Cow<'a, str> {
    if max_tokens == 0 {
        return Cow::Borrowed("");
    }
    if tok_kind.fits_within(content, max_tokens) {
        return Cow::Borrowed(content);
    }

    let segments = parse_document_segments(content, (max_tokens / 5).clamp(16, 512), tok_kind);
    if segments.is_empty() {
        return Cow::Borrowed("");
    }
    if segments.len() <= 1 {
        return Cow::Borrowed(TextChunker::truncate_to_budget(
            content, max_tokens, tok_kind,
        ));
    }

    let n = segments.len();
    let ellipsis_tokens = tok_kind.count_tokens("...");
    let lead_cap = max_tokens.saturating_mul(25) / 100;
    let tail_cap = max_tokens.saturating_mul(15) / 100;
    let heading_cap = max_tokens.saturating_mul(30) / 100;

    let mut selected = vec![false; n];
    let mut used = 0usize;

    let try_add =
        |idx: usize, limit: usize, selected: &mut [bool], used: &mut usize| -> Option<usize> {
            if selected[idx] {
                return None;
            }
            let adjacent = (idx > 0 && selected[idx - 1]) || (idx + 1 < n && selected[idx + 1]);
            let gap_cost = if *used == 0 || adjacent {
                0
            } else {
                ellipsis_tokens
            };
            let cost = segments[idx].tokens.saturating_add(gap_cost);
            if used.saturating_add(cost) > limit {
                return None;
            }
            selected[idx] = true;
            *used = used.saturating_add(cost);
            Some(cost)
        };

    let mut lead_used = try_add(0, max_tokens, &mut selected, &mut used).unwrap_or(0);
    let mut tail_used = try_add(n - 1, max_tokens, &mut selected, &mut used).unwrap_or(0);
    let mut inner_lead_tail = Vec::new();

    for (idx, seg) in segments.iter().enumerate().take(n - 1).skip(1) {
        if lead_used.saturating_add(seg.tokens) > lead_cap {
            break;
        }
        let Some(cost) = try_add(idx, max_tokens, &mut selected, &mut used) else {
            break;
        };
        lead_used = lead_used.saturating_add(cost);
        inner_lead_tail.push(idx);
    }
    for idx in (1..n - 1).rev() {
        if selected[idx] || tail_used.saturating_add(segments[idx].tokens) > tail_cap {
            break;
        }
        let Some(cost) = try_add(idx, max_tokens, &mut selected, &mut used) else {
            break;
        };
        tail_used = tail_used.saturating_add(cost);
        inner_lead_tail.push(idx);
    }

    let mut heading_used = 0usize;
    let mut picked_headings = Vec::new();
    for level in 1u8..=3 {
        let level_indices: Vec<usize> = segments
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!selected[i] && s.heading_level == Some(level)).then_some(i))
            .collect();
        let heading_left = heading_cap
            .saturating_sub(heading_used)
            .min(max_tokens.saturating_sub(used));
        if level_indices.is_empty() || heading_left == 0 {
            continue;
        }

        let est_cost: usize = level_indices
            .iter()
            .map(|&i| segments[i].tokens.saturating_add(ellipsis_tokens))
            .sum();
        let count = (level_indices.len().saturating_mul(heading_left) / est_cost.max(1))
            .clamp(1, level_indices.len());
        let limit = used.saturating_add(heading_left);

        for step in 0..count {
            let pos = step.saturating_mul(level_indices.len().saturating_sub(1))
                / count.saturating_sub(1).max(1);
            if let Some(cost) = try_add(level_indices[pos], limit, &mut selected, &mut used) {
                heading_used = heading_used.saturating_add(cost);
                picked_headings.push(level_indices[pos]);
            }
        }
    }

    let scores = score_segments_centroid_bm25(&segments);
    let mut candidates: Vec<(f64, usize)> = segments
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (!selected[i] && s.heading_level.is_none()).then_some((scores[i], i)))
        .collect();
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut picked_body = Vec::new();
    for (_, idx) in candidates {
        if used >= max_tokens {
            break;
        }
        if try_add(idx, max_tokens, &mut selected, &mut used).is_some() {
            picked_body.push(idx);
        }
    }

    if !selected.iter().any(|&s| s) {
        return Cow::Borrowed(TextChunker::truncate_to_budget(
            content, max_tokens, tok_kind,
        ));
    }

    let evictable: Vec<usize> = inner_lead_tail
        .into_iter()
        .chain(picked_headings)
        .chain(picked_body)
        .collect();

    fit_assembled_to_budget(
        evictable,
        &mut selected,
        |i| segments[i].tokens,
        |sel| assemble_segments(&segments, sel),
        max_tokens,
        tok_kind,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_heading_levels_fences_and_indented_code() {
        assert_eq!(parse_heading_level("# Title"), Some(1));
        assert_eq!(parse_heading_level("  ## Two"), Some(2));
        assert_eq!(parse_heading_level("[05:12] ## Chapter"), Some(2));
        assert_eq!(parse_heading_level("    # indented code"), None);
        assert_eq!(parse_heading_level("[1] ## Footnote"), None);

        let doc = "# Real H1\n\n```py\n# fake comment\n```\n\n    ```bash\n\n## Real H2 After Indented Backticks";
        let headings: Vec<&str> = parse_document_segments(doc, 256, TokenizerKind::Cl100k)
            .into_iter()
            .filter(|s| s.heading_level.is_some())
            .map(|s| s.text)
            .collect();
        assert_eq!(
            headings,
            ["# Real H1", "## Real H2 After Indented Backticks"]
        );
    }

    #[test]
    fn test_compress_skeleton_salient_findings_and_timestamps() {
        let mut parts = vec![
            "# Systems Report".into(),
            "Opening summary introducing distributed database storage latency.".into(),
            "[00:00] ## Architecture".into(),
        ];
        parts
            .extend((0..15).map(|i| {
                format!("Administrative catering update {i}: parking permits and desks.")
            }));
        parts.push("[05:12] ## Benchmarks".into());
        parts.push("Core finding: distributed database storage latency dropped by 47 percent across replication clusters.".into());
        parts.extend(
            (0..15).map(|i| {
                format!("Quarterly travel reimbursement memo {i}: hotel shuttle schedules.")
            }),
        );
        parts.push("## Conclusion".into());
        parts.push("In conclusion, distributed database replication met latency targets.".into());

        let doc = parts.join("\n\n");
        let compressed = compress_document_stratified(&doc, 110, TokenizerKind::Cl100k);
        assert!(TokenizerKind::Cl100k.count_tokens(&compressed) <= 110);
        for expected in [
            "# Systems Report",
            "[00:00] ## Architecture",
            "[05:12] ## Benchmarks",
            "## Conclusion",
            "dropped by 47 percent",
        ] {
            assert!(compressed.contains(expected), "missing {expected}");
        }
        assert!(!compressed.contains("catering update"));
    }

    #[test]
    fn test_compress_strict_token_budget_invariants() {
        let mut doc = String::from("# Main");
        for i in 0..20 {
            doc.push_str(&format!(
                "\n\n## Section {i}\n\nBody {i} throughput pooling algorithms."
            ));
        }
        let giant = "A".repeat(2_000);

        for tok in [TokenizerKind::Cl100k, TokenizerKind::Gemma] {
            for budget in [0usize, 1, 5, 25, 100] {
                assert!(
                    tok.count_tokens(&compress_document_stratified(&doc, budget, tok)) <= budget
                );
                assert!(
                    tok.count_tokens(&compress_document_stratified(&giant, budget, tok)) <= budget
                );
            }
        }
    }

    #[test]
    fn test_select_relevant_context_bm25_unicode_hyphen_and_none_question() {
        let combined = format!(
            "{}\n\n{}\n\n{}",
            "General background café history in Europe.".repeat(20),
            "Work-stealing scheduler cuts lock contention in quantum cryptography.".repeat(20),
            "Photosynthesis converts solar light into sugars.".repeat(20),
        );

        for kind in [TokenizerKind::Cl100k, TokenizerKind::Llama3] {
            let selected =
                select_relevant_context_bm25(&combined, Some("quantum cryptography"), 300, kind);
            assert!(selected.contains("quantum cryptography"));
            assert!(kind.count_tokens(&selected) <= 300);

            let hyphen = select_relevant_context_bm25(&combined, Some("work-stealing"), 300, kind);
            assert!(hyphen.contains("Work-stealing"));

            let cafe = select_relevant_context_bm25(&combined, Some("Café"), 200, kind);
            assert!(cafe.contains("café history"));
            let punct = select_relevant_context_bm25(&combined, Some("!!!"), 120, kind);
            assert!(kind.count_tokens(&punct) <= 120);
        }

        let no_q = select_relevant_context_bm25(&combined, None, 100, TokenizerKind::Cl100k);
        assert!(TokenizerKind::Cl100k.count_tokens(&no_q) <= 100);
    }

    #[test]
    fn test_select_multi_source_context_bm25_preserves_attribution_and_diversity() {
        let sources = vec![
            (
                12_i64,
                "Async Pinning Notes".to_string(),
                format!(
                    "{}\n\n{}\n\n{}",
                    "Generic intro about state machines.".repeat(12),
                    "Unpin prevents self-referential coroutine moves across awaits.".repeat(10),
                    "Appendix trivia about syntax.".repeat(12),
                ),
            ),
            (
                18_i64,
                "Tokio Cancellation".to_string(),
                format!(
                    "{}\n\n{}",
                    "Structured task cancellation propagates drop signals safely.".repeat(10),
                    "Unrelated benchmark chart table.".repeat(15),
                ),
            ),
        ];

        let out = select_multi_source_context_bm25(
            &sources,
            Some("self-referential cancellation"),
            260,
            TokenizerKind::Cl100k,
        );
        assert!(TokenizerKind::Cl100k.count_tokens(&out) <= 260);
        assert!(out.contains("[Source #12: Async Pinning Notes]"));
        assert!(out.contains("[Source #18: Tokio Cancellation]"));
        assert!(out.contains("self-referential"));
        assert!(out.contains("cancellation"));
    }
}
