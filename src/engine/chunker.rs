use std::borrow::Cow;

#[inline]
pub(crate) fn subslice_offset(base: &str, sub: &str) -> usize {
    (sub.as_ptr() as usize).saturating_sub(base.as_ptr() as usize)
}

#[inline]
fn estimate_tokens(text: &str) -> usize {
    let words = text.split_ascii_whitespace().count();
    if words == 0 {
        return 0;
    }
    let word_est = words.saturating_mul(4).div_ceil(3);
    if !text.is_ascii() {
        word_est.max(text.len().div_ceil(3))
    } else if text.len() > words.saturating_mul(16) {
        word_est.max(text.len().div_ceil(4))
    } else {
        word_est
    }
}

const TOKEN_ESTIMATE_SCALE: usize = 118;

#[inline]
pub fn count_tokens(text: &str) -> usize {
    estimate_tokens(text)
        .saturating_mul(TOKEN_ESTIMATE_SCALE)
        .div_ceil(100)
}

#[inline]
pub(crate) fn fits_within(text: &str, max_tokens: usize) -> bool {
    text.len().saturating_mul(3) <= max_tokens || count_tokens(text) <= max_tokens
}

pub(crate) struct TextChunker;

impl TextChunker {
    /// Truncates `text` to at most `max_tokens`, splitting mid-word only if the first word exceeds it.
    pub(crate) fn truncate_to_budget(text: &str, max_tokens: usize) -> &str {
        if max_tokens == 0 {
            return "";
        }
        if fits_within(text, max_tokens) {
            return text;
        }
        let base_budget = max_tokens.saturating_mul(100) / TOKEN_ESTIMATE_SCALE;
        let max_words = base_budget.saturating_mul(3) / 4;
        if max_words == 0 {
            return "";
        }

        let max_bytes = base_budget.saturating_mul(4);
        let mut end = 0usize;
        for (i, word) in text.split_whitespace().take(max_words).enumerate() {
            let word_end = subslice_offset(text, word) + word.len();
            if word_end > (i + 1).saturating_mul(16) && word_end > max_bytes {
                break;
            }
            end = word_end;
        }

        if end == 0 {
            end = text.floor_char_boundary(max_bytes);
        }
        end = text[..end].trim_end().len();
        while end > 0 && count_tokens(&text[..end]) > max_tokens {
            end = match text[..end].rfind(char::is_whitespace) {
                Some(w) => text[..w].trim_end().len(),
                None => text.floor_char_boundary(end - 1),
            };
        }
        text[..end].trim_end()
    }

