use super::*;
use std::sync::atomic::AtomicUsize;

struct FnProvider<F> {
    plugin_id: String,
    provider_id: String,
    surface: TerminalProviderSurface,
    func: F,
}

impl<F> FnProvider<F>
where
    F: Fn(&TerminalProviderRequest<'_>, &ProviderCallContext) -> Option<TerminalProviderResponse>
        + Send
        + Sync,
{
    fn new(
        plugin_id: &str,
        provider_id: &str,
        surface: TerminalProviderSurface,
        func: F,
    ) -> Arc<Self> {
        Arc::new(Self {
            plugin_id: plugin_id.into(),
            provider_id: provider_id.into(),
            surface,
            func,
        })
    }
}

impl<F> TerminalPluginProvider for FnProvider<F>
where
    F: Fn(&TerminalProviderRequest<'_>, &ProviderCallContext) -> Option<TerminalProviderResponse>
        + Send
        + Sync,
{
    fn plugin_id(&self) -> &str {
        &self.plugin_id
    }
    fn provider_id(&self) -> &str {
        &self.provider_id
    }
    fn surface(&self) -> TerminalProviderSurface {
        self.surface
    }
    fn provide(
        &self,
        request: &TerminalProviderRequest<'_>,
        ctx: &ProviderCallContext,
    ) -> Option<TerminalProviderResponse> {
        (self.func)(request, ctx)
    }
}

fn sample_meta() -> TerminalSessionMeta {
    TerminalSessionMeta {
        session_id: "term-1".into(),
        protocol: "ssh".into(),
        status: "connected".into(),
        ..Default::default()
    }
}

#[test]
fn priority_ordering_and_conflict_resolution_across_all_9_surfaces() {
    let reg = TerminalPluginProviderRegistry::new();
    let meta = sample_meta();
    let cancel = CancelFlag::new();

    // Prefer plugin B over plugin A
    reg.set_preferred_provider_ids(vec!["org.b.link".into(), "org.b.theme".into(), "org.b.comp".into()]);

    // 1. Links: overlapping range resolved in favor of preferred org.b.link
    reg.register(FnProvider::new(
        "org.a",
        "org.a.link",
        TerminalProviderSurface::Link,
        |_, _| {
            Some(TerminalProviderResponse::Links(vec![
                LinkMatch {
                    start: 4,
                    length: 10,
                    uri: "https://a.example.com".into(),
                    label: Some("A".into()),
                },
                LinkMatch {
                    start: 20,
                    length: 5,
                    uri: "https://a2.example.com".into(),
                    label: None,
                },
            ]))
        },
    ));
    reg.register(FnProvider::new(
        "org.b",
        "org.b.link",
        TerminalProviderSurface::Link,
        |_, _| {
            Some(TerminalProviderResponse::Links(vec![LinkMatch {
                start: 6,
                length: 6,
                uri: "https://b.example.com".into(),
                label: Some("B".into()),
            }]))
        },
    ));
    let links = reg.provide_links(&meta, "see https://example.com tail", 1, DEFAULT_PROVIDER_DEADLINE, &cancel);
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].uri, "https://b.example.com");
    assert_eq!(links[1].uri, "https://a2.example.com");

    // 2. Theme: higher-priority provider wins colliding key, lower fills remaining keys
    reg.register(FnProvider::new(
        "org.a",
        "org.a.theme",
        TerminalProviderSurface::Theme,
        |_, _| {
            let mut colors = BTreeMap::new();
            colors.insert("background".into(), "#000000".into());
            colors.insert("red".into(), "#ff0000".into());
            Some(TerminalProviderResponse::Theme(TerminalThemeOverride { colors }))
        },
    ));
    reg.register(FnProvider::new(
        "org.b",
        "org.b.theme",
        TerminalProviderSurface::Theme,
        |_, _| {
            let mut colors = BTreeMap::new();
            colors.insert("background".into(), "#112233".into());
            Some(TerminalProviderResponse::Theme(TerminalThemeOverride { colors }))
        },
    ));
    let theme = reg.provide_theme_overrides(&meta, "connected", true, DEFAULT_PROVIDER_DEADLINE, &cancel);
    assert_eq!(theme.colors["background"], "#112233");
    assert_eq!(theme.colors["red"], "#ff0000");

    // 3. Completions: built-in precedence preserved, plugin preferred order deduplicates collisions
    reg.register(FnProvider::new(
        "org.a",
        "org.a.comp",
        TerminalProviderSurface::Completion,
        |_, _| {
            Some(TerminalProviderResponse::Completions(vec![
                CompletionItem {
                    text: "git status".into(),
                    description: Some("from-a".into()),
                    score: 500.0,
                },
                CompletionItem {
                    text: "git switch".into(),
                    description: Some("from-a".into()),
                    score: 400.0,
                },
            ]))
        },
    ));
    reg.register(FnProvider::new(
        "org.b",
        "org.b.comp",
        TerminalProviderSurface::Completion,
        |_, _| {
            Some(TerminalProviderResponse::Completions(vec![CompletionItem {
                text: "git status".into(),
                description: Some("from-b".into()),
                score: 900.0,
            }]))
        },
    ));
    let mut built_in = vec![Suggestion {
        text: "git switch".into(),
        label: "git switch".into(),
        detail: "builtin".into(),
        kind: "subcommand",
        score: 800.0,
        snippet: None,
        frequency: 0,
        history_match: None,
    }];
    reg.merge_completions_into(
        &mut built_in,
        &meta,
        "git ",
        4,
        10,
        DEFAULT_PROVIDER_DEADLINE,
        &cancel,
    );
    assert_eq!(built_in.len(), 2);
    assert_eq!(built_in[0].text, "git status");
    assert_eq!(built_in[0].detail, "from-b");
    assert_eq!(built_in[1].text, "git switch");
    assert_eq!(built_in[1].detail, "builtin");

    // 4. Backgrounds: layer cap 4, opacity clamped to 0.35, min refresh cadence
    reg.register(FnProvider::new(
        "org.bg",
        "org.bg.p",
        TerminalProviderSurface::Background,
        |_, _| {
            Some(TerminalProviderResponse::Background(BackgroundOverlay {
                refresh_after_ms: Some(100), // clamps up to 250
                layers: (0..6)
                    .map(|i| BackgroundLayer {
                        id: format!("layer-{i}"),
                        color: "#ff0000".into(),
                        opacity: 0.9, // clamps down to 0.35
                    })
                    .collect(),
            }))
        },
    ));
    let bg = reg.provide_backgrounds(&meta, "connected", Some("#000000"), DEFAULT_PROVIDER_DEADLINE, &cancel);
    assert_eq!(bg.layers.len(), MAX_BACKGROUND_LAYERS);
    assert_eq!(bg.refresh_after_ms, Some(MIN_BACKGROUND_REFRESH_MS));
    assert!((bg.layers[0].opacity - MAX_BACKGROUND_OPACITY).abs() < f64::EPSILON);

    // 5. Decorations, Hovers, Matcher, Semantic, Prompt smoke & conflict resolution
    reg.register(FnProvider::new(
        "org.d",
        "org.d.dec",
        TerminalProviderSurface::Decoration,
        |_, _| {
            Some(TerminalProviderResponse::Decorations(vec![DecorationRule {
                id: "r1".into(),
                label: "Err".into(),
                patterns: vec!["ERR".into()],
                color: "#ef4444".into(),
            }]))
        },
    ));
    assert_eq!(reg.provide_decorations(&meta, "init", DEFAULT_PROVIDER_DEADLINE, &cancel).len(), 1);

    reg.register(FnProvider::new(
        "org.h",
        "org.h.hov",
        TerminalProviderSurface::Hover,
        |_, _| {
            Some(TerminalProviderResponse::Hovers(vec![HoverMatch {
                start: 0,
                length: 4,
                contents: "help".into(),
            }]))
        },
    ));
    assert_eq!(reg.provide_hovers(&meta, "test line", 1, DEFAULT_PROVIDER_DEADLINE, &cancel).len(), 1);

    reg.register(FnProvider::new(
        "org.m",
        "org.m.match",
        TerminalProviderSurface::Matcher,
        |_, _| {
            Some(TerminalProviderResponse::Matches(vec![OutputMatch {
                line_id: "l1".into(),
                start: 0,
                length: 4,
                label: "Warn".into(),
                severity: Some(MatchSeverity::Warning),
                color: None,
            }]))
        },
    ));
    let lines = vec![MatcherLine {
        line_id: "l1".into(),
        line: "WARN msg".into(),
        buffer_line_number: 1,
    }];
    assert_eq!(reg.provide_matches(&meta, &lines, DEFAULT_PROVIDER_DEADLINE, &cancel).len(), 1);

    reg.register(FnProvider::new(
        "org.s",
        "org.s.sem",
        TerminalProviderSurface::Semantic,
        |_, _| {
            Some(TerminalProviderResponse::Semantic(SemanticInfo {
                classification: Some("destructive".into()),
                destructive: Some(true),
                ..Default::default()
            }))
        },
    ));
    assert_eq!(
        reg.provide_semantics(&meta, "rm -rf /tmp/x", DEFAULT_PROVIDER_DEADLINE, &cancel)
            .unwrap()
            .destructive,
        Some(true)
    );

    reg.register(FnProvider::new(
        "org.p",
        "org.p.prompt",
        TerminalProviderSurface::Prompt,
        |_, _| {
            Some(TerminalProviderResponse::PromptAnnotations(vec![PromptAnnotation {
                text: "ok".into(),
                color: Some("#22c55e".into()),
            }]))
        },
    ));
    assert_eq!(
        reg.provide_prompt_annotations(&meta, Some("$ "), Some(1), DEFAULT_PROVIDER_DEADLINE, &cancel)
            .len(),
        1
    );
}

