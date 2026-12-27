use super::*;
#[test]
fn fig_uses_the_host_catalog_and_history_keeps_scopes_separate() {
    let prefs = Preferences::default();
    let now = chrono::Utc::now().timestamp_millis();
    let mut history = vec![];
    for (host, command) in [
        ("a", "git status --short"),
        ("a", "git status"),
        ("a", "git status"),
        ("b", "git status -untracked"),
    ] {
        netcatty_domain::completion_history::record(&mut history, command, host, "linux", now);
    }
    let rows = suggest("git sta", "linux", "a", &history, &[], &prefs);
    assert_eq!(rows[0].text, "git status");
    assert!(rows.iter().any(|s| s.text == "git stash"));
    assert!(!rows.iter().any(|s| s.text.contains("untracked")));
    assert!(suggest("date --d", "linux", "a", &[], &[], &prefs)
        .iter()
        .any(|s| s.text == "date --date"));
    assert!(!suggest("date --d", "macos", "a", &[], &[], &prefs)
        .iter()
        .any(|s| s.text == "date --date"));
    let mut all = prefs;
    all.host_only = false;
    assert!(suggest("git sta", "linux", "a", &history, &[], &all)
        .iter()
        .any(|s| s.text.contains("untracked")));
}
#[test]
fn path_completion_keeps_shell_metacharacters_literal() {
    let mut rows = vec![];
    let q = PathQuery::parse("cd my\\ dir/Re").unwrap();
    assert_eq!(q.directory, "my dir/");
    q.extend(
        &mut rows,
        vec![
            ("Research & Notes".into(), PathEntryKind::Directory),
            ("ReadMe".into(), PathEntryKind::File),
            (".record".into(), PathEntryKind::Directory),
        ],
        50,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "cd my\\ dir/Research\\ \\&\\ Notes/");
    let q = PathQuery::parse("cat 'folder/Re").unwrap();
    let mut rows = vec![];
    q.extend(&mut rows, vec![("Reader's Note".into(), PathEntryKind::File)], 20);
    assert_eq!(rows[0].text, "cat 'folder/Reader'\\''s Note");
}

#[test]
fn path_completion_prefers_explicit_paths_then_fig_then_command_fallback() {
    let mut rows = Vec::new();
    let path = PathQuery::for_os("cat -- -re", "linux").unwrap();
    path.extend(
        &mut rows,
        vec![("-report.txt".into(), PathEntryKind::File)],
        24,
    );
    assert_eq!(rows[0].text, "cat -- -report.txt");
    assert!(PathQuery::parse("ll -la").is_none());

    let path = PathQuery::for_os("git -C repo", "linux").unwrap();
    assert!(path.folders_only);
    let explicit = PathQuery::for_os("git -C ./repo", "linux").unwrap();
    assert!(!explicit.folders_only);
    assert!(PathQuery::for_os("cd ./repo", "linux").unwrap().folders_only);
}

