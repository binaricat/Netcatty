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

fn redacted_excerpt(text: &str, limit: usize) -> String {
    let safe = crate::ai::secret_redaction::redact_secrets_for_model(text, None);
    let mut remaining = limit;
    safe.chars()
        .take_while(|ch| {
            if ch.len_utf16() > remaining {
                return false;
            }
            remaining -= ch.len_utf16();
            true
        })
        .collect()
}

pub(super) fn recovered_task_excerpt(text: &str) -> Option<String> {
    let text = text.trim();
    substantive(text).then(|| redacted_excerpt(text, 1600))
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
        Some(redacted_excerpt(prompt, 500))
    }

    /// Bounded, credential-redacted authoritative user quotes for a local
    /// retention boundary. Never pass assistant text, tool context or rejected
    /// prompts here. Keep first and up to three distinct recent requests.
    pub fn retained_user_excerpts<'a>(
        prompts: impl DoubleEndedIterator<Item = &'a str>,
    ) -> Vec<String> {
        let mut prompts = prompts.map(str::trim).filter(|text| substantive(text));
        let Some(first) = prompts.next() else { return Vec::new() };
        let mut recent = Vec::new();
        for prompt in prompts.rev() {
            if !recent.contains(&prompt) {
                recent.push(prompt);
                if recent.len() == 3 { break; }
            }
        }
        let mut excerpts = vec![redacted_excerpt(first, 350)];
        if recent.as_slice() == [first] || recent.is_empty() { return excerpts; }
        recent.reverse();
        for prompt in recent {
            let quote = redacted_excerpt(prompt, 350);
            // Only consecutive identical quotes are redundant. B3/B4/B3 is
            // a real later restoration, not a duplicate of the first task.
            if excerpts.last() != Some(&quote) { excerpts.push(quote); }
        }
        excerpts
    }

    /// Retain the original task plus recent substantive amendments from the
    /// visible conversation. A short correction is not a replacement task.
    pub fn retained_user_task<'a>(
        prompts: impl DoubleEndedIterator<Item = &'a str>,
    ) -> Option<String> {
        let mut prompts = prompts.map(str::trim).filter(|text| substantive(text));
        let first = prompts.next()?;
        let mut recent = Vec::new();
        for prompt in prompts.rev() {
            if recent.contains(&prompt) {
                continue;
            }
            recent.push(prompt);
            if recent.len() == 3 {
                break;
            }
        }
        if recent.is_empty() || recent.as_slice() == [first] {
            return Some(redacted_excerpt(first, 500));
        }
        let mut task = format!(
            "User requests (latest supersedes earlier conflicts):\nOriginal user request: {}",
            redacted_excerpt(first, 350)
        );
        recent.reverse();
        for prompt in recent {
            task.push_str("\nSubsequent user request: ");
            task.push_str(&redacted_excerpt(prompt, 350));
        }
        Some(task)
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

#[test]
fn retained_task_keeps_initial_constraints_and_latest_short_amendment() {
    let task = crate::AiTurnRequest::retained_user_task(
        [
            "PROJECT-P42 target HOST-X; read only",
            "继续",
            "batch ID=B3",
            "继续",
            "batch ID=B4",
            "继续",
        ]
        .into_iter(),
    )
    .unwrap();
    assert!(task.contains("PROJECT-P42 target HOST-X; read only"));
    assert!(task.contains("batch ID=B4"));
    assert!(task.find("batch ID=B3") < task.find("batch ID=B4"));
    assert!(!task.contains("继续"));
    let large = "😀".repeat(800);
    let task =
        crate::AiTurnRequest::retained_user_task([large.as_str(), "latest amendment"].into_iter())
            .unwrap();
    assert!(task.ends_with("latest amendment"));
    assert!(task.encode_utf16().count() <= 1600);
}

#[test]
fn retained_task_preserves_restoration_of_original_instruction() {
    let task = crate::AiTurnRequest::retained_user_task(
        ["Use batch B3", "Use batch B4", "Use batch B3", "continue"].into_iter(),
    )
    .unwrap();
    assert!(
        task.find("Original user request: Use batch B3").unwrap()
            < task.find("Subsequent user request: Use batch B4").unwrap()
    );
    assert!(task.ends_with("Subsequent user request: Use batch B3"));
    assert_eq!(
        crate::AiTurnRequest::retained_user_task(
            ["Use batch B3", "Use batch B3", "continue"].into_iter()
        )
        .as_deref(),
        Some("Use batch B3")
    );
    assert!(recovered_task_excerpt("continue").is_none());
}


#[test]
fn retention_excerpts_are_bounded_redacted_and_keep_first_recent_amendments() {
    let huge = format!("PROJECT-P42 read only Bearer secretTokenValue123456789 {}", "猫".repeat(600));
    let excerpts = crate::AiTurnRequest::retained_user_excerpts([
        huge.as_str(), "continue", "old amendment A", "old amendment B",
        "target HOST-X", "batch B4", "read only", "继续",
    ].into_iter());
    assert_eq!(excerpts.len(), 4);
    assert!(excerpts[0].contains("PROJECT-P42"));
    assert!(!excerpts[0].contains("secretTokenValue"));
    assert_eq!(&excerpts[1..], ["target HOST-X", "batch B4", "read only"]);
    assert!(excerpts.iter().all(|text| text.encode_utf16().count() <= 350));
    assert!(crate::AiTurnRequest::retained_user_excerpts(["continue", "继续"].into_iter()).is_empty());
    let restore = crate::AiTurnRequest::retained_user_excerpts(["Use batch B3", "Use batch B4", "Use batch B3"].into_iter());
    assert_eq!(restore, ["Use batch B3", "Use batch B4", "Use batch B3"]);
    let first = crate::AiTurnRequest::retained_user_excerpts(["Use batch B3","Use batch B4"].into_iter());
    let next = crate::AiTurnRequest::retained_user_excerpts(first.iter().map(String::as_str).chain(["Use batch B3"]));
    assert_eq!(next, restore);
    let task = crate::AiTurnRequest::retained_user_task(next.iter().map(String::as_str)).unwrap();
    assert!(task.ends_with("Use batch B3"));
}
