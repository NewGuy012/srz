use clap::{CommandFactory, FromArgMatches, Parser};
use srz::config::{
    AskSource, CacheCommand, Cli, Commands, Config, NewsTimeframe, PagingMode, ResolvedAction,
    SummaryStyle,
};
use srz::engine::llm::StreamMode;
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
        },
    );
    check_cmd("srz stdin", ResolvedAction::Stdin);
    check_cmd(
        "srz document Cargo.toml",
        ResolvedAction::Document {
            path: "Cargo.toml".into(),
        },
    );
    check_cmd(
        "srz book Dune --author Herbert",
        ResolvedAction::Book {
            title: "Dune",
            author: Some("Herbert"),
        },
    );
    check_cmd(
        "srz news ai -t day -l 8",
        ResolvedAction::News {
            topic: "ai".into(),
            timeframe: NewsTimeframe::Day,
            limit: 8,
        },
    );

    for (cmd, source, q, interactive, resume) in [
        (
            "srz ask --web https://a.com Why?",
            AskSource::Web("https://a.com".into()),
            Some("Why?"),
            false,
            None,
        ),
        (
            "srz ask --document assets/document.pdf -i",
            AskSource::Document("assets/document.pdf".into()),
            None,
            true,
            None,
        ),
        (
            "srz ask --book Hobbit --author Tolkien",
            AskSource::Book {
                title: "Hobbit".into(),
                author: Some("Tolkien".into()),
            },
            None,
            false,
            None,
        ),
        (
            "srz ask --library rust 1.0?",
            AskSource::LibraryQuery("rust".into()),
            Some("1.0?"),
            false,
            None,
        ),
        (
            "srz ask --resume 42",
            AskSource::Latest,
            None,
            true,
            Some(42),
        ),
    ] {
        check_cmd(
            cmd,
            ResolvedAction::Ask {
                source,
                question: q.map(str::to_string),
                interactive,
                list_chats: false,
                resume,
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
        "srz book Dune --style super-long",
        "srz ask --web https://a.com --document a.txt",
        "srz ask target question",
    ] {
        assert!(
            Cli::try_parse_from(bad.split_whitespace()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn test_cli_global_flags_and_stream_mode() {
    let cli = Cli::parse_from(["srz", "book", "Dune"]);
    assert_eq!(cli.style, SummaryStyle::Concise);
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
        "base_url = \"http://localhost:11434/v1\"\nmodel = \"llama3:8b\"\nstyle = \"bullets\"\n\
         [cache]\nmax_size_mb = 750\npages_ttl_days = 3\nnews_ttl_hours = 4\nauto_prune = false\n\
         [profiles.deep]\nmodel = \"deepseek-r1:14b\"\nstyle = \"detailed\"\ncontext_window = 65536\n",
    )
    .unwrap();
    let policy = config.cache.as_ref().unwrap().to_policy();
    assert_eq!(policy.max_bytes, 750 * 1024 * 1024);
    assert_eq!(policy.pages_ttl, Duration::from_secs(3 * 86400));
    assert_eq!(policy.news_ttl, Duration::from_secs(4 * 3600));
    assert_eq!(policy.auto_prune_interval, Duration::MAX);

    let apply = |cmd: &str| {
        let v: Vec<_> = cmd.split_whitespace().collect();
        let m = Cli::command().get_matches_from(v);
        let mut args = Cli::from_arg_matches(&m).unwrap();
        args.apply_config(&config, Some(&m)).map(|()| args)
    };
    let args = apply("srz book Dune --base-url http://cli/v1 --profile deep").unwrap();
    assert_eq!(args.base_url, "http://cli/v1");
    assert_eq!(args.model, "deepseek-r1:14b");
    assert_eq!(args.style, SummaryStyle::Detailed);
    assert_eq!(args.context_window, Some(65536));
    assert!(apply("srz book Dune --profile nope").is_err());
}