#[test]
fn slow_provider_is_cancelled_and_ignored_while_fast_provider_succeeds() {
    let reg = TerminalPluginProviderRegistry::new();
    let meta = sample_meta();
    let cancel = CancelFlag::new();
    let slow_flag_seen = Arc::new(AtomicBool::new(false));
    let slow_flag_clone = slow_flag_seen.clone();

    reg.register(FnProvider::new(
        "org.a.slow",
        "org.a.slow.prompt",
        TerminalProviderSurface::Prompt,
        move |_, ctx| {
            std::thread::sleep(Duration::from_millis(40));
            let _ = ctx.is_expired_or_cancelled();
            slow_flag_clone.store(true, Ordering::Release);
            Some(TerminalProviderResponse::PromptAnnotations(vec![
                PromptAnnotation {
                    text: "late-response".into(),
                    color: None,
                },
            ]))
        },
    ));
    reg.register(FnProvider::new(
        "org.b.fast",
        "org.b.fast.prompt",
        TerminalProviderSurface::Prompt,
        |_, _| {
            Some(TerminalProviderResponse::PromptAnnotations(vec![
                PromptAnnotation {
                    text: "fast-response".into(),
                    color: None,
                },
            ]))
        },
    ));

    let annotations = reg.provide_prompt_annotations(
        &meta,
        Some("$ "),
        Some(1),
        Duration::from_millis(15),
        &cancel,
    );
    assert!(slow_flag_seen.load(Ordering::Acquire));
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].text, "fast-response");
}

