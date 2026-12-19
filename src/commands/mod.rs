mod ask;
mod diagnostics;
mod library;
mod summarize;

use crate::cache::Cache;
use crate::config::{
    AskSource, CacheCommand, Cli, Commands, Config, ConfigSubcommand, ResolvedAction, Shell,
};
use crate::ui::{Ui, sanitize_path};
use anyhow::{Context, Result};
use clap::CommandFactory;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::future::Future;
use std::io::{BufRead as _, IsTerminal as _, Read as _, Write as _};
use std::path::{Path, PathBuf};

use ask::{handle_ask, handle_ask_management};
use diagnostics::{handle_doctor, handle_models, handle_recommend};
use library::{
    handle_export, handle_find, handle_history, handle_index, handle_show, handle_stats,
    update_index_dashboard,
};
use summarize::{
    ResolvedNewsTarget, SummaryOutcome, fetch_url_content, file_info, handle_file, handle_news,
    handle_stdin, prepare_book_query, present_summary_outcome, summarize_fetched_web_page,
    summarize_prepared_book, target_type_for_url,
};

pub(super) fn print_json<T: Serialize>(val: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(val)?);
    Ok(())
}

pub(super) fn println_styled(use_color: bool, ansi_code: &str, text: &str) {
    if use_color {
        println!("\x1b[{ansi_code}m{text}\x1b[0m");
    } else {
        println!("{text}");
    }
}

pub(super) fn print_dim_line(plain: bool, msg: &str) {
    if !plain {
        println_styled(Ui::use_stdout_color(), "2", msg);
    }
}

pub(super) fn init_llm(args: &Cli) -> Result<crate::llm::LlmClient> {
    crate::llm::LlmClient::from_cli(args).context("Failed to initialize LLM client")
}

fn format_candidate_models(candidates: &[&crate::engine::budget::ModelInfo]) -> String {
    const MAX_DISPLAY: usize = 20;
    let list: Vec<String> = candidates
        .iter()
        .take(MAX_DISPLAY)
        .map(|m| crate::ui::sanitize_title(&m.id))
        .collect();
    let suffix = if candidates.len() > MAX_DISPLAY {
        format!(" (+{} more)", candidates.len() - MAX_DISPLAY)
    } else {
        String::new()
    };
    format!("{}{suffix}", list.join(", "))
}

fn pick_model_interactive(
    candidates: &[&crate::engine::budget::ModelInfo],
    base_url: &str,
    args: &Cli,
) -> Result<String> {
    let safe_base = crate::ui::sanitize_title(base_url);
    if args.quiet
        || args.json
        || !std::io::stdin().is_terminal()
        || !std::io::stderr().is_terminal()
    {
        anyhow::bail!(
            "Multiple models are available at '{safe_base}' and none is uniquely loaded: {}. \
             Pass --model <ID> or set model = \"<ID>\" in config.toml.",
            format_candidate_models(candidates)
        );
    }

    const MAX_DISPLAY: usize = 20;
    let shown = candidates.len().min(MAX_DISPLAY);
    eprintln!("Multiple models available at {safe_base}:");
    for (i, m) in candidates[..shown].iter().enumerate() {
        let badge = if m.is_loaded() { " [loaded]" } else { "" };
        eprintln!("  [{}] {}{badge}", i + 1, crate::ui::sanitize_title(&m.id));
    }
    if candidates.len() > MAX_DISPLAY {
        eprintln!(
            "  (+{} more — pass --model <ID> to select one directly)",
            candidates.len() - MAX_DISPLAY
        );
    }
    eprint!("\nSelect model [1-{shown}]: ");
    let _ = std::io::stderr().flush();

    let mut stdin_lock = std::io::stdin().lock();
    let input = read_line_bounded(&mut stdin_lock, 256)
        .context("Failed to read model selection from terminal")?;
    let choice = input
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| (1..=shown).contains(&n))
        .with_context(|| {
            format!("Model selection cancelled (expected a number between 1 and {shown})")
        })?;
    let selected = candidates[choice - 1].id.clone();
    eprintln!(
        "Tip: Set model = \"{}\" in config.toml (or pass --model) to skip this prompt.\n",
        crate::ui::sanitize_title(&selected)
    );
    Ok(selected)
}

pub(super) async fn resolve_llm_model(llm: &mut crate::llm::LlmClient, args: &Cli) -> Result<()> {
    let base_url = llm.base_url().to_string();
    llm.resolve_model(|candidates| pick_model_interactive(candidates, &base_url, args))
        .await
}

pub(super) fn read_line_bounded(
    reader: &mut impl std::io::BufRead,
    max_bytes: usize,
) -> std::io::Result<String> {
    let mut buf = Vec::new();
    reader
        .by_ref()
        .take((max_bytes.saturating_add(1)) as u64)
        .read_until(b'\n', &mut buf)?;
    if buf.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Input line exceeds maximum length of {max_bytes} bytes"),
        ));
    }
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

pub(super) fn open_db_or_warn(cache: &Cache) -> Option<crate::db::Database> {
    match cache.open_database() {
        Ok(d) => Some(d),
        Err(err) => {
            Ui::warn(&format!("Could not open database: {err:#}"));
            None
        }
    }
}

pub(crate) fn block_on<T>(fut: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(fut)
}

