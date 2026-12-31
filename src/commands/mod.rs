mod ask;
mod completions;
mod diagnostics;
mod library;
mod summarize;

use crate::cache::Cache;
use crate::config::{AskSource, CacheCommand, Cli, Config, ConfigSubcommand, ResolvedAction};
use crate::ui::{Ui, sanitize_path};
use anyhow::{Context, Result};
use serde::Serialize;
use std::future::Future;
use std::io::{BufRead as _, IsTerminal as _, Read as _, Write as _};
use std::path::{Path, PathBuf};

use ask::{handle_ask, handle_ask_management};
use completions::generate_completions_script;
use diagnostics::{handle_doctor, handle_models, handle_recommend};
use library::{
    handle_export, handle_find, handle_history, handle_index, handle_show, handle_stats,
    update_index_dashboard,
};
use summarize::{
    ResolvedNewsTarget, SummaryOutcome, fetch_news_sources, fetch_url_content, file_info,
    load_file_with_cache, prepare_book_query, present_summary_outcome, read_stdin_content,
    summarize_fetched_news, summarize_fetched_web_page, summarize_loaded_file,
    summarize_prepared_book, summarize_stdin, target_type_for_url,
};

#[derive(Default)]
pub(super) struct LazyScraper(Option<crate::scraper::WebScraper>);

impl LazyScraper {
    pub(super) fn get(&mut self) -> Result<&crate::scraper::WebScraper> {
        match self.0 {
            Some(ref s) => Ok(s),
            None => Ok(self.0.insert(crate::scraper::WebScraper::new()?)),
        }
    }
}

pub(super) fn print_json<T: Serialize>(val: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(val)?);
    Ok(())
}

pub(super) fn print_json_line<T: Serialize>(val: &T) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", serde_json::to_string(val)?)?;
    out.flush()?;
    Ok(())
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
            if args.json {
                let path = config_path
                    .map(Path::to_path_buf)
                    .unwrap_or_else(Config::default_config_path);
                let opts = args.prompt_options();
                return print_json(&serde_json::json!({
                    "base_url": args.base_url,
                    "model": args.model,
                    "style": args.style,
                    "lang": opts.lang,
                    "focus": opts.focus,
                    "max_tokens": args.effective_max_tokens(),
                    "context_window": args.context_window,
                    "active_profile": args.profile,
                    "config_path": path,
                    "config_exists": path.exists(),
                    "profiles": crate::config::sorted_keys(&config.profiles),
                    "custom_styles": crate::config::sorted_keys(&config.styles),
                    "feed_bundles": crate::config::sorted_keys(&config.feeds),
                }));
            }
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
                let mut scraper = LazyScraper::default();
                if let Err(err) = init_llm(args).and_then(|mut llm| {
                    block_on(async {
                        resolve_llm_model(&mut llm, args).await?;
                        handle_ask(
                            &AskSource::LibraryId(id),
                            None,
                            true,
                            &mut scraper,
                            llm,
                            cache,
                            args,
                        )
                        .await
                    })
                }) {
                    print_execution_error("Ask failed", &err);
                }
                println!();
                Ui::print_dim_line(false, "Press Enter to return to library...");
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
    let mut scraper = LazyScraper::default();

    let (summary_result, action_tags) = match action {
        ResolvedAction::Web { url, tags } => {
            let scraper_ref = scraper.get()?;
            let (llm, page_res) = join2(
                llm.init_with_capabilities(),
                fetch_url_content(url, scraper_ref, cache, true),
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
            let scraper_ref = scraper.get()?;
            let (llm, prep) = join2(
                llm.init_with_capabilities(),
                prepare_book_query(title, *author, scraper_ref, cache),
            )
            .await;
            (
                summarize_prepared_book(prep, &llm, scraper_ref, cache, args).await,
                tags.as_slice(),
            )
        }
        ResolvedAction::Document { path, tags } => {
            let (llm, load_res) = join2(
                llm.init_with_capabilities(),
                load_file_with_cache(path, cache),
            )
            .await;
            let res = match load_res {
                Ok((doc, file_key, canonical)) => {
                    summarize_loaded_file(path, doc, file_key, canonical, &llm, args).await
                }
                Err(err) => Err(err),
            };
            (res, tags.as_slice())
        }
        ResolvedAction::Stdin { tags } => {
            let (llm, stdin_res) = join2(llm.init_with_capabilities(), read_stdin_content()).await;
            let res = match stdin_res {
                Ok((content, word_count, title)) => {
                    summarize_stdin(content, word_count, title, &llm, args).await
                }
                Err(err) => Err(err),
            };
            (res, tags.as_slice())
        }
        ResolvedAction::News {
            timeframe,
            limit,
            tags,
            ..
        } => {
            let rn = resolved_news.context("News target missing")?;
            let scraper_ref = scraper.get()?;
            let (llm, sources_res) = join2(
                llm.init_with_capabilities(),
                fetch_news_sources(rn, *timeframe, *limit, scraper_ref, cache),
            )
            .await;
            let res = match sources_res {
                Ok(sources) => summarize_fetched_news(rn, *timeframe, sources, &llm, args).await,
                Err(err) => Err(err),
            };
            (res, tags.as_slice())
        }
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
                &mut scraper,
                llm,
                cache,
                args,
            )
            .await
            .map_err(|e| e.context("Ask failed"));
        }
        ResolvedAction::Cache(_)
        | ResolvedAction::Config(_)
        | ResolvedAction::History { .. }
        | ResolvedAction::Show { .. }
        | ResolvedAction::Stats
        | ResolvedAction::Find { .. }
        | ResolvedAction::Models
        | ResolvedAction::Doctor
        | ResolvedAction::Recommend
        | ResolvedAction::Index
        | ResolvedAction::Browse
        | ResolvedAction::Export { .. }
        | ResolvedAction::Completions { .. }
        | ResolvedAction::Upgrade { .. } => return Ok(()),
    };

    let mut outcome = summary_result.map_err(|e| e.context("Summarization failed"))?;
    outcome.tags = action_tags.to_vec();
    present_summary_outcome(outcome, args, cache, &resolved_model)
}

