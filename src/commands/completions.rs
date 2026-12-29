use crate::config::{Cli, Shell};
use clap::CommandFactory;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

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

pub(super) fn generate_completions_script(shell: Shell) -> String {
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
}
