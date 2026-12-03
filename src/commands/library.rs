use crate::cache::Cache;
use crate::commands::print_json;
use crate::config::Cli;
use crate::db::Database;
use crate::render;
use crate::ui::{Ui, file_url, sanitize_path, sanitize_terminal_text, sanitize_title};
use anyhow::{Context, Result};
use std::path::PathBuf;

fn format_tag_badges(tags: &[String]) -> String {
    if tags.is_empty() {
        String::new()
    } else {
        tags.iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub(super) fn handle_history(
    db: &Database,
    limit: usize,
    tags: &[String],
    as_json: bool,
) -> Result<()> {
    let entries = db.get_history_filtered(limit, tags)?;
    if as_json {
        return print_json(&entries);
    }
    if entries.is_empty() {
        if tags.is_empty() {
            Ui::info("No summarization history recorded yet. Summarize a book or webpage first!");
        } else {
            Ui::info(&format!(
                "No summarization history found matching tags: {}",
                format_tag_badges(tags)
            ));
        }
        return Ok(());
    }

    let filter_note = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", format_tag_badges(tags))
    };
    Ui::header(&format!(
        "Summarization History (last {} entries){filter_note}",
        entries.len()
    ));
    for entry in &entries {
        let icon = render::target_icon(&entry.target_type);
        let author_str = render::format_author_by(entry.author.as_deref());
        let tag_str = if entry.tags.is_empty() {
            String::new()
        } else {
            format!(" | Tags: {}", format_tag_badges(&entry.tags))
        };
        println!(
            "[#{}] {} \"{}\"{}",
            entry.id,
            icon,
            sanitize_title(&entry.title),
            author_str
        );
        println!(
            "     Words: {} | Tokens: {} prompt / {} output | Speed: {:.1} tok/s | Time: {:.2}s",
            entry.word_count,
            entry.prompt_tokens.unwrap_or(0),
            entry.completion_tokens.unwrap_or(0),
            entry.tokens_per_second.unwrap_or(0.0),
            entry.duration_ms as f64 / 1000.0
        );
        println!(
            "     Date: {} | Style: {} | Model: {}{tag_str}\n",
            sanitize_title(&entry.created_at),
            sanitize_title(&entry.style),
            sanitize_terminal_text(&entry.model)
        );
    }

    Ok(())
}

pub(super) fn handle_show(db: &Database, id: i64, args: &Cli, cache: &Cache) -> Result<()> {
    let item = db
        .get_library_item_by_id(id)?
        .with_context(|| format!("Library entry #{id} not found"))?;
    let outcome = super::summarize::SummaryOutcome {
        title: item.meta.title,
        author: item.meta.author,
        url: item.meta.url,
        target_type: item.meta.target_type,
        summary: item.summary,
        reasoning: item.reasoning,
        word_count: item.meta.word_count as usize,
        streamed_to_stdout: false,
        prompt_tokens: item.meta.prompt_tokens,
        completion_tokens: item.meta.completion_tokens,
        duration_ms: item.meta.duration_ms,
        tokens_per_second: item.meta.tokens_per_second,
        cached: true,
        hint: None,
        tags: item.meta.tags,
        cache_key: None,
    };
    super::summarize::present_summary_outcome(outcome, args, cache)
}

pub(super) fn handle_stats(db: &Database, as_json: bool) -> Result<()> {
    let stats = db.get_stats()?;
    if as_json {
        return print_json(&stats);
    }
    if stats.total_summaries == 0 {
        Ui::info("No library statistics available yet. Run a summary to begin tracking!");
        return Ok(());
    }

    Ui::header("Library & LLM Performance Telemetry");
    println!(
        "  Total Summaries:     {} ({} books, {} web, {} videos, {} news, {} files, {} stdin)",
        stats.total_summaries,
        stats.book_summaries,
        stats.web_summaries,
        stats.video_summaries,
        stats.news_summaries,
        stats.file_summaries,
        stats.stdin_summaries
    );
    println!("  Source Words Read:   {} words", stats.total_source_words);
    if stats.estimated_minutes_saved > 0.0 {
        if stats.estimated_minutes_saved >= 60.0 {
            println!(
                "  Reading Time Saved:  ~{:.1} hours (based on 225 wpm)",
                stats.estimated_minutes_saved / 60.0
            );
        } else {
            println!(
                "  Reading Time Saved:  ~{:.0} minutes (based on 225 wpm)",
                stats.estimated_minutes_saved
            );
        }
    }
    println!(
        "  Tokens Processed:    {} prompt tokens",
        stats.total_prompt_tokens
    );
    println!(
        "  Tokens Generated:    {} completion tokens",
        stats.total_completion_tokens
    );
    println!(
        "  Generation Speed:    {:.1} tok/s avg (peak: {:.1} tok/s)",
        stats.avg_tokens_per_second, stats.max_tokens_per_second
    );
    println!(
        "  Total Compute Time:  {:.1}s\n",
        stats.total_duration_ms as f64 / 1000.0
    );

    Ui::header("Reading Habits & Activity");
    println!(
        "  Activity Window:     {} today | {} this week | {} this month",
        stats.reads_today, stats.reads_this_week, stats.reads_this_month
    );
    let streak_icon = if stats.current_streak_days > 0 {
        "🔥"
    } else {
        "⏳"
    };
    println!(
        "  Reading Streak:      {} {} day(s) (across {} active days)\n",
        streak_icon, stats.current_streak_days, stats.active_reading_days
    );

    if !stats.models.is_empty() {
        Ui::header("Model Throughput & Latency Breakdown");
        for m in &stats.models {
            println!(
                "  • {:<18} {:>3} runs | avg: {:>5.1} tok/s | p50: {:>5.1} tok/s | p95: {:>5.1} tok/s | avg time: {:>4.1}s",
                sanitize_terminal_text(&m.model),
                m.runs,
                m.avg_tokens_per_second,
                m.p50_tokens_per_second,
                m.p95_tokens_per_second,
                m.avg_duration_ms / 1000.0
            );
        }
        println!();
    }

    if !stats.top_domains.is_empty() {
        Ui::header("Top Reading Sources");
        for d in &stats.top_domains {
            println!(
                "  • {:<24} {:>3} reads ({} words)",
                sanitize_terminal_text(&d.domain),
                d.count,
                d.total_words
            );
        }
        println!();
    }

    Ok(())
}

pub(super) fn handle_find(
    db: &Database,
    query: Option<&str>,
    tags: &[String],
    cache: &Cache,
    as_json: bool,
) -> Result<()> {
    let results = db.search_filtered(query, tags)?;
    if as_json {
        return print_json(&results);
    }
    let clean_query = query.map(str::trim).filter(|s| !s.is_empty());
    let tag_badges = format_tag_badges(tags);
    let criteria = match (clean_query, tags.is_empty()) {
        (Some(q), true) => format!("\"{}\"", sanitize_title(q)),
        (None, false) => tag_badges.clone(),
        (Some(q), false) => format!("\"{}\" [{tag_badges}]", sanitize_title(q)),
        (None, true) => String::new(),
    };
    if results.is_empty() {
        Ui::info(&format!(
            "No summaries found in library matching {criteria}."
        ));
        return Ok(());
    }

    Ui::header(&format!(
        "Search Results for {criteria} ({} match(es))",
        results.len()
    ));
    for res in &results {
        let icon = render::target_icon(&res.target_type);
        let author_str = render::format_author_by(res.author.as_deref());
        let res_tags = if res.tags.is_empty() {
            String::new()
        } else {
            format!(" | {}", format_tag_badges(&res.tags))
        };
        println!(
            "[#{}] {} \"{}\"{} ({}){res_tags}",
            res.id,
            icon,
            sanitize_title(&res.title),
            author_str,
            sanitize_title(&res.created_at)
        );
        let safe_snippet = sanitize_terminal_text(&res.snippet);
        if let Some(score) = res.score {
            println!("     Score: {score:.2} | \"{safe_snippet}\"");
        } else {
            println!("     \"{safe_snippet}\"");
        }
        let view_path = cache.html_view_path_for(&res.title, res.url.as_deref());
        if view_path.exists() {
            println!("     View: {}", file_url(&view_path));
        }
        println!();
    }

    Ok(())
}

pub(super) fn update_index_dashboard(db: &Database, cache: &Cache) -> Result<PathBuf> {
    let stats = db.get_stats()?;
    let entries = db.get_history_filtered(usize::MAX, &[])?;
    let index_path = render::ensure_index_file(&cache.views_dir(), &stats, &entries)?;
    Ok(index_path)
}

pub(super) fn handle_index(db: &Database, cache: &Cache, open_browser: bool) -> Result<()> {
    let index_path = update_index_dashboard(db, cache)?;
    Ui::success(&format!(
        "Library dashboard generated: {}",
        file_url(&index_path)
    ));
    if open_browser {
        if let Err(err) = render::open_in_browser(&index_path) {
            Ui::warn(&format!("Could not open browser: {err}"));
        } else {
            Ui::info("Opened library dashboard in browser.");
        }
    }
    Ok(())
}

pub(super) fn handle_export(
    db: &Database,
    format: crate::config::ExportFormat,
    output: &std::path::Path,
) -> Result<()> {
    let safe_out = sanitize_path(output);
    match format {
        crate::config::ExportFormat::Markdown => {
            let count = db.export_markdown_vault(output)?;
            Ui::success(&format!(
                "Exported {count} markdown summary files to {safe_out}"
            ));
        }
        crate::config::ExportFormat::Json => {
            db.export_json(output)?;
            Ui::success(&format!("Exported library JSON to {safe_out}"));
        }
        crate::config::ExportFormat::Csv => {
            db.export_csv(output)?;
            Ui::success(&format!("Exported library CSV to {safe_out}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn test_show_find_and_history_with_tags() {
        let tmp = crate::fs_util::tempdir().unwrap();
        let cache = Cache::with_dir(tmp.path().to_path_buf(), true);
        let db = cache.open_database().unwrap();
        let tags = vec!["rust".to_string(), "perf".to_string()];
        let id = db
            .record_summary(
                &crate::db::NewSummaryRecord {
                    target_type: "web",
                    title: "Zero-Cost Futures",
                    author: None,
                    url: Some("https://example.com/futures"),
                    style: "concise",
                    model: "gemma-4",
                    word_count: 120,
                    prompt_tokens: None,
                    completion_tokens: None,
                    duration_ms: 42,
                    tokens_per_second: None,
                    summary: "Async Rust compiles state machines.",
                    reasoning: None,
                    tags: &tags,
                },
                Some("https://example.com/futures"),
                None,
            )
            .unwrap();

        let out_md = tmp.path().join("shown.md");
        let args = Cli::parse_from([
            "srz",
            "show",
            &id.to_string(),
            "--output",
            &out_md.display().to_string(),
        ]);
        handle_show(&db, id, &args, &cache).unwrap();
        assert_eq!(
            std::fs::read_to_string(&out_md).unwrap(),
            "Async Rust compiles state machines."
        );
        assert!(handle_show(&db, 9999, &args, &cache).is_err());

        handle_find(&db, None, &["rust".into()], &cache, false).unwrap();
        handle_history(&db, 5, &["perf".into()], false).unwrap();
    }
}
