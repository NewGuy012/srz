use clap::{CommandFactory, FromArgMatches, Parser};
use srz::config::{
    AskSource, CacheCommand, Cli, Commands, Config, NewsTarget, NewsTimeframe, PagingMode,
    ResolvedAction, SummaryStyle,
};
use srz::engine::llm::StreamMode;
use std::path::PathBuf;
use std::time::Duration;

fn check_action(argv: &[&str], expected: ResolvedAction<'_>) {
    assert_eq!(Cli::parse_from(argv).resolve_action().unwrap(), expected);
}

#[test]
fn test_cli_action_resolution_and_validation() {
    let check_cmd = |cmd: &str, expected: ResolvedAction<'_>| {
        let v: Vec<_> = cmd.split_whitespace().collect();
        check_action(&v, expected);
    };
    check_cmd(
        "srz web https://a.com",
        ResolvedAction::Web {
            url: "https://a.com",
            tags: vec![],
        },
    );
    check_cmd(
        "srz web https://a.com --tag rust --tag perf",
        ResolvedAction::Web {
            url: "https://a.com",
            tags: vec!["perf".into(), "rust".into()],
        },
    );
    check_cmd("srz stdin", ResolvedAction::Stdin { tags: vec![] });
    check_cmd(
        "srz document Cargo.toml",
        ResolvedAction::Document {
            path: "Cargo.toml".into(),
            tags: vec![],
        },
    );
    check_cmd(
        "srz book Dune --author Herbert",
        ResolvedAction::Book {
            title: "Dune",
            author: Some("Herbert"),
            tags: vec![],
        },
    );
    check_cmd(
        "srz news ai -t day -l 8",
        ResolvedAction::News {
            target: NewsTarget::TopicOrFeed("ai".into()),
            timeframe: NewsTimeframe::Day,
            limit: 8,
            tags: vec![],
        },
    );
    check_cmd(
        "srz news --opml subs.opml",
        ResolvedAction::News {
            target: NewsTarget::Opml {
                path: PathBuf::from("subs.opml"),
            },
            timeframe: NewsTimeframe::All,
            limit: 5,
            tags: vec![],
        },
    );
    assert!(matches!(
        Cli::parse_from(["srz", "show", "42"])
            .resolve_action()
            .unwrap(),
        ResolvedAction::Subcommand(Commands::Show { id: 42 })
    ));
    assert!(matches!(
        Cli::parse_from(["srz", "find", "--tag", "rust"])
            .resolve_action()
            .unwrap(),
        ResolvedAction::Subcommand(Commands::Find { .. })
    ));
    assert!(
        Cli::parse_from(["srz", "show", "0"])
            .resolve_action()
            .is_err()
    );
    assert!(Cli::parse_from(["srz", "find"]).resolve_action().is_err());

    for (cmd, source, q, interactive) in [
        (
            "srz ask --web https://a.com Why?",
            AskSource::Web("https://a.com".into()),
            Some("Why?"),
            false,
        ),
        (
            "srz ask --document assets/document.pdf -i",
            AskSource::Document("assets/document.pdf".into()),
            None,
            true,
        ),
        (
            "srz ask --book Hobbit --author Tolkien",
            AskSource::Book {
                title: "Hobbit".into(),
                author: Some("Tolkien".into()),
            },
            None,
            false,
        ),
        (
            "srz ask --library rust 1.0?",
            AskSource::LibraryScope {
                query: Some("rust".into()),
                tags: vec![],
                max_sources: 5,
            },
            Some("1.0?"),
            false,
        ),
        (
            "srz ask --library rust --tag perf --sources 3 Compare?",
            AskSource::LibraryScope {
                query: Some("rust".into()),
                tags: vec!["perf".into()],
                max_sources: 3,
            },
            Some("Compare?"),
            false,
        ),
        (
            "srz ask --tag rust Summary?",
            AskSource::LibraryScope {
                query: None,
                tags: vec!["rust".into()],
                max_sources: 5,
            },
            Some("Summary?"),
            false,
        ),
        ("srz ask --resume 42", AskSource::Resume(42), None, true),
    ] {
        check_cmd(
            cmd,
            ResolvedAction::Ask {
                source,
                question: q.map(str::to_string),
                interactive,
                list_chats: false,
                show_chat: None,
                delete_chat: None,
            },
        );
    }

    assert!(matches!(
        Cli::parse_from(["srz", "cache", "clean", "--reset-db"])
            .resolve_action()
            .unwrap(),
        ResolvedAction::Subcommand(Commands::Cache {
            action: CacheCommand::Clean { reset_db: true }
        })
    ));

    for bad in [
        "srz",
        "srz Dune",
        "srz --unknown-flag-xyz",
        "srz ask --web https://a.com --document a.txt",
        "srz ask target question",
    ] {
        assert!(
            Cli::try_parse_from(bad.split_whitespace()).is_err(),
            "{bad}"
        );
    }
    for bad_resolve in [
        "srz book Dune --style super-long",
        "srz ask --web https://a.com --tag rust",
        "srz ask --tag rust --resume 1",
        "srz ask --library rust --sources 0",
        "srz ask --library rust --sources 99",
    ] {
        assert!(
            Cli::parse_from(bad_resolve.split_whitespace())
                .resolve_action()
                .is_err(),
            "{bad_resolve}"
        );
    }
}