pub(crate) async fn join2<F1: Future, F2: Future>(f1: F1, f2: F2) -> (F1::Output, F2::Output) {
    let mut f1 = std::pin::pin!(f1);
    let mut f2 = std::pin::pin!(f2);
    let (mut r1, mut r2) = (None, None);
    std::future::poll_fn(|cx| {
        if r1.is_none()
            && let std::task::Poll::Ready(v) = f1.as_mut().poll(cx)
        {
            r1 = Some(v);
        }
        if r2.is_none()
            && let std::task::Poll::Ready(v) = f2.as_mut().poll(cx)
        {
            r2 = Some(v);
        }
        match (r1.take(), r2.take()) {
            (Some(v1), Some(v2)) => std::task::Poll::Ready((v1, v2)),
            (v1, v2) => {
                r1 = v1;
                r2 = v2;
                std::task::Poll::Pending
            }
        }
    })
    .await
}

fn handle_cache(cmd: &CacheCommand, cache: &Cache) -> Result<()> {
    match cmd {
        CacheCommand::Dir => {
            println!("{}", sanitize_path(cache.dir()));
        }
        CacheCommand::Size => {
            let stats = cache.stats();
            println!(
                "{} ({} total files: {} pages, {} searches, {} summaries, {} views)",
                Cache::format_bytes(stats.total_bytes),
                stats.total_files,
                stats.pages,
                stats.searches,
                stats.summaries,
                stats.views
            );
        }
        CacheCommand::Clean { reset_db } => {
            let stats = cache.clean().context("Failed to clean cache directory")?;
            if *reset_db {
                cache
                    .open_database()?
                    .reset()
                    .context("Failed to reset database")?;
            }
            if stats.total_files == 0 {
                if *reset_db {
                    Ui::success("Cache was already empty. Database tables reset.");
                } else {
                    Ui::info("Cache is already empty.");
                }
            } else {
                let tail = if *reset_db {
                    "and reset database tables."
                } else {
                    "Database preserved."
                };
                Ui::success(&format!(
                    "Removed {} cached file(s) ({}). {tail}",
                    stats.total_files,
                    Cache::format_bytes(stats.total_bytes)
                ));
            }
        }
        CacheCommand::Prune {
            older_than,
            max_size,
        } => {
            let parsed_older_than = older_than
                .as_deref()
                .map(|s| crate::cache::parse_duration(s).map_err(|e| anyhow::anyhow!(e)))
                .transpose()?;
            let parsed_max_size = max_size
                .as_deref()
                .map(|s| crate::cache::parse_bytes(s).map_err(|e| anyhow::anyhow!(e)))
                .transpose()?
                .or_else(|| {
                    parsed_older_than
                        .is_none()
                        .then_some(cache.policy().max_bytes)
                });

            let prune_stats = cache
                .prune(crate::cache::PruneOptions {
                    older_than: parsed_older_than,
                    max_bytes: parsed_max_size,
                })
                .context("Failed to prune cache")?;
            if prune_stats.files_removed == 0 {
                Ui::info("No expired or excess cache entries to prune.");
            } else {
                Ui::success(&format!(
                    "Pruned {} cached file(s), reclaimed {}.",
                    prune_stats.files_removed,
                    Cache::format_bytes(prune_stats.bytes_reclaimed)
                ));
            }
        }
    }
    Ok(())
}

fn handle_config(
    subcmd: ConfigSubcommand,
    config: &Config,
    config_path: Option<&Path>,
    args: &Cli,
) -> Result<()> {
    match subcmd {
        ConfigSubcommand::Path => {
            if let Some(p) = config_path {
                println!("{} (active, exists: {})", sanitize_path(p), p.exists());
            } else {
                println!(
                    "{} (not found, using defaults)",
                    sanitize_path(&Config::default_config_path())
                );
            }
        }
        ConfigSubcommand::Show => {
            println!("# Active srz Configuration");
            println!("base_url = {:?}", args.base_url);
            println!(
                "model = {:?}",
                args.model.as_deref().unwrap_or("auto (detect from server)")
            );
            println!("style = {:?}", args.style);
            if let Some(lang) = args.prompt_options().lang {
                println!("lang = {:?}", lang);
            }
            if let Some(focus) = args.prompt_options().focus {
                println!("focus = {:?}", focus);
            }
            println!("max_tokens = {}", args.effective_max_tokens());
            if let Some(profile_name) = &args.profile {
                println!("active_profile = {:?}", profile_name);
            }
            for (heading, prefix, names) in [
                (
                    "Configured profiles in config.toml",
                    "",
                    crate::config::sorted_keys(&config.profiles),
                ),
                (
                    "Configured custom styles in config.toml",
                    "",
                    crate::config::sorted_keys(&config.styles),
                ),
                (
                    "Configured feed bundles in config.toml",
                    "@",
                    crate::config::sorted_keys(&config.feeds),
                ),
            ] {
                if !names.is_empty() {
                    println!("\n# {heading}:");
                    for name in names {
                        println!("- {prefix}{}", crate::ui::sanitize_title(name));
                    }
                }
            }
        }
        ConfigSubcommand::Init => {
            let default_path = Config::default_config_path();
            let safe_path = sanitize_path(&default_path);
            let hw = crate::system::hardware::HardwareProfile::detect();
            let template = Config::template_for_hardware(hw);
            if !crate::fs_util::write_private_file_exclusive(&default_path, template.as_bytes())? {
                Ui::info(&format!("Config file already exists at {safe_path}"));
                Ui::info(
                    "Tip: Run `srz recommend` to view the recommended context window for your machine.",
                );
            } else {
                Ui::success(&format!(
                    "Initialized config file tailored for your hardware ({:.1} GB RAM, {}) at {safe_path}",
                    hw.total_memory_gb, hw.recommended_context_display
                ));
                Ui::info(&format!(
                    "Model is auto-detected from your server. Example launch: {}",
                    hw.recommended_launch_command
                ));
            }
        }
    }
    Ok(())
}

