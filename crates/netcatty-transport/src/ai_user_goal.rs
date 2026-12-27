//! Keep the last substantive sidebar prompt across recap and retry (#4832).
use regex::Regex;
use std::sync::LazyLock;

fn trivial(text: &str) -> bool {
    if text.encode_utf16().take(49).count() > 48 {
        return false;
    }
    static EDGES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\s\p{P}~～]+|[\s\p{P}~～]+$").unwrap());
    static ZH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:(?:好的|好吧|好|行|嗯|可以|没问题|麻烦|请)[，, ]*)*(?:继续(?:写|输出|生成|下面|后面(?:的(?:内容)?)?)?|接着(?:来|写|说|输出)?|(?:继续|接着)?往下(?:写|说)?|(?:继续)?下一?(?:部分|章|节|步|段|个))(?:吧|啊|呀|哦|呢)?$"
    ).unwrap()
    });
    static EN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:(?:ok|okay|yes|yeah|yep|sure|great|thanks|thank you|please|pls)[, ]+)*(?:continue|cont|go on|keep going|keep writing|go ahead|proceed|carry on|resume|more|next(?: part| section| chapter| step)?)(?:[, ]+(?:please|pls))?$"
    ).unwrap()
    });
    let normalized = EDGES
        .replace_all(text, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    matches!(
        normalized.as_str(),
        "繼續" | "continuar" | "продолжить" | "متابعة"
    ) || ZH.is_match(&normalized)
        || EN.is_match(&normalized)
}

fn substantive(text: &str) -> bool {
    !text.is_empty()
        && ![
            "[Netcatty session context",
            "[Captured remote desktop frame:",
            "[Previous conversation summary]",
            "[Tool output handles available:",
            "[Terminal selection:",
            "Inspect attached context:",
        ]
        .iter()
        .any(|marker| text.starts_with(marker))
        && !trivial(text)
}

impl crate::AiTurnRequest {
    /// Pass user-authored text in chronological order, before attaching files or replacing history.
    pub fn latest_user_goal<'a>(
        prompts: impl DoubleEndedIterator<Item = &'a str>,
    ) -> Option<String> {
        let prompt = prompts
            .rev()
            .map(str::trim)
            .find(|text| substantive(text))?;
        // A credential can straddle the excerpt boundary. Mask first.
        let safe = crate::ai::secret_redaction::redact_secrets_for_model(prompt, None);
        let mut remaining = 500usize;
        Some(
            safe.chars()
                .take_while(|ch| {
                    if ch.len_utf16() > remaining {
                        return false;
                    }
                    remaining -= ch.len_utf16();
                    true
                })
                .collect(),
        )
    }
}

#[test]
fn user_goal_skips_nudges_and_synthetic_context_before_masked_utf16_excerpt() {
    use crate::AiTurnRequest;
    for nudge in [
        "继续",
        "繼續",
        "Continuar",
        "Продолжить",
        "متابعة",
        "继续。",
        "继续！",
        "继续...",
        "请继续",
        "好的，继续",
        "继续写",
        "继续输出",
        "接着",
        "接着说",
        "continue",
        "Continue.",
        "Please continue!",
        "ok, go on",
        "keep going",
        "more",
        "next",
        "go ahead",
        "  thank you, next    chapter, pls!",
        "麻烦请继续往下写吧～",
        "[Previous conversation summary] recap",
        "[Tool output handles available: h]",
        "[Captured remote desktop frame: test]",
        "[Netcatty session context]",
        "",
    ] {
        assert_eq!(
            AiTurnRequest::latest_user_goal(["old", "real", nudge].into_iter()).as_deref(),
            Some("real"),
            "{nudge}"
        );
    }
    for real in [
        "继续检查磁盘剩余空间",
        "Continue implementing the OAuth2 PKCE token refresh flow",
        "Continuar con otro servidor",
        "next check /var/log/nginx/error.log on prod-1",
    ] {
        assert_eq!(
            AiTurnRequest::latest_user_goal(["old", real, "继续"].into_iter()).as_deref(),
            Some(real)
        );
    }
    let prompt = format!("{} Bearer secretTokenValue123456789", "x".repeat(484));
    let goal = AiTurnRequest::latest_user_goal([prompt.as_str()].into_iter()).unwrap();
    assert!(!goal.contains("secret"));
    let prompt = format!("{}😀", "x".repeat(499));
    assert_eq!(
        AiTurnRequest::latest_user_goal([prompt.as_str()].into_iter())
            .unwrap()
            .len(),
        499
    );
    assert!(AiTurnRequest::latest_user_goal(["继续", "Please continue."].into_iter()).is_none());
}