#[test]
fn test_cli_global_flags_and_stream_mode() {
    let cli = Cli::parse_from(["srz", "book", "Dune"]);
    assert_eq!(cli.style, "concise");
    assert_eq!(cli.paging, PagingMode::Auto);
    assert_eq!(
        Cli::parse_from(["srz", "book", "Dune", "--style", "detailed"]).effective_max_tokens(),
        SummaryStyle::Detailed.default_max_tokens()
    );
    assert!(matches!(cli.stream_mode("Dune"), StreamMode::Buffered));
    assert!(matches!(
        Cli::parse_from(["srz", "book", "Dune", "--stream"]).stream_mode("Dune"),
        StreamMode::Stdout {
            header_title: "Dune"
        }
    ));
    assert!(matches!(
        Cli::parse_from(["srz", "book", "Dune", "--stream", "--json"]).stream_mode("Dune"),
        StreamMode::Buffered
    ));
}

#[test]
fn test_config_toml_deserialization_and_cli_merge() {
    let config: Config = toml::from_str(
        "base_url = \"http://localhost:11434/v1\"\nmodel = \"llama3:8b\"\nstyle = \"bullets\"\nlang = \"English\"\n\
         [cache]\nmax_size_mb = 750\npages_ttl_days = 3\nnews_ttl_hours = 4\nauto_prune = false\n\
         [profiles.deep]\nmodel = \"deepseek-r1:14b\"\nstyle = \"detailed\"\ncontext_window = 65536\n\
         [styles.pr-review]\nprompt = \"Review diff for bugs and regressions.\"\nmax_tokens = 1234\n\
         [feeds.morning]\nsources = [\"rust programming\", \"https://lobste.rs/rss\"]\ntimeframe = \"week\"\nlimit = 12\n",
    )
    .unwrap();
    let policy = config.cache.as_ref().unwrap().to_policy();
    assert_eq!(policy.max_bytes, 750 * 1024 * 1024);
    assert_eq!(policy.pages_ttl, Duration::from_secs(3 * 86400));
    assert_eq!(policy.news_ttl, Duration::from_secs(4 * 3600));
    assert_eq!(policy.auto_prune_interval, Duration::MAX);

    let apply = |argv: &[&str]| {
        let m = Cli::command().get_matches_from(argv);
        let mut args = Cli::from_arg_matches(&m).unwrap();
        args.apply_config(&config, Some(&m)).map(|()| args)
    };
    let args = apply(&[
        "srz",
        "book",
        "Dune",
        "--base-url",
        "http://cli/v1",
        "--profile",
        "deep",
    ])
    .unwrap();
    assert_eq!(args.base_url, "http://cli/v1");
    assert_eq!(args.model, "deepseek-r1:14b");
    assert_eq!(args.style, "detailed");
    assert_eq!(args.lang.as_deref(), Some("English"));
    assert_eq!(args.context_window, Some(65536));

    let custom = apply(&[
        "srz",
        "stdin",
        "--style",
        "pr-review",
        "--lang",
        "Japanese",
        "--focus",
        "security regressions",
    ])
    .unwrap();
    assert_eq!(custom.style, "pr-review");
    assert_eq!(custom.effective_max_tokens(), 1234);
    let opts = custom.prompt_options();
    assert!(!opts.style.is_builtin);
    assert_eq!(opts.lang.as_deref(), Some("Japanese"));
    assert_eq!(opts.focus.as_deref(), Some("security regressions"));
    assert!(opts.cache_fingerprint().is_some());
    assert!(apply(&["srz", "book", "Dune", "--profile", "nope"]).is_err());
    assert!(apply(&["srz", "book", "Dune", "--style", "missing-style"]).is_err());

    let bundle_default = apply(&["srz", "news", "@morning"]).unwrap();
    assert_eq!(
        bundle_default.resolve_action().unwrap(),
        ResolvedAction::News {
            target: NewsTarget::Bundle {
                name: "morning".into(),
                sources: vec!["rust programming".into(), "https://lobste.rs/rss".into(),],
            },
            timeframe: NewsTimeframe::Week,
            limit: 12,
            tags: vec![],
        }
    );

    let bundle_override = apply(&["srz", "news", "@morning", "-t", "month", "-l", "3"]).unwrap();
    assert_eq!(
        bundle_override.resolve_action().unwrap(),
        ResolvedAction::News {
            target: NewsTarget::Bundle {
                name: "morning".into(),
                sources: vec!["rust programming".into(), "https://lobste.rs/rss".into(),],
            },
            timeframe: NewsTimeframe::Month,
            limit: 3,
            tags: vec![],
        }
    );
}
