use crate::fs_util;
use crate::storage::db::Database;
use crate::system::text_util::slugify;
use anyhow::Result;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

fn escape_yaml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0085}' => out.push_str("\\u0085"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn format_csv_cell(cell: &str) -> String {
    let trimmed = cell.trim_start();
    let is_numeric = !trimmed.is_empty()
        && cell == trimmed
        && trimmed.parse::<f64>().is_ok_and(|v| v.is_finite());
    let is_formula = !is_numeric
        && (cell.starts_with(['\t', '\r', '=', '+', '-', '@'])
            || trimmed.starts_with(['=', '+', '-', '@']));

    let safe_cell = if is_formula {
        format!("'{}", cell)
    } else {
        cell.to_string()
    };

    if safe_cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe_cell.replace('"', "\"\""))
    } else {
        safe_cell
    }
}

pub(crate) fn export_csv(db: &Database, path: &Path) -> Result<()> {
    let items = db.get_all_library_items()?;
    let mut csv = String::from(
        "id,target_type,title,author,url,style,model,word_count,prompt_tokens,completion_tokens,duration_ms,tokens_per_second,created_at,tags,summary\n",
    );
    for item in items {
        let _ = write!(
            csv,
            "{},{},{},{},{},{},{},{},",
            item.id,
            format_csv_cell(&item.target_type),
            format_csv_cell(&item.title),
            format_csv_cell(item.author.as_deref().unwrap_or("")),
            format_csv_cell(item.url.as_deref().unwrap_or("")),
            format_csv_cell(&item.style),
            format_csv_cell(&item.model),
            item.word_count,
        );
        if let Some(pt) = item.prompt_tokens {
            let _ = write!(csv, "{}", pt);
        }
        csv.push(',');
        if let Some(ct) = item.completion_tokens {
            let _ = write!(csv, "{}", ct);
        }
        let _ = write!(csv, ",{},", item.duration_ms);
        if let Some(tps) = item.tokens_per_second {
            let _ = write!(csv, "{:.1}", tps);
        }
        let _ = writeln!(
            csv,
            ",{},{},{}",
            format_csv_cell(&item.created_at),
            format_csv_cell(&item.tags.join(";")),
            format_csv_cell(&item.summary),
        );
    }
    fs_util::write_private_file(path, csv.as_bytes())?;
    Ok(())
}

pub(crate) fn export_json(db: &Database, path: &Path) -> Result<()> {
    let items = db.get_all_library_items()?;
    let json_bytes = serde_json::to_vec_pretty(&items)?;
    fs_util::write_private_file(path, json_bytes)?;
    Ok(())
}

pub(crate) fn export_markdown_vault(db: &Database, dir: &Path) -> Result<usize> {
    fs_util::create_private_dir_all(dir)?;
    let items = db.get_all_library_items()?;
    let mut written = 0;
    let mut used_filenames: HashSet<String> = HashSet::new();

    for item in items {
        let base_slug = slugify(&item.title);
        let mut filename = format!("{}.md", base_slug);
        let mut counter = 2;
        while used_filenames.contains(&filename) {
            filename = format!("{}-{}.md", base_slug, counter);
            counter += 1;
        }
        used_filenames.insert(filename.clone());

        let file_path = dir.join(&filename);
        let mut content = String::with_capacity(item.summary.len() + 256);
        let _ = writeln!(content, "---");
        let _ = writeln!(content, "title: \"{}\"", escape_yaml_string(&item.title));
        let _ = writeln!(
            content,
            "target_type: \"{}\"",
            escape_yaml_string(&item.target_type)
        );
        if let Some(author) = &item.author {
            let _ = writeln!(content, "author: \"{}\"", escape_yaml_string(author));
        }
        if let Some(url) = &item.url {
            let _ = writeln!(content, "url: \"{}\"", escape_yaml_string(url));
        }
        let _ = writeln!(content, "model: \"{}\"", escape_yaml_string(&item.model));
        let _ = writeln!(content, "style: \"{}\"", escape_yaml_string(&item.style));
        let _ = writeln!(content, "word_count: {}", item.word_count);
        let _ = writeln!(
            content,
            "created_at: \"{}\"",
            escape_yaml_string(&item.created_at)
        );
        if !item.tags.is_empty() {
            let yaml_tags: Vec<String> = item
                .tags
                .iter()
                .map(|t| format!("\"{}\"", escape_yaml_string(t)))
                .collect();
            let _ = writeln!(content, "tags: [{}]", yaml_tags.join(", "));
        }
        let clean_title = item.title.replace(['\n', '\r'], " ");
        let _ = writeln!(content, "---\n\n# {}\n\n{}", clean_title, item.summary);

        fs_util::write_private_file(&file_path, content.as_bytes())?;
        written += 1;
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::NewSummaryRecord;
    use crate::storage::make_summary;

    #[test]
    fn test_format_csv_cell_blocks_formula_bypasses() {
        for dangerous in [
            "\t=cmd|'/C calc'!A0",
            "\r=1+1",
            "\t123",
            "  =SUM(A1:A2)",
            "+inf",
            "-NaN",
            "--42",
        ] {
            let formatted = format_csv_cell(dangerous);
            let unquoted = formatted.strip_prefix('"').unwrap_or(&formatted);
            assert!(unquoted.starts_with('\''), "payload: {dangerous:?}");
        }
        assert_eq!(format_csv_cell("-42.5"), "-42.5");
        assert_eq!(format_csv_cell("hello, world"), "\"hello, world\"");
    }

    #[test]
    fn test_database_exports_and_vault_security() {
        let db = Database::open_in_memory().unwrap();
        db.record_summary(
            &make_summary(
                "web",
                "Article with \"Quotes\" and \nNewlines and \\Backslash",
                Some("Author \"Name\"\nInjectedField: \"true\""),
                Some("https://example.com/page?a=1\nmalicious_key: true"),
                "Summary content 1",
            ),
            None,
            None,
        )
        .unwrap();
        let tagged_tags = vec!["rust".to_string(), "systems".to_string()];
        db.record_summary(
            &NewSummaryRecord {
                tags: &tagged_tags,
                ..make_summary(
                    "web",
                    "Article with \"Quotes\" and \nNewlines and \\Backslash",
                    Some("Author 2"),
                    Some("https://example.com/different"),
                    "Summary content 2",
                )
            },
            None,
            None,
        )
        .unwrap();

        let tmp = crate::fs_util::tempdir().unwrap();
        let json_path = tmp.path().join("export.json");
        export_json(&db, &json_path).unwrap();
        assert!(
            std::fs::read_to_string(&json_path)
                .unwrap()
                .contains("Summary content 1")
        );

        let csv_path = tmp.path().join("export.csv");
        export_csv(&db, &csv_path).unwrap();
        let csv_str = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv_str.contains("Summary content 2") && csv_str.contains("rust;systems"));

        let vault_dir = tmp.path().join("vault");
        assert_eq!(export_markdown_vault(&db, &vault_dir).unwrap(), 2);
        let mut saw_tags_yaml = false;
        for entry in std::fs::read_dir(&vault_dir).unwrap() {
            let content = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            let frontmatter = content.split("---").nth(1).expect("frontmatter");
            assert!(!frontmatter.contains("\nInjectedField:"));
            assert!(!frontmatter.contains("\nmalicious_key:"));
            assert!(frontmatter.contains("\\\"Quotes\\\""));
            if frontmatter.contains("tags: [\"rust\", \"systems\"]") {
                saw_tags_yaml = true;
            }
        }
        assert!(saw_tags_yaml);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&csv_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