pub fn execute(args: Cli, config: Config, config_path: Option<PathBuf>) -> Result<()> {
    let action = args.resolve_action(&config)?;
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
        ResolvedAction::Cache(action) => handle_cache(action, &cache),
        ResolvedAction::Config(action) => {
            handle_config(*action, &config, config_path.as_deref(), &args)
        }
        ResolvedAction::History { limit, tags } => {
            handle_history(&cache.open_database()?, *limit, tags, args.json)
        }
        ResolvedAction::Show { id } => handle_show(&cache.open_database()?, *id, &args, &cache),
        ResolvedAction::Stats => handle_stats(&cache.open_database()?, args.json),
        ResolvedAction::Find { query, tags } => {
            handle_find(&cache.open_database()?, *query, tags, &cache, args.json)
        }
        ResolvedAction::Recommend => handle_recommend(args.json),
        ResolvedAction::Index => handle_index(&cache.open_database()?, &cache, args.open),
        ResolvedAction::Export { format, output } => {
            handle_export(&cache.open_database()?, *format, output)
        }
        ResolvedAction::Completions { shell } => {
            print!("{}", generate_completions_script(*shell));
            Ok(())
        }
        ResolvedAction::Models => block_on(handle_models(&args, args.json)),
        ResolvedAction::Doctor => block_on(handle_doctor(
            &args,
            &config,
            config_path.as_deref(),
            &cache,
            args.json,
        )),
        ResolvedAction::Upgrade {
            check,
            force,
            version,
        } => block_on(crate::system::upgrade::run_upgrade(
            *check, *force, *version, args.json,
        )),
        ResolvedAction::Browse => run_browse(&args, &cache),
        ResolvedAction::Web { .. }
        | ResolvedAction::Document { .. }
        | ResolvedAction::Book { .. }
        | ResolvedAction::Stdin { .. }
        | ResolvedAction::Ask { .. }
        | ResolvedAction::News { .. } => {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let action = args.resolve_action(&Config::default()).unwrap();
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
        let overflow_action = overflow_args.resolve_action(&Config::default()).unwrap();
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