#[test]
fn path_completion_preserves_closed_quotes_and_folder_suffixes() {
    let path = PathQuery::parse(r#"cat "/tmp/with space/rep""#).unwrap();
    assert_eq!(path.directory, "/tmp/with space/");
    assert_eq!(path.prefix, "rep");
    let mut rows = vec![];
    path.extend(
        &mut rows,
        vec![("report $(draft).txt".into(), PathEntryKind::File)],
        50,
    );
    assert_eq!(rows[0].text, r#"cat "/tmp/with space/report \$(draft).txt""#);
    let path = PathQuery::parse("cd '/tmp/li'").unwrap();
    let mut rows = vec![];
    path.extend(
        &mut rows,
        vec![
            ("literal directory".into(), PathEntryKind::Directory),
            ("link to directory".into(), PathEntryKind::DirectorySymlink),
            ("link to file".into(), PathEntryKind::Symlink),
        ],
        50,
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "cd '/tmp/literal directory/'");
    assert_eq!(rows[1].text, "cd '/tmp/link to directory'");
    assert_eq!(rows[1].kind, "symlink");
    assert_eq!(PathQuery::parse(r#"cat "/tmp/rep\""#).unwrap().prefix, "rep\"");
}

#[test]
fn resolve_spec_context_skips_option_values_and_inherits_parent_options() {
    let mut root = Spec::default();
    root.options = vec![
        ("--verbose".into(), "Verbose output".into()),
        ("--format".into(), "Output format".into()),
    ];
    root.option_groups = vec![(0, 1), (1, 2)];
    let mut format_spec = OptionValue::default();
    format_spec.arguments = vec![("json".into(), "JSON".into()), ("tar".into(), "Tar".into())];
    root.option_values.insert("--format".into(), format_spec);
    let mut sub = Spec::default();
    sub.options = vec![
        ("--verbose".into(), "Sub verbose".into()),
        ("--dry-run".into(), "Dry run".into()),
    ];
    root.subcommands.insert("archive".into(), sub);

    // Cursor at option argument slot (`cmd --format |`) -> exposes option args, not subcommands.
    let at_opt_arg = resolve_spec_context(&root, &["--format"]);
    assert!(at_opt_arg.subcommands.is_none());
    assert_eq!(at_opt_arg.arguments.unwrap().len(), 2);

    // Option value consumed before subcommand (`cmd --format json archive |`) -> descends into subcommand
    // and inherits deduplicated parent options.
    let after_val = resolve_spec_context(&root, &["--format", "json", "archive"]);
    assert!(after_val.node.unwrap().ordered_options().any(|(n, _)| n == "--dry-run"));
    assert!(after_val.fallback_options.iter().any(|(n, _)| *n == "--format"));
    assert!(after_val.fallback_options.iter().any(|(n, _)| *n == "--verbose"));
}

#[test]
fn path_commands_components_normalization_and_listing_limit_match_spec() {
    // 04e-125: 8 newly added commands + explicit triggers + folder-only flag
    for cmd in [
        "realpath f",
        "readlink f",
        "basename f",
        "dirname f",
        "md5sum f",
        "sha256sum f",
        "xxd f",
        "hexdump f",
        "customcmd ./src",
        "customcmd ~/doc",
        "customcmd ..",
    ] {
        assert!(PathQuery::parse(cmd).is_some(), "expected path query for {cmd}");
    }
    assert!(PathQuery::parse("cd ..").unwrap().folders_only);
    assert!(!PathQuery::parse("realpath f").unwrap().folders_only);
    assert!(PathQuery::parse("ls -la").is_none());

    // 04e-126: resolve_path_components + normalize_path_token_for_lookup
    let c = resolve_path_components("my\\ dir/sub/../Re", Some("/home/alice"), false);
    assert_eq!(c.dir_to_list, "/home/alice/my dir/");
    assert_eq!(c.filter_prefix, "Re");
    assert_eq!(
        normalize_path_token_for_lookup("../logs/app", Some("/var/www/site"), false),
        "/var/www/logs/app"
    );
    assert_eq!(normalize_path_token_for_lookup("~", Some("/tmp"), false), "~");
    assert_eq!(
        normalize_path_token_for_lookup("\"~/docs/a b\"", Some("/tmp"), false),
        "~/docs/a b"
    );

    // 04e-127: clamp_path_listing_limit 1..=200
    assert_eq!(clamp_path_listing_limit(0), 1);
    assert_eq!(clamp_path_listing_limit(50), 50);
    assert_eq!(clamp_path_listing_limit(999), 200);
    let q = PathQuery::parse("ls ").unwrap();
    let many = (0..250)
        .map(|i| (format!("file_{i:03}"), PathEntryKind::File))
        .collect();
    let mut out = Vec::new();
    q.extend(&mut out, many, 500);
    assert_eq!(out.len(), 200);
}

#[test]
fn path_active_limit_history_tag_and_skip_path_completion_match_spec() {
    let mut prefs = Preferences::default();
    prefs.limit = 10;
    let now = chrono::Utc::now().timestamp_millis();
    let mut history = vec![];
    netcatty_domain::completion_history::record(&mut history, "cat notes.txt", "h1", "linux", now);
    let mut rows = suggest("cat n", "linux", "h1", &history, &[], &prefs);
    assert!(rows
        .iter()
        .any(|s| s.text == "cat notes.txt" && s.history_match == Some("path-argument") && s.score <= 720.0));

    // Live path entries score 750 (above path-argument history 720) and path-active limit is at least 24.
    let q = PathQuery::parse("cat n").unwrap();
    let entries = (0..30)
        .map(|i| (format!("n_{i:02}.txt"), PathEntryKind::File))
        .collect();
    q.extend(&mut rows, entries, prefs.limit.max(24));
    assert_eq!(rows.len(), 24);
    assert_eq!(rows[0].kind, "file");
    assert!(rows[0].score > 720.0);

    // Skipping directory I/O still retains argument matching on network devices.
    prefs.skip_path_completion = true;
    let skipped = suggest("cat n", "linux", "h1", &history, &[], &prefs);
    assert!(skipped.iter().any(|s| s.text == "cat notes.txt" && s.history_match == Some("path-argument") && s.score == 720.0));
}

#[test]
fn path_history_matches_the_last_token_without_reclassifying_the_saved_line() {
    for (input, command) in [
        ("cat n", "CAT -b notes.txt"),
        ("cat \"my d", "cat -n my\\ docs"),
        ("cat .", "cat -b .env"),
        ("cat ", "cat -n"),
    ] {
        let mut history = vec![];
        netcatty_domain::completion_history::record(&mut history, command, "h1", "linux", 123);
        for skip_path_completion in [false, true] {
            let prefs = Preferences { skip_path_completion, ..Default::default() };
            let rows = suggest(input, "linux", "h1", &history, &[], &prefs);
            assert!(rows.iter().any(|row| row.text == command
                && row.history_match == Some("path-argument")
                && row.score == 720.), "{input:?} skip={skip_path_completion}");
        }
    }
}

#[test]
fn popup_overrides_ghost_and_legacy_limit_eight_upgrades_only_that_default() {
    let mut settings = TerminalSettings {
        autocomplete_ghost_text: true,
        autocomplete_popup_menu: true,
        ..Default::default()
    };
    for (saved, expected) in [(8, 50), (7, 7), (9, 9), (50, 50)] {
        settings.extras.insert("autocompleteMaxSuggestions".into(), saved.into());
        let prefs = Preferences::from(&settings);
        assert!(prefs.popup && !prefs.ghost);
        assert_eq!(prefs.limit, expected);
    }
    settings.autocomplete_popup_menu = false;
    let prefs = Preferences::from(&settings);
    assert!(prefs.ghost && !prefs.popup);
    settings.autocomplete_ghost_text = false;
    let prefs = Preferences::from(&settings);
    assert!(!prefs.ghost && !prefs.popup);
}

#[test]
fn autocomplete_prompt_cwd_pins_remote_queries_and_nested_panels() {
    let request = |prompt: &str, os: &str, input: &str| {
        let base = cwd::listing_base(prompt, os, "ssh");
        PathQuery::parse(input).unwrap().listing_request(Some("/old".into()), base.as_deref(), 100)
    };
    let prompt = "user@host:/srv/app$ ";
    assert_eq!(request(prompt, "linux", "cd ").directory, "/srv/app");
    assert_eq!(request("user@[::1]:/srv/app:v1$ ", "linux", "cd ").directory, "/srv/app:v1");
    let nested = request(prompt, "linux", "cat dir/sub/fi");
    assert_eq!(nested.directory, "/srv/app/dir/sub/");
    assert_eq!(nested.prefix, "fi");
    assert_eq!(request("[u@h /srv]# ", "linux", "ls ").directory, "/srv");
    assert_eq!(request("(env) /src git:(main) % ", "linux", "ls ").directory, "/src");
    assert_eq!(request(prompt, "linux", "cat \"/var/log").directory, "/var/");
    assert_eq!(request(prompt, "linux", "cat ~/abc").directory, "~/");
    assert_eq!(request("u@h:~/src$ ", "macos", "cat foo").directory, "~/src");
    for (text, os) in [(prompt, "windows"), ("u@h:dir$ ", "linux"), ("u@h:~/src$ ", "linux")] {
        let relative = request(text, os, "cat foo");
        assert_eq!(relative.directory, ".");
        assert_eq!(relative.cwd.as_deref(), Some("/old"));
    }
    assert!(cwd::listing_base(prompt, "macos", "local").is_none());
}

#[test]
fn autocomplete_program_prompt_never_starts_late_path_queries() {
    assert!(PathQuery::for_prompt("cat ./fi", "linux", "user@host:~$ ").is_some());
    for prompt in ["Email: ", "Username: ", "用户名："] {
        assert!(PathQuery::for_prompt("cat ./fi", "linux", prompt).is_none(), "{prompt}");
    }
}

#[test]
fn snippets_deduplicate_by_label_against_history_without_colliding_with_ids() {
    let mut history = vec![];
    for command in ["deploy", "deploy all"] {
        netcatty_domain::completion_history::record(
            &mut history,
            command,
            "h",
            "linux",
            chrono::Utc::now().timestamp_millis(),
        );
    }
    let snippets = ["deploy all", "second"].map(|id| ComposeSnippet {
        id: id.into(),
        command: format!("echo {id}"),
        label: "deploy".into(),
        package: None,
    });
    let prefs = Preferences {
        snippets: true,
        limit: 2,
        ..Default::default()
    };
    let rows = suggest("dep", "linux", "h", &history, &snippets, &prefs);
    assert_eq!(rows[0].text, "deploy");
    assert_eq!(rows[0].snippet.as_deref(), Some("deploy all"));
    assert_eq!(rows[1].kind, "history");
    assert_eq!(rows[1].text, "deploy all");
}

#[test]
fn fig_command_names_limit_nested_specs_and_gate_fuzzy_history() {
    let mut history = vec![];
    for command in ["ansible local", "echo an"] {
        netcatty_domain::completion_history::record(
            &mut history,
            command,
            "h",
            "linux",
            chrono::Utc::now().timestamp_millis(),
        );
    }
    let query = |input| suggest(input, "linux", "h", &history, &[], &Preferences::default());
    assert_eq!(
        query("a").iter().filter(|s| s.kind == "command").count(),
        10
    );
    assert!(!query("@").iter().any(|s| s.text.contains('/')));
    let rows = query("an");
    assert!(rows.iter().any(|s| s.text == "ansible local"));
    assert!(rows.iter().any(|s| s.text == "ansible"));
    assert!(!rows.iter().any(|s| s.text == "echo an"));
}

#[test]
fn fig_child_options_are_case_sensitive_and_parent_is_fallback_only() {
    let query = |input| suggest(input, "linux", "h", &[], &[], &Preferences::default());
    let rows = query("git commit --v");
    assert!(rows.iter().any(|s| s.label == "--verbose"));
    assert!(!rows.iter().any(|s| s.label == "--version"));
    assert!(query("git commit --exec")
        .iter()
        .any(|s| s.label == "--exec-path"));
    assert!(!query("git commit --V")
        .iter()
        .any(|s| s.label == "--verbose"));
}

#[test]
fn fig_exact_commands_preview_primary_names_in_spec_order() {
    for os in ["linux", "macos"] {
        let labels = |input| {
            suggest(input, os, "h", &[], &[], &Preferences::default())
                .into_iter()
                .map(|row| {
                    assert_eq!(row.text, format!("{input} {}", row.label));
                    row.label
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("git"), [
            "archive", "blame", "commit", "config", "rebase", "add", "stage", "status",
            "clean", "revert",
        ]);
        assert_eq!(labels("git commit"), [
            "-m", "-a", "-am", "-v", "-p", "-C", "-c", "--fixup", "--squash",
            "--reset-author", "--short", "--branch", "--porcelain", "--long", "-z",
        ]);
        let fallback = labels("git revert");
        assert_eq!(fallback.len(), 15);
        assert_eq!(fallback[8], "--paginate");
    }
}

#[test]
fn fig_attached_optional_arguments_keep_the_option_and_respect_the_host_os() {
    for os in ["linux", "macos"] {
        let query = |input| suggest(input, os, "h", &[], &[], &Preferences::default());
        let rows = query("date -Is");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "date -Iseconds");
        assert_eq!(rows[0].label, "seconds");
        assert!(!query("date -I ").iter().any(|s| s.label == "seconds"));
        assert!(query("date --rfc-3339=s").is_empty());
        let iso = query("date --iso-8601=s");
        if os == "linux" {
            assert_eq!(iso[0].text, "date --iso-8601=seconds");
            assert_eq!(query("date --iso-8601=").len(), 5);
            assert_eq!(query("date --rfc-3339 s")[0].text, "date --rfc-3339 seconds");
        } else {
            assert!(iso.is_empty());
        }
    }
}

#[test]
fn prefix_results_follow_bridge_and_subcommand_order_before_truncation() {
    for os in ["linux", "macos"] {
        let query = |input, limit| {
            let prefs = Preferences { limit, ..Default::default() };
            suggest(input, os, "h", &[], &[], &prefs)
                .into_iter()
                .map(|row| row.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(query("aw", 3), ["aws-vault", "awsume", "awk"]);
        assert_eq!(query("git sta", 2), ["git stage", "git status"]);
        assert_eq!(query("git a", 1), ["git archive"]);
        assert_eq!(query("git remote ", 3), [
            "git remote add", "git remote set-head", "git remote set-branches",
        ]);
    }
}

#[test]
fn aliased_specs_preview_only_after_a_separator_and_arguments_use_primary_names() {
    let query = |input| suggest(input, "linux", "h", &[], &[], &Preferences::default());
    assert!(query("hub").is_empty());
    assert_eq!(query("hub a")[0].text, "hub archive");
    assert_eq!(query("gt l")[0].text, "gt l ");
    assert_eq!(query("helmfile  ")[0].text, "helmfile apply");
    let values = query("n ");
    assert!(values.iter().any(|s| s.text == "n latest"));
    assert!(!values.iter().any(|s| s.text == "n current"));
}

#[test]
fn fuzzy_history_uses_its_own_quota_and_stable_boundary_scores() {
    use netcatty_domain::completion_history::record;
    let mut history = vec![];
    let now = chrono::Utc::now().timestamp_millis();
    record(&mut history, "qx-old", "h", "linux", now - 7 * 86_400_000);
    for command in ["qaax", "echo qx", "echo q-x", "q_x", "q-x", "q x", "a qx", "qwx", "echo 😀 hello"] {
        record(&mut history, command, "h", "linux", now);
    }
    let query = |input| {
        suggest(input, "linux", "h", &history, &[], &Preferences::default())
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(query("qx"), ["qx-old", "q_x", "q-x", "q x", "qaax", "qwx"]);
    assert_eq!(query("😀"), ["echo 😀 hello"]);
    assert!(query("   ").is_empty());
}

#[test]
fn nested_flag_previews_and_duplicates_follow_the_resolved_context() {
    let query = |input| suggest(input, "linux", "h", &[], &[], &Preferences::default());
    assert_eq!(query("brew --prefix")[0].text, "brew --prefix list");
    let wp = query("wp cap");
    assert_eq!(wp.len(), 13);
    assert_eq!(wp.last().unwrap().label, "--exec");
    assert_eq!(query("yarn --https-proxy ")[0].label, "https://");
    assert_eq!(query("yarn --mutex ")[0].label, ":");
    let values = query("wscat -s ");
    assert!(values.iter().any(|s| s.text == "wscat -s amqp"));
    assert!(values.iter().all(|s| !s.text.contains(char::is_control)));
}

#[test]
fn inherited_aliases_keep_option_order_and_child_switches_shadow_parent_values() {
    let root: Spec = serde_json::from_str(r#"{
        "o":[["-h","help"],["--help","help"],["--mode","value"]],
        "i":[[0,2],[2,3]],
        "v":{"--mode":{"a":[["one",""]]}},
        "s":{"run":{"o":[["--mode","switch"]],"i":[[0,1]],"s":{"deep":{}}}}
    }"#).unwrap();
    assert_eq!(root.ordered_options().next().unwrap().0, "-h");
    let scope = resolve_spec_context(&root, &["run", "--mode", "deep"]);
    assert!(std::ptr::eq(scope.node.unwrap(), &root.subcommands["run"].subcommands["deep"]));
    assert_eq!(scope.fallback_options, [("--help", "help"), ("-h", "help"), ("--mode", "value")]);
    assert_eq!(root.ordered_options().next().unwrap().0, "--help");
}

#[test]
#[ignore = "run node scripts/test-lab/completion-specs.mjs with an Electron checkout"]
fn compare_electron_fig_catalogs() {
    use std::io::BufRead;
    let path = std::env::var_os("NETCATTY_FIG_EXAMPLES").unwrap();
    let examples = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let prefs = Preferences {
        limit: 50,
        skip_path_completion: true,
        ..Default::default()
    };
    let (mut total, mut cleaned, mut mismatches) = (0, 0, 0);
    for line in examples.lines() {
        let (os, input, mut expected): (String, String, Vec<String>) =
            serde_json::from_str(&line.unwrap()).unwrap();
        total += 1;
        if input == "wscat -s " {
            for value in &mut expected {
                if value == "wscat -s amqp\t" {
                    value.pop();
                    cleaned += 1;
                }
            }
        }
        let actual = suggest(&input, &os, "host", &[], &[], &prefs)
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>();
        if actual != expected {
            mismatches += 1;
            if mismatches <= 10 {
                eprintln!("{os} {input:?} expected {expected:?}, got {actual:?}");
            }
        }
    }
    eprintln!("RESULT {total} inputs, {cleaned} trailing tabs removed, {mismatches} other mismatches");
    assert!(total > 0);
    assert_eq!(mismatches, 0);
}

#[test]
fn path_listing_shows_dotfiles_even_before_a_dot_is_typed() {
    let mut rows = Vec::new();
    PathQuery::parse("cat ./").unwrap().extend(
        &mut rows,
        [".", "..", ".config", ".env"].map(|s| (s.into(), PathEntryKind::File)).to_vec(),
        50,
    );
    assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
               ["cat ./.config", "cat ./.env"]);
}