fn build_cache(args: &Cli, config: &Config) -> Cache {
    let mut cache = Cache::new(!args.no_cache);
    if let Some(ref cache_cfg) = config.cache {
        cache.set_policy(cache_cfg.to_policy());
    }
    cache
}

fn try_cached_summary(
    action: &ResolvedAction<'_>,
    resolved_news: Option<&ResolvedNewsTarget>,
    args: &Cli,
    cache: &Cache,
    model: &str,
) -> Result<bool> {
    if args.no_cache {
        return Ok(false);
    }

    struct CacheProbe<'a> {
        target_type: &'static str,
        id: String,
        fallback_url: Option<String>,
        label: &'a str,
        tags: &'a [String],
    }

    let cache_probe: Option<CacheProbe<'_>> = match action {
        ResolvedAction::Web { url, tags } => Some(CacheProbe {
            target_type: target_type_for_url(url),
            id: (*url).to_string(),
            fallback_url: Some((*url).to_string()),
            label: "summary",
            tags: tags.as_slice(),
        }),
        ResolvedAction::Book {
            title,
            author,
            tags,
        } => Some(CacheProbe {
            target_type: "book",
            id: Cache::book_cache_title(title, *author),
            fallback_url: None,
            label: "book summary",
            tags: tags.as_slice(),
        }),
        ResolvedAction::Document { path, tags } => {
            let (canon, key) = file_info(path);
            key.map(|k| CacheProbe {
                target_type: "file",
                id: k,
                fallback_url: Some(canon),
                label: "summary",
                tags: tags.as_slice(),
            })
        }
        ResolvedAction::News { tags, .. } => resolved_news.map(|rn| CacheProbe {
            target_type: "news",
            id: rn.cache_key.clone(),
            fallback_url: rn.source_url.clone(),
            label: "news briefing",
            tags: tags.as_slice(),
        }),
        _ => None,
    };

    if let Some(probe) = cache_probe
        && let Some(mut cached) =
            cache.get_summary(probe.target_type, &probe.id, &args.prompt_options(), model)
    {
        if !probe.tags.is_empty()
            && let Some(db) = open_db_or_warn(cache)
        {
            match db.add_tags_to_item(cached.id, probe.tags) {
                Ok(merged) if !merged.is_empty() => cached.tags = merged,
                Ok(_) => {}
                Err(err) => Ui::warn(&format!("Failed to merge tags on cached summary: {err:#}")),
            }
        }
        Ui::info(&format!(
            "Loaded {} from local cache (pass `--no-cache` to refresh).",
            probe.label
        ));
        present_summary_outcome(
            SummaryOutcome::from_cached(probe.target_type, cached, probe.fallback_url),
            args,
            cache,
            model,
        )?;
        return Ok(true);
    }

    Ok(false)
}

fn run_browse(args: &Cli, cache: &Cache) -> Result<()> {
    loop {
        let tui_action = {
            let db = cache.open_database()?;
            crate::ui::run_tui(&db, cache)?
        };
        match tui_action {
            crate::ui::TuiAction::Exit => return Ok(()),
            crate::ui::TuiAction::Ask { id } => {
                let scraper = crate::scraper::WebScraper::new()?;
                if let Err(err) = init_llm(args).and_then(|mut llm| {
                    block_on(async {
                        resolve_llm_model(&mut llm, args).await?;
                        let llm = llm.init_with_capabilities(Some(cache)).await;
                        handle_ask(
                            &AskSource::LibraryId(id),
                            None,
                            true,
                            &scraper,
                            &llm,
                            cache,
                            args,
                        )
                        .await
                    })
                }) {
                    print_execution_error("Ask failed", &err);
                }
                println!();
                println_styled(
                    Ui::use_stdout_color(),
                    "2",
                    "Press Enter to return to library...",
                );
                let mut stdin_lock = std::io::stdin().lock();
                let _ = read_line_bounded(&mut stdin_lock, 256);
            }
        }
    }
}