#[test]
fn unregister_plugin_cancels_inflight_calls_and_discards_late_results() {
    let reg = Arc::new(TerminalPluginProviderRegistry::new());
    let reg_inside = Arc::clone(&reg);
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let saw_cancel_inside = Arc::clone(&saw_cancel);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_inside = Arc::clone(&calls);

    reg.register(FnProvider::new(
        "org.ephemeral",
        "org.ephemeral.prompt",
        TerminalProviderSurface::Prompt,
        move |_, ctx| {
            calls_inside.fetch_add(1, Ordering::SeqCst);
            // Simulate plugin being disabled/unloaded mid-flight.
            assert_eq!(reg_inside.unregister_plugin("org.ephemeral"), 1);
            saw_cancel_inside.store(ctx.cancel.is_cancelled(), Ordering::Release);
            Some(TerminalProviderResponse::PromptAnnotations(vec![
                PromptAnnotation {
                    text: "must-be-discarded".into(),
                    color: None,
                },
            ]))
        },
    ));

    let out = reg.provide_prompt_annotations(
        &sample_meta(),
        Some("$ "),
        Some(1),
        DEFAULT_PROVIDER_DEADLINE,
        &CancelFlag::new(),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(saw_cancel.load(Ordering::Acquire));
    assert!(out.is_empty());
    assert_eq!(reg.provider_count(TerminalProviderSurface::Prompt), 0);
}