    pub(crate) fn chunk_by_tokens_with_counts<'a>(
        text: &'a str,
        max_tokens: usize,
        overlap_tokens: usize,
    ) -> Vec<(Cow<'a, str>, usize)> {
        if fits_within(text, max_tokens) {
            return vec![(Cow::Borrowed(text), count_tokens(text))];
        }
        let mut raw_paragraphs: Vec<(&'a str, usize)> = Vec::new();
        let mut total_count = 0usize;

        for p in text.split("\n\n") {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                let count = count_tokens(trimmed);
                total_count = total_count.saturating_add(count);
                raw_paragraphs.push((trimmed, count));
            }
        }

        if raw_paragraphs.is_empty() || total_count <= max_tokens {
            return vec![(Cow::Borrowed(text), total_count)];
        }

        let is_single_block = raw_paragraphs.len() <= 1;
        let para_threshold = if is_single_block {
            max_tokens
        } else {
            max_tokens.saturating_mul(18) / 10
        };
        let mut segments = Vec::new();
        for (para, count) in raw_paragraphs {
            if count <= para_threshold && !is_single_block {
                segments.push((para, count));
            } else {
                for line in para.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let lcount = count_tokens(trimmed);
                    if lcount <= max_tokens {
                        segments.push((trimmed, lcount));
                    } else {
                        Self::decompose_line(trimmed, max_tokens, &mut segments);
                    }
                }
            }
        }
        if segments.is_empty() {
            return vec![(Cow::Borrowed(text), 0)];
        }

        let mut chunks: Vec<(Cow<'a, str>, usize)> = Vec::new();
        let mut current: Vec<(&'a str, usize)> = Vec::new();
        let mut current_count = 0usize;

        for &(seg, s_count) in &segments {
            if current_count.saturating_add(s_count) > max_tokens && !current.is_empty() {
                chunks.push((Self::build_chunk(text, &current), current_count));
                let mut retained_count = 0usize;
                let mut keep_from = current.len();
                for (idx, &(_, c)) in current.iter().enumerate().rev() {
                    if retained_count.saturating_add(c) <= overlap_tokens {
                        retained_count = retained_count.saturating_add(c);
                        keep_from = idx;
                    } else {
                        break;
                    }
                }
                current.drain(..keep_from);
                current_count = retained_count;
            }

            current.push((seg, s_count));
            current_count = current_count.saturating_add(s_count);
        }

        if !current.is_empty() {
            chunks.push((Self::build_chunk(text, &current), current_count));
        }

        chunks
    }

    pub(crate) fn decompose_line<'a>(
        mut remaining: &'a str,
        max_limit: usize,
        out: &mut Vec<(&'a str, usize)>,
    ) {
        while !remaining.is_empty() {
            let r_count = count_tokens(remaining);
            if r_count <= max_limit {
                out.push((remaining, r_count));
                break;
            }

            let window = Self::truncate_to_budget(remaining, max_limit);
            let split_at = if window.is_empty() {
                remaining
                    .chars()
                    .next()
                    .map_or(remaining.len(), char::len_utf8)
            } else {
                window
                    .char_indices()
                    .rev()
                    .find_map(|(i, c)| {
                        let end = i + c.len_utf8();
                        (matches!(c, '.' | '?' | '!' | ';')
                            && remaining[end..].starts_with(char::is_whitespace)
                            && end >= window.len() / 2)
                            .then_some(end)
                    })
                    .unwrap_or(window.len())
            };

            let (head, tail) = remaining.split_at(split_at);
            let head_trimmed = head.trim();
            if !head_trimmed.is_empty() {
                out.push((head_trimmed, count_tokens(head_trimmed)));
            }
            remaining = tail.trim_start();
        }
    }

    fn build_chunk<'a>(text: &'a str, paras: &[(&'a str, usize)]) -> Cow<'a, str> {
        let (Some((first, _)), Some((last, _))) = (paras.first(), paras.last()) else {
            return Cow::Borrowed("");
        };
        let start = subslice_offset(text, first);
        let end = subslice_offset(text, last) + last.len();
        Cow::Borrowed(&text[start..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_conservative_token_estimation_cjk_and_truncation() {
        let sample =
            "This is a sample document for token estimation across distinct architectures.";
        let base = estimate_tokens(sample);
        let est = count_tokens(sample);
        assert!((6..=25).contains(&est));
        assert!(est >= base);

        // CJK spaced text must reflect byte density instead of just word count
        let cjk = "你好世界测试 ".repeat(20);
        assert!(count_tokens(&cjk) >= 100);

        let unbroken = "A".repeat(1000);
        assert!(count_tokens(TextChunker::truncate_to_budget(&unbroken, 20)) <= 20);

        let ws_gap = format!("word1{}word2", " ".repeat(5_000));
        assert!(count_tokens(TextChunker::truncate_to_budget(&ws_gap, 2)) <= 2);
    }

    #[test]
    fn test_chunk_splitting_modes_and_unbroken_text() {
        let under = TextChunker::chunk_by_tokens_with_counts(
            "First paragraph.\n\nSecond paragraph.",
            100,
            10,
        );
        assert_eq!(under.len(), 1);
        assert!(matches!(under[0].0, Cow::Borrowed(_)));

        let p1 = "Paragraph one repeated words here. ".repeat(20);
        let p2 = "Paragraph two repeated words here. ".repeat(20);
        let two_para = format!("{}\n\n{}", p1.trim(), p2.trim());
        let split = TextChunker::chunk_by_tokens_with_counts(&two_para, 120, 20);
        assert_eq!(split.len(), 2);
        for (c, cnt) in &split {
            assert_eq!(*cnt, count_tokens(c));
        }

        let monolithic =
            "Detailed system architecture analysis sentence without blank lines. ".repeat(40);
        let mono_chunks = TextChunker::chunk_by_tokens_with_counts(&monolithic, 100, 15);
        assert!(mono_chunks.len() >= 4);
        assert!(mono_chunks.iter().all(|(_, c)| *c <= 125));

        let giant = "A".repeat(1000);
        assert!(TextChunker::chunk_by_tokens_with_counts(&giant, 50, 5).len() >= 2);
    }
}