async fn execute_async_action(
    action: &ResolvedAction<'_>,
    resolved_news: Option<&ResolvedNewsTarget>,
    args: &Cli,
    cache: &Cache,
) -> Result<()> {
    let scraper = crate::scraper::WebScraper::new()?;
    let mut llm = init_llm(args)?;
    if args.no_cache {
        Ui::info("Cache bypassed (`--no-cache`). Forcing fresh fetch and generation.");
    }
    resolve_llm_model(&mut llm, args).await?;
    if args.model.is_none() && try_cached_summary(action, resolved_news, args, cache, llm.model())?
    {
        return Ok(());
    }
    let resolved_model = llm.model().to_string();

    let (summary_result, action_tags) = match action {
        ResolvedAction::Web { url, tags } => {
            let (llm, page_res) = join2(
                llm.init_with_capabilities(Some(cache)),
                fetch_url_content(url, &scraper, cache, true),
            )
            .await;
            let res = match page_res {
                Ok(page) => summarize_fetched_web_page(url, page, &llm, args).await,
                Err(err) => Err(err),
            };
            (res, tags.as_slice())
        }
        ResolvedAction::Book {
            title,
            author,
            tags,
        } => {
            let (llm, prep) = join2(
                llm.init_with_capabilities(Some(cache)),
                prepare_book_query(title, *author, &scraper, cache),
            )
            .await;
            (
                summarize_prepared_book(prep, &llm, &scraper, cache, args).await,
                tags.as_slice(),
            )
        }
        other => {
            let llm = llm.init_with_capabilities(Some(cache)).await;
            match other {
                ResolvedAction::Ask {
                    source,
                    question,
                    interactive,
                    ..
                } => {
                    return handle_ask(
                        source,
                        question.as_deref(),
                        *interactive,
                        &scraper,
                        &llm,
                        cache,
                        args,
                    )
                    .await
                    .map_err(|e| e.context("Ask failed"));
                }
                ResolvedAction::Document { path, tags } => (
                    handle_file(path, &scraper, &llm, cache, args).await,
                    tags.as_slice(),
                ),
                ResolvedAction::Stdin { tags } => {
                    (handle_stdin(&scraper, &llm, args).await, tags.as_slice())
                }
                ResolvedAction::News {
                    timeframe,
                    limit,
                    tags,
                    ..
                } => {
                    let rn = resolved_news.context("News target missing")?;
                    (
                        handle_news(rn, *timeframe, *limit, &scraper, &llm, cache, args).await,
                        tags.as_slice(),
                    )
                }
                ResolvedAction::Web { .. }
                | ResolvedAction::Book { .. }
                | ResolvedAction::Subcommand(_) => unreachable!(),
            }
        }
    };

    let mut outcome = summary_result.map_err(|e| e.context("Summarization failed"))?;
    outcome.tags = action_tags.to_vec();
    present_summary_outcome(outcome, args, cache, &resolved_model)
}

pub fn execute(args: Cli, config: Config, config_path: Option<PathBuf>) -> Result<()> {
    let action = args.resolve_action()?;
    let cache = build_cache(&args, &config);

    match &action {
        ResolvedAction::Ask {
            list_chats,
            show_chat,
            delete_chat,
            ..
        } if *list_chats || show_chat.is_some() || delete_chat.is_some() => {
            handle_ask_management(*list_chats, *show_chat, *delete_chat, &cache, args.json)
        }
        ResolvedAction::Subcommand(cmd) => match cmd {
            Commands::Cache { action } => handle_cache(action, &cache),
            Commands::Config { action } => {
                handle_config(*action, &config, config_path.as_deref(), &args)
            }
            Commands::History { limit, tags } => {
                let norm_tags = crate::db::normalize_tags(tags)?;
                handle_history(&cache.open_database()?, *limit, &norm_tags, args.json)
            }
            Commands::Show { id } => handle_show(&cache.open_database()?, *id, &args, &cache),
            Commands::Stats => handle_stats(&cache.open_database()?, args.json),
            Commands::Find { query, tags } => {
                let norm_tags = crate::db::normalize_tags(tags)?;
                handle_find(
                    &cache.open_database()?,
                    query.as_deref().map(str::trim),
                    &norm_tags,
                    &cache,
                    args.json,
                )
            }
            Commands::Recommend => handle_recommend(args.json),
            Commands::Index => handle_index(&cache.open_database()?, &cache, args.open),
            Commands::Export { format, output } => {
                handle_export(&cache.open_database()?, *format, output)
            }
            Commands::Completions { shell } => {
                print!("{}", generate_completions_script(*shell));
                Ok(())
            }
            Commands::Models => block_on(handle_models(&args, args.json)),
            Commands::Doctor => block_on(handle_doctor(
                &args,
                &config,
                config_path.as_deref(),
                &cache,
                args.json,
            )),
            Commands::Upgrade {
                check,
                force,
                version,
            } => block_on(crate::system::upgrade::run_upgrade(
                *check,
                *force,
                version.as_deref(),
                args.json,
            )),
            Commands::Browse => run_browse(&args, &cache),
            Commands::Web { .. }
            | Commands::Document { .. }
            | Commands::Book { .. }
            | Commands::Stdin { .. }
            | Commands::Ask { .. }
            | Commands::News { .. } => unreachable!("resolved to dedicated variants"),
        },
        _ => {
            let resolved_news = match &action {
                ResolvedAction::News {
                    target, timeframe, ..
                } => Some(ResolvedNewsTarget::resolve(target, *timeframe)?),
                _ => None,
            };
            if let Some(model) = args.model.as_deref()
                && try_cached_summary(&action, resolved_news.as_ref(), &args, &cache, model)?
            {
                return Ok(());
            }
            block_on(execute_async_action(
                &action,
                resolved_news.as_ref(),
                &args,
                &cache,
            ))
        }
    }
}

