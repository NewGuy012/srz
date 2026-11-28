use clap::{CommandFactory, FromArgMatches, Parser};
use srz::config::{
    AskSource, CacheCommand, Cli, Commands, Config, NewsTimeframe, PagingMode, ResolvedAction,
    SummaryStyle,
};
use srz::engine::llm::StreamMode;
use std::path::PathBuf;
use std::time::Duration;

fn ask_action(
    source: AskSource,
    question: Option<&str>,
    interactive: bool,
    resume: Option<i64>,
) -> ResolvedAction<'static> {
    ResolvedAction::Ask {
        source,
        question: question.map(str::to_string),
        interactive,
        list_chats: false,
        resume,
        show_chat: None,
        delete_chat: None,
    }
}

#[test]
fn test_cli_action_resolution_and_validation() {
    for (argv, expected) in [
        (
            &["srz", "web", "https://example.com/article"][..],
            ResolvedAction::Web {
                url: "https://example.com/article",
            },
        ),
        (&["srz", "stdin"][..], ResolvedAction::Stdin),
        (
            &["srz", "document", "Cargo.toml"][..],
            ResolvedAction::Document {
                path: PathBuf::from("Cargo.toml"),
            },
        ),
        (
            &["srz", "book", "Dune", "--author", "Frank Herbert"][..],
            ResolvedAction::Book {
                title: "Dune",
                author: Some("Frank Herbert"),
            },
        ),
        (
            &["srz", "news", "ai", "-t", "day", "-l", "8"][..],
            ResolvedAction::News {
                topic: "ai".to_string(),
                timeframe: NewsTimeframe::Day,
                limit: 8,
            },
        ),
        (
            &[
                "srz",
                "ask",
                "--web",
                "https://example.com",
                "Key takeaway?",
            ][..],
            ask_action(
                AskSource::Web("https://example.com".to_string()),
                Some("Key takeaway?"),
                false,
                None,
            ),
        ),
        (
            &["srz", "ask", "--document", "assets/document.pdf", "-i"][..],
            ask_action(
                AskSource::Document(PathBuf::from("assets/document.pdf")),
                None,
                true,
                None,
            ),
        ),
        (
            &["srz", "ask", "--book", "The Hobbit", "--author", "Tolkien"][..],
            ask_action(
                AskSource::Book {
                    title: "The Hobbit".to_string(),
                    author: Some("Tolkien".to_string()),
                },
                None,
                false,
                None,
            ),
        ),
        (
            &["srz", "ask", "--library", "rust", "1.0?"][..],
            ask_action(
                AskSource::LibraryQuery("rust".to_string()),
                Some("1.0?"),
                false,
                None,
            ),
        ),
        (
            &["srz", "ask", "--resume", "42"][..],
            ask_action(AskSource::Latest, None, true, Some(42)),
        ),
    ] {
        assert_eq!(Cli::parse_from(argv).resolve_action().unwrap(), expected);
    }

    assert!(matches!(
        Cli::parse_from(["srz", "cache", "clean", "--reset-db"])
            .resolve_action()
            .unwrap(),
        ResolvedAction::Subcommand(Commands::Cache {
            action: CacheCommand::Clean { reset_db: true }
        })
    ));

    for bad_argv in [
        &["srz"][..],
        &["srz", "Dune"][..],
        &["srz", "--unknown-flag-xyz"][..],
        &["srz", "book", "Dune", "--style", "super-long"][..],
        &[
            "srz",
            "ask",
            "--web",
            "https://a.com",
            "--document",
            "a.txt",
        ][..],
        &["srz", "ask", "target", "question"][..],
    ] {
        assert!(Cli::try_parse_from(bad_argv).is_err(), "{bad_argv:?}");
    }
}

#[test]
fn test_cli_global_flags_and_stream_mode() {
    let default_cli = Cli::parse_from(["srz", "book", "Dune"]);
    assert_eq!(default_cli.style, SummaryStyle::Concise);
    assert_eq!(default_cli.paging, PagingMode::Auto);
    assert_eq!(
        Cli::parse_from(["srz", "book", "Dune", "--style", "detailed"]).effective_max_tokens(),
        SummaryStyle::Detailed.default_max_tokens()
    );
    assert!(matches!(
        default_cli.stream_mode("Dune"),
        StreamMode::Buffered
    ));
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
    let toml_str = r#"
base_url = "http://localhost:11434/v1"
model = "llama3:8b"
style = "bullets"

[cache]
max_size_mb = 750
pages_ttl_days = 3
news_ttl_hours = 4
auto_prune = false

[profiles.deep]
model = "deepseek-r1:14b"
style = "detailed"
context_window = 65536
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    let policy = config.cache.as_ref().unwrap().to_policy();
    assert_eq!(policy.max_bytes, 750 * 1024 * 1024);
    assert_eq!(policy.pages_ttl, Duration::from_secs(3 * 86400));
    assert_eq!(policy.news_ttl, Duration::from_secs(4 * 3600));
    assert_eq!(policy.auto_prune_interval, Duration::MAX);

    let matches = Cli::command().get_matches_from([
        "srz",
        "book",
        "The Hobbit",
        "--base-url",
        "http://cli/v1",
        "--profile",
        "deep",
    ]);
    let mut args = Cli::from_arg_matches(&matches).unwrap();
    args.apply_config(&config, Some(&matches)).unwrap();
    assert_eq!(args.base_url, "http://cli/v1");
    assert_eq!(args.model, "deepseek-r1:14b");
    assert_eq!(args.style, SummaryStyle::Detailed);
    assert_eq!(args.context_window, Some(65536));

    let bad_matches = Cli::command().get_matches_from(["srz", "book", "Dune", "--profile", "nope"]);
    let mut bad_args = Cli::from_arg_matches(&bad_matches).unwrap();
    assert!(bad_args.apply_config(&config, Some(&bad_matches)).is_err());
}