pub fn print_execution_error(action_label: &str, err: &anyhow::Error) {
    let err_msg = format!("{err:#}");
    if err_msg.starts_with(action_label)
        || err_msg.starts_with("Ask failed:")
        || err_msg.starts_with("Summarization failed:")
        || err_msg.starts_with("Failed to ")
    {
        Ui::error(&err_msg);
    } else {
        Ui::error(&format!("{action_label}: {err_msg}"));
    }

    let has_any = |needles: &[&str]| {
        needles
            .iter()
            .any(|n| crate::system::text_util::find_ascii_case_insensitive(&err_msg, n).is_some())
    };
    let is_connection_error = has_any(&[
        "failed to communicate with llm endpoint",
        "failed to reach llm endpoint",
        "connection closed",
        "connection refused",
        "connection error",
        "error trying to connect",
        "listening on port",
    ]);
    let is_model_not_found = has_any(&["local model not detected", "model not detected"])
        || (has_any(&["model"])
            && has_any(&[
                "not found",
                "not loaded",
                "does not exist",
                "no model is loaded",
            ]));
    let is_context_error = has_any(&[
        "context length",
        "context window",
        "maximum context",
        "prompt is too long",
    ]);
    let is_oom_error = has_any(&[
        "out of memory",
        "cuda out of memory",
        "ggml_metal_graph_compute",
    ]);

    let hints: &[&str] = if is_connection_error {
        &[
            "💡 Quick Start: Your local LLM backend is not reachable.",
            "How to resolve:",
            "  • Ensure your LLM server (llama-server, Ollama, etc.) is running.",
            "  • Run `srz doctor` to diagnose backend connectivity.",
            "  • Run `srz recommend` to view recommended models and launch commands.",
        ]
    } else if is_model_not_found {
        &[
            "💡 Quick Start: Local model not detected on your LLM backend.",
            "How to resolve:",
            "  • Check available models:  srz models",
            "  • View recommendations:    srz recommend",
            "  • Diagnose configuration:  srz doctor",
        ]
    } else if is_context_error {
        &[
            "💡 Tip: The input exceeded the LLM's context window.",
            "  • Increase `--ctx-size` in your runner or pass `--context-window <TOKENS>`.",
            "  • Run `srz recommend` for optimal settings on your machine.",
        ]
    } else if is_oom_error {
        &[
            "💡 Tip: Your LLM backend ran out of memory (VRAM/RAM).",
            "  • Try a smaller quantization (e.g. Q4_K_M) or lower context length.",
            "  • Run `srz recommend` for hardware-optimized settings.",
        ]
    } else {
        &[]
    };
    if !hints.is_empty() {
        Ui::info("");
        for line in hints {
            Ui::info(line);
        }
    }
}

fn first_line(text: Option<&clap::builder::StyledStr>) -> String {
    text.and_then(|s| s.to_string().lines().next().map(str::to_string))
        .unwrap_or_default()
}

fn ps_array(words: &str) -> String {
    words
        .split_whitespace()
        .map(|w| format!("'{}'", w.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ")
}

fn possible_vals(arg: &clap::Arg) -> String {
    if arg.get_id().as_str() == "style" {
        return "concise bullets detailed".to_string();
    }
    arg.get_possible_values()
        .into_iter()
        .filter(|pv| !pv.is_hide_set())
        .map(|pv| pv.get_name().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn arg_names(arg: &clap::Arg) -> Vec<String> {
    arg.get_short()
        .map(|c| format!("-{c}"))
        .into_iter()
        .chain(arg.get_long().map(|l| format!("--{l}")))
        .chain(
            arg.get_all_aliases()
                .into_iter()
                .flatten()
                .map(|a| format!("--{a}")),
        )
        .collect()
}

fn join_names(args: &[&clap::Arg]) -> String {
    args.iter()
        .flat_map(|a| arg_names(a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn visible_flags(cmd: &clap::Command, include_global: bool) -> Vec<&clap::Arg> {
    cmd.get_arguments()
        .filter(|a| {
            !a.is_positional()
                && !a.is_hide_set()
                && a.get_id().as_str() != "help"
                && (include_global || !a.is_global_set())
        })
        .collect()
}

fn visible_subcommands(cmd: &clap::Command) -> Vec<&clap::Command> {
    cmd.get_subcommands()
        .filter(|s| !s.is_hide_set() && s.get_name() != "help")
        .collect()
}

fn is_file_arg(arg: &clap::Arg) -> bool {
    matches!(
        arg.get_id().as_str(),
        "config" | "output" | "document" | "path" | "opml"
    )
}

fn fish_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
}

fn zsh_arg(arg: &clap::Arg, indent: &str) -> Option<String> {
    let names = arg_names(arg);
    if names.is_empty() {
        return None;
    }
    let desc = first_line(arg.get_help())
        .replace('\'', "'\\''")
        .replace(':', "\\:")
        .replace('[', "\\[")
        .replace(']', "\\]");
    let takes_val = arg.get_action().takes_values();
    let pvals = possible_vals(arg);
    let val_suffix = if !takes_val {
        String::new()
    } else if !pvals.is_empty() {
        format!(":VALUE:({pvals})")
    } else if is_file_arg(arg) {
        ":FILE:_files".into()
    } else if matches!(arg.get_id().as_str(), "base_url" | "web") {
        ":URL:_urls".into()
    } else {
        let vn = arg
            .get_value_names()
            .and_then(|v| v.first())
            .map_or("VALUE", |s| s.as_str());
        format!(":{vn}:")
    };
    let eq = |n: &str| {
        if takes_val && n.starts_with("--") {
            "="
        } else {
            ""
        }
    };
    Some(if names.len() == 1 {
        format!(
            "{indent}'{}{}[{desc}]{val_suffix}'",
            names[0],
            eq(&names[0])
        )
    } else {
        let brace = names
            .iter()
            .map(|n| format!("{n}{}", eq(n)))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{indent}'({})'{{{brace}}}'[{desc}]{val_suffix}'",
            names.join(" ")
        )
    })
}

fn fish_flags(args: &[&clap::Arg], subcmd: Option<&str>) -> String {
    let mut out = String::new();
    let cond = subcmd
        .map(|s| format!(" -n \"__fish_seen_subcommand_from {s}\""))
        .unwrap_or_default();
    for arg in args {
        let pvals = possible_vals(arg);
        let _ = write!(out, "complete -c srz{cond}");
        if let Some(s) = arg.get_short() {
            let _ = write!(out, " -s {s}");
        }
        if let Some(l) = arg.get_long() {
            let _ = write!(out, " -l {l}");
        }
        if is_file_arg(arg) {
            out.push_str(" -F");
        } else if arg.get_action().takes_values() && pvals.is_empty() {
            out.push_str(" -r");
        }
        if !pvals.is_empty() {
            let _ = write!(out, " -a \"{pvals}\"");
        }
        let _ = writeln!(out, " -d \"{}\"", fish_escape(&first_line(arg.get_help())));
        if let Some(long) = arg.get_long() {
            for alias in arg.get_all_aliases().into_iter().flatten() {
                let _ = writeln!(
                    out,
                    "complete -c srz{cond} -l {alias} -d \"Alias for --{long}\""
                );
            }
        }
    }
    out
}

fn generate_completions_script(shell: Shell) -> String {
    let mut cmd = Cli::command();
    cmd.build();

    let subs = visible_subcommands(&cmd);
    let globals = visible_flags(&cmd, true);
    let join_subs = |list: &[&clap::Command]| {
        list.iter()
            .map(|s| s.get_name())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let cmds_space = join_subs(&subs);
    let flags_space = join_names(&globals);
    let sub_rows: Vec<_> = subs
        .iter()
        .map(|sub| {
            let nested = visible_subcommands(sub);
            let subcmds = join_subs(&nested);
            let mut flags = visible_flags(sub, false);
            for ss in nested {
                flags.extend(visible_flags(ss, false));
            }
            let sflags = join_names(&flags);
            let pos = sub.get_positionals().next();
            let pvals = pos.map(possible_vals).unwrap_or_default();
            (*sub, subcmds, flags, sflags, pos, pvals)
        })
        .collect();

    let mut enum_flags = BTreeMap::new();
    let mut file_flags = BTreeSet::new();
    for arg in globals
        .iter()
        .copied()
        .chain(sub_rows.iter().flat_map(|r| r.2.iter().copied()))
    {
        let pvals = possible_vals(arg);
        if !pvals.is_empty() {
            for name in arg_names(arg) {
                enum_flags.insert(name, pvals.clone());
            }
        }
        if is_file_arg(arg) {
            file_flags.extend(arg_names(arg));
        }
    }

    match shell {
        Shell::Bash => {
            let mut by_vals: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (flag, vals) in &enum_flags {
                by_vals
                    .entry(vals.as_str())
                    .or_default()
                    .push(flag.as_str());
            }
            let mut prev_cases: String = by_vals
                .into_iter()
                .map(|(vals, flags)| format!("        {}) COMPREPLY=( $(compgen -W \"{vals}\" -- ${{cur}}) ); return 0 ;;\n", flags.join("|")))
                .collect();
            if !file_flags.is_empty() {
                let flags: Vec<&str> = file_flags.iter().map(String::as_str).collect();
                let _ = writeln!(
                    prev_cases,
                    "        {}) COMPREPLY=( $(compgen -f -- ${{cur}}) ); return 0 ;;",
                    flags.join("|")
                );
            }
            let sub_cases: String = sub_rows
                .iter()
                .filter_map(|(sub, subcmds, _, sflags, pos, pvals)| {
                    let arm = if !subcmds.is_empty() {
                        format!("if [[ ${{COMP_CWORD}} -eq 2 ]]; then COMPREPLY=( $(compgen -W \"{subcmds}\" -- ${{cur}}) ); else COMPREPLY=( $(compgen -W \"{sflags} ${{opts}}\" -- ${{cur}}) ); fi; return 0")
                    } else if !pvals.is_empty() {
                        format!("COMPREPLY=( $(compgen -W \"{pvals}\" -- ${{cur}}) ); return 0")
                    } else if pos.is_some_and(is_file_arg) {
                        "COMPREPLY=( $(compgen -f -- ${cur}) ); return 0".into()
                    } else if !sflags.is_empty() {
                        format!("COMPREPLY=( $(compgen -W \"{sflags} ${{opts}}\" -- ${{cur}}) ); return 0")
                    } else {
                        return None;
                    };
                    Some(format!("        {}) {arm} ;;\n", sub.get_name()))
                })
                .collect();
            format!(
                "_srz() {{\n    local cur prev opts cmds\n    COMPREPLY=()\n    cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n    prev=\"${{COMP_WORDS[COMP_CWORD-1]}}\"\n    cmds=\"{cmds_space}\"\n    opts=\"{flags_space}\"\n    if [[ ${{COMP_CWORD}} -eq 1 ]] ; then COMPREPLY=( $(compgen -W \"${{cmds}} ${{opts}}\" -- ${{cur}}) ); return 0; fi\n    case \"${{prev}}\" in\n{prev_cases}    esac\n    case \"${{COMP_WORDS[1]}}\" in\n{sub_cases}    esac\n    COMPREPLY=( $(compgen -W \"${{opts}}\" -- ${{cur}}) )\n}}\ncomplete -F _srz -o bashdefault -o default srz\n"
            )
        }
        Shell::Zsh => {
            let cmd_entries: String = subs
                .iter()
                .map(|s| {
                    format!(
                        "        '{}:{}'\n",
                        s.get_name().replace('\'', "'\\''"),
                        first_line(s.get_about()).replace('\'', "'\\''")
                    )
                })
                .collect();
            let arg_entries = globals
                .iter()
                .filter_map(|a| zsh_arg(a, "        "))
                .collect::<Vec<_>>()
                .join(" \\\n");
            let sub_cases: String = sub_rows
                .iter()
                .map(|(sub, subcmds, flags, _, pos, pvals)| {
                    let mut parts: Vec<String> =
                        flags.iter().filter_map(|a| zsh_arg(a, "")).collect();
                    if !subcmds.is_empty() {
                        parts.push(format!("'1: :({subcmds})'"));
                    } else if !pvals.is_empty() {
                        parts.push(format!("'1: :({pvals})'"));
                    } else if let Some(p) = pos {
                        if is_file_arg(p) {
                            parts.push("'*:FILE:_files'".into());
                        } else if p.get_id().as_str() == "url" {
                            parts.push("'*:URL:_urls'".into());
                        } else if let Some(vn) = p.get_value_names().and_then(|v| v.first()) {
                            parts.push(format!("'*:{}::'", vn.as_str()));
                        }
                    }
                    let act = if parts.is_empty() {
                        "_arguments".into()
                    } else {
                        format!("_arguments {}", parts.join(" "))
                    };
                    format!("                {}) {act} ;;\n", sub.get_name())
                })
                .collect();
            format!(
                "#compdef srz\n_srz() {{\n    local -a commands\n    commands=(\n{cmd_entries}    )\n    _arguments -C \\\n{arg_entries} \\\n        '1: :->command' '*:: :->args'\n    case $state in\n        command) _describe -t commands 'srz commands' commands ;;\n        args) case $line[1] in\n{sub_cases}            *) _files ;;\n        esac ;;\n    esac\n}}\n_srz \"$@\"\n"
            )
        }
        Shell::Fish => {
            let mut out = String::from("complete -c srz -f\n");
            for (sub, subcmds, flags, _, pos, pvals) in &sub_rows {
                let name = sub.get_name();
                let desc = fish_escape(&first_line(sub.get_about()));
                let _ = writeln!(
                    out,
                    "complete -c srz -n \"__fish_use_subcommand\" -a \"{name}\" -d \"{desc}\""
                );
                if !subcmds.is_empty() {
                    let _ = writeln!(
                        out,
                        "complete -c srz -n \"__fish_seen_subcommand_from {name}\" -a \"{subcmds}\""
                    );
                }
                if !pvals.is_empty() {
                    let _ = writeln!(
                        out,
                        "complete -c srz -n \"__fish_seen_subcommand_from {name}\" -a \"{pvals}\""
                    );
                } else if pos.is_some_and(is_file_arg) {
                    let _ = writeln!(
                        out,
                        "complete -c srz -n \"__fish_seen_subcommand_from {name}\" -F"
                    );
                }
                out.push_str(&fish_flags(flags, Some(name)));
            }
            out.push_str(&fish_flags(&globals, None));
            out
        }
        Shell::PowerShell => {
            let prev_cases: String = enum_flags
                .iter()
                .map(|(f, v)| format!("            '{f}' {{ @({}) }}\n", ps_array(v)))
                .collect();
            let sub_cases: String = sub_rows
                .iter()
                .filter_map(|(sub, subcmds, _, sflags, _, pvals)| {
                    let val = if !subcmds.is_empty() {
                        format!(
                            "if ($prevIndex -eq 1) {{ @({}) }} else {{ @({}) + $flags }}",
                            ps_array(subcmds),
                            ps_array(sflags)
                        )
                    } else if !pvals.is_empty() {
                        format!("@({})", ps_array(pvals))
                    } else if !sflags.is_empty() {
                        format!("@({}) + $flags", ps_array(sflags))
                    } else {
                        return None;
                    };
                    Some(format!("            '{}' {{ {val} }}\n", sub.get_name()))
                })
                .collect();
            format!(
                "Register-ArgumentCompleter -Native -CommandName 'srz' -ScriptBlock {{\n    param($wordToComplete, $commandAst, $cursorPosition)\n    $commands = @({cmds})\n    $flags = @({flags})\n    $elements = $commandAst.CommandElements\n    $prevIndex = if ([string]::IsNullOrEmpty($wordToComplete)) {{ $elements.Count - 1 }} else {{ $elements.Count - 2 }}\n    $vals = if ($prevIndex -lt 1) {{ $commands + $flags }} else {{\n        switch ($elements[$prevIndex].Extent.Text) {{\n{prev_cases}            default {{ switch ($elements[1].Extent.Text) {{\n{sub_cases}                default {{ $flags }}\n            }} }}\n        }}\n    }}\n    $vals | Where-Object {{ $_ -like \"$wordToComplete*\" }} | ForEach-Object {{ [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }}\n}}\n",
                cmds = ps_array(&cmds_space),
                flags = ps_array(&flags_space),
            )
        }
        Shell::Elvish => {
            let mut branches = String::new();
            let mut push = |cond: String, body: &str| {
                let kw = if branches.is_empty() { "if" } else { "} elif" };
                let _ = writeln!(branches, "        {kw} {cond} {{ put {body}");
            };
            for (flag, vals) in &enum_flags {
                push(format!("(== $prev {flag})"), vals);
            }
            for (sub, subcmds, _, sflags, _, pvals) in &sub_rows {
                let words = if !subcmds.is_empty() {
                    format!("{subcmds} {sflags} {flags_space}")
                } else if !pvals.is_empty() {
                    pvals.clone()
                } else if !sflags.is_empty() {
                    format!("{sflags} {flags_space}")
                } else {
                    continue;
                };
                push(format!("(== $words[1] {})", sub.get_name()), &words);
            }
            format!(
                "set edit:completion:arg-completer[srz] = {{|@words|\n    var num-words = (count $words)\n    if (== $num-words 2) {{ put {cmds_space} {flags_space}\n    }} elif (>= $num-words 3) {{\n        var prev = $words[-2]\n{branches}        }} else {{ put {flags_space} }}\n    }}\n}}\n"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_completions_match_cli_surface() {
        let mut cmd = Cli::command();
        cmd.build();
        let subs = visible_subcommands(&cmd);

        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::PowerShell,
            Shell::Elvish,
        ] {
            let script = generate_completions_script(shell);
            for sub in &subs {
                assert!(
                    script.contains(sub.get_name()),
                    "{shell:?} missing {}",
                    sub.get_name()
                );
            }
            for req in [
                "bullets",
                "--paging",
                "--plain",
                "--check",
                "--reset-db",
                "--older-than",
                "--limit",
                "--output",
                "--web",
                "--lang",
                "--focus",
                "--tag",
                "--sources",
                "--opml",
            ] {
                let exp = if matches!(shell, Shell::Fish) && req.starts_with("--") {
                    format!("-l {}", &req[2..])
                } else {
                    req.to_string()
                };
                assert!(script.contains(&exp), "{shell:?} missing '{exp}'");
            }
        }
        let bash = generate_completions_script(Shell::Bash);
        let compgen_f_line = bash
            .lines()
            .find(|l| l.contains("compgen -f --"))
            .expect("bash completion file case");
        let file_tokens: Vec<&str> = compgen_f_line
            .trim()
            .split(')')
            .next()
            .unwrap()
            .split('|')
            .collect();
        assert_eq!(file_tokens.iter().filter(|&&f| f == "--output").count(), 1);
        assert_eq!(file_tokens.iter().filter(|&&f| f == "-o").count(), 1);
        assert!(generate_completions_script(Shell::PowerShell).contains("$prevIndex -lt 1"));
        assert!(generate_completions_script(Shell::Elvish).contains(">= $num-words 3"));
    }

    #[test]
    fn test_cache_clean_and_reset_db() {
        let tmp = crate::fs_util::tempdir().unwrap();
        let cache = Cache::with_dir(tmp.path().to_path_buf(), true);
        let db = cache.open_database().unwrap();
        db.record_summary(
            &crate::storage::make_summary(
                "web",
                "Lock Safety",
                None,
                Some("https://example.com"),
                "Summary text",
            ),
            None,
            None,
        )
        .unwrap();
        assert_eq!(db.get_stats().unwrap().total_summaries, 1);

        handle_cache(&CacheCommand::Clean { reset_db: true }, &cache).unwrap();
        assert_eq!(db.get_stats().unwrap().total_summaries, 0);
    }

    #[test]
    fn test_try_cached_summary_merges_tags() {
        use clap::Parser;

        let tmp = crate::fs_util::tempdir().unwrap();
        let cache = Cache::with_dir(tmp.path().to_path_buf(), true);
        let db = cache.open_database().unwrap();
        let url = "https://example.com/cached";
        let id = db
            .record_summary(
                &crate::db::NewSummaryRecord {
                    tags: &["initial".into()],
                    ..crate::storage::make_summary(
                        "web",
                        "Cached Page",
                        None,
                        Some(url),
                        "Cached summary text.",
                    )
                },
                Some(url),
                None,
            )
            .unwrap();

        let out_file = tmp.path().join("out.md");
        let mut args = Cli::parse_from([
            "srz",
            "web",
            url,
            "--tag",
            "rust",
            "--output",
            &out_file.display().to_string(),
        ]);
        args.model = Some("gemma-4".into());
        let action = args.resolve_action().unwrap();
        assert!(try_cached_summary(&action, None, &args, &cache, "gemma-4").unwrap());
        let updated = db.get_library_item_by_id(id).unwrap().unwrap();
        assert_eq!(updated.tags, vec!["initial", "rust"]);

        // Exceeding MAX_TAGS_PER_ITEM warns cleanly while still returning the cached summary.
        let overflow_tags: Vec<String> = (1..=crate::db::MAX_TAGS_PER_ITEM)
            .map(|n| format!("--tag=extra{n}"))
            .collect();
        let mut overflow_argv = vec![
            "srz".to_string(),
            "web".to_string(),
            url.to_string(),
            "--output".to_string(),
            out_file.display().to_string(),
        ];
        overflow_argv.extend(overflow_tags);
        let mut overflow_args = Cli::parse_from(overflow_argv);
        overflow_args.model = Some("gemma-4".into());
        let overflow_action = overflow_args.resolve_action().unwrap();
        assert!(
            try_cached_summary(&overflow_action, None, &overflow_args, &cache, "gemma-4").unwrap()
        );
        assert_eq!(
            db.get_library_item_by_id(id).unwrap().unwrap().tags,
            vec!["initial", "rust"]
        );
    }

    #[test]
    fn test_read_line_bounded_enforces_limit() {
        let mut ok_reader = std::io::Cursor::new(b"hello\n");
        assert_eq!(read_line_bounded(&mut ok_reader, 6).unwrap(), "hello\n");
        let mut eof_reader = std::io::Cursor::new(b"");
        assert_eq!(read_line_bounded(&mut eof_reader, 6).unwrap(), "");
        let mut long_reader = std::io::Cursor::new(b"1234567\n");
        assert!(read_line_bounded(&mut long_reader, 6).is_err());
    }
}
