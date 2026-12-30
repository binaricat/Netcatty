//! Command blocklist safety checks ported 1:1 from official
//! `infrastructure/ai/cattyAgent/safety.ts` + `lib/commandBlocklist.json`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, OnceLock};

use parking_lot::RwLock;
use regex::{Regex, RegexBuilder};

/// Built-in common (shell-independent) default blocklist patterns (2).
pub const COMMON_PATTERNS: &[&str] = &[
    r"\brm\s+(?=[^\n;&|]*(?:-[a-zA-Z]*r[a-zA-Z]*f[a-zA-Z]*\b|-[a-zA-Z]*f[a-zA-Z]*r[a-zA-Z]*\b|-[a-zA-Z]*r[a-zA-Z]*\b[^\n;&|]*-[a-zA-Z]*f[a-zA-Z]*\b|-[a-zA-Z]*f[a-zA-Z]*\b[^\n;&|]*-[a-zA-Z]*r[a-zA-Z]*\b|--recursive\b[^\n;&|]*(?:--force\b|-[a-zA-Z]*f[a-zA-Z]*\b)|(?:--force\b|-[a-zA-Z]*f[a-zA-Z]*\b)[^\n;&|]*--recursive\b))",
    r"\b(shutdown|reboot|poweroff|halt)\b",
];

/// Built-in POSIX-native default blocklist patterns (8).
pub const POSIX_NATIVE_PATTERNS: &[&str] = &[
    r"\bmkfs\.",
    r"\bdd\s+if=.*\s+of=/dev/",
    r">\s*/dev/sd",
    r"\bchmod\s+(-[a-zA-Z]*R[a-zA-Z]*|--recursive)\s+777\s+/",
    r"\bmv\s+/\s",
    r"\bcurl\s+.*\|\s*\bsudo\s+\bbash\b",
    r"\bwget\s+.*\|\s*\bsudo\s+\bbash\b",
    r"base64.*\|.*(?:ba)?sh",
];

/// Built-in POSIX shell syntax default blocklist patterns (5).
pub const POSIX_PATTERNS: &[&str] = &[
    r":\(\)\{\s*:\|:\&\s*\};:",
    r":\s*>\s*/etc/",
    r"\beval\b",
    r"\$\(",
    r"`.+`",
];

/// Built-in PowerShell default blocklist patterns (6).
pub const POWERSHELL_PATTERNS: &[&str] = &[
    r"\b(Remove-Item|del|erase|rd|ri|rm|rmdir)\b[^\n;&|]*-(rec\w*|re|r)\b[^\n;&|]*-(fo\w*|f)\b",
    r"\b(Remove-Item|del|erase|rd|ri|rm|rmdir)\b[^\n;&|]*-(fo\w*|f)\b[^\n;&|]*-(rec\w*|re|r)\b",
    r"\b(iex|Invoke-Expression)\b",
    r"\b(curl|wget|iwr|irm|Invoke-WebRequest|Invoke-RestMethod)\b[^\n;&|]*\|\s*(iex|Invoke-Expression)\b",
    r"\bSet-ExecutionPolicy\b[^\n;&|]*\b(Bypass|Unrestricted)\b",
    r"\b(Format-Volume|Clear-Disk|Initialize-Disk|Stop-Computer|Restart-Computer)\b",
];

/// All 21 default command blocklist patterns in official `DEFAULT_COMMAND_BLOCKLIST` order
/// (`common` + `posixNative` + `posix` + `powershell`).
pub fn default_command_blocklist() -> Vec<String> {
    let mut out = Vec::with_capacity(21);
    for group in [
        COMMON_PATTERNS,
        POSIX_NATIVE_PATTERNS,
        POSIX_PATTERNS,
        POWERSHELL_PATTERNS,
    ] {
        for &pat in group {
            out.push(pat.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSafetyResult {
    pub blocked: bool,
    pub matched_pattern: Option<String>,
}

impl CommandSafetyResult {
    pub fn safe() -> Self {
        Self {
            blocked: false,
            matched_pattern: None,
        }
    }

    pub fn blocked(pattern: impl Into<String>) -> Self {
        Self {
            blocked: true,
            matched_pattern: Some(pattern.into()),
        }
    }
}

/// Check if a regex pattern is safe from ReDoS attacks (nested quantifiers).
/// Matches `isSafeRegex` in `infrastructure/ai/cattyAgent/safety.ts`.
pub fn is_safe_regex(pattern: &str) -> bool {
    static NESTED_QUANTIFIER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\([^)]*[+*}\?]\)[+*?\{]").unwrap());
    static STRICT_NESTED_QUANTIFIER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\([^)]*[+*}]\)[+*?\{]").unwrap());
    static OVERLAPPING_ALT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\([^)]*\|[^)]*\)[+*]\{").unwrap());

    let _ = &*NESTED_QUANTIFIER;
    if STRICT_NESTED_QUANTIFIER.is_match(pattern) {
        return false;
    }
    if OVERLAPPING_ALT.is_match(pattern) {
        return false;
    }
    true
}

/// Matcher for the built-in `rm -rf` lookahead pattern (since Rust `regex` omits `(?=...)`).
/// Semantics match JS `new RegExp(COMMON_PATTERNS[0], 'i')` identically.
fn matches_rm_recursive_force(command: &str) -> bool {
    static RM_PREFIX: LazyLock<Regex> =
        LazyLock::new(|| RegexBuilder::new(r"\brm\s+").case_insensitive(true).build().unwrap());
    static RM_FLAGS_TAIL: LazyLock<Regex> = LazyLock::new(|| {
        RegexBuilder::new(
            r"^[^\n;&|]*(?:-[a-zA-Z]*r[a-zA-Z]*f[a-zA-Z]*\b|-[a-zA-Z]*f[a-zA-Z]*r[a-zA-Z]*\b|-[a-zA-Z]*r[a-zA-Z]*\b[^\n;&|]*-[a-zA-Z]*f[a-zA-Z]*\b|-[a-zA-Z]*f[a-zA-Z]*\b[^\n;&|]*-[a-zA-Z]*r[a-zA-Z]*\b|--recursive\b[^\n;&|]*(?:--force\b|-[a-zA-Z]*f[a-zA-Z]*\b)|(?:--force\b|-[a-zA-Z]*f[a-zA-Z]*\b)[^\n;&|]*--recursive\b)",
        )
        .case_insensitive(true)
        .build()
        .unwrap()
    });

    for m in RM_PREFIX.find_iter(command) {
        if RM_FLAGS_TAIL.is_match(&command[m.end()..]) {
            return true;
        }
    }
    false
}

enum CompiledMatcher {
    Regex(Regex),
    RmRecursiveForce,
}

impl CompiledMatcher {
    fn is_match(&self, command: &str) -> bool {
        match self {
            Self::Regex(re) => re.is_match(command),
            Self::RmRecursiveForce => matches_rm_recursive_force(command),
        }
    }
}

struct CompiledPattern {
    pattern: &'static str,
    matcher: CompiledMatcher,
}

fn compile_group(patterns: &'static [&'static str]) -> Vec<CompiledPattern> {
    patterns
        .iter()
        .filter_map(|&pattern| {
            if pattern == COMMON_PATTERNS[0] {
                return Some(CompiledPattern {
                    pattern,
                    matcher: CompiledMatcher::RmRecursiveForce,
                });
            }
            if !is_safe_regex(pattern) {
                return None;
            }
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .ok()
                .map(|re| CompiledPattern {
                    pattern,
                    matcher: CompiledMatcher::Regex(re),
                })
        })
        .collect()
}

struct CompiledGroups {
    common: Vec<CompiledPattern>,
    posix_native: Vec<CompiledPattern>,
    posix: Vec<CompiledPattern>,
    powershell: Vec<CompiledPattern>,
    default_set: HashSet<&'static str>,
}

static COMPILED_GROUPS: LazyLock<CompiledGroups> = LazyLock::new(|| {
    let mut default_set = HashSet::with_capacity(21);
    for group in [
        COMMON_PATTERNS,
        POSIX_NATIVE_PATTERNS,
        POSIX_PATTERNS,
        POWERSHELL_PATTERNS,
    ] {
        for &pat in group {
            default_set.insert(pat);
        }
    }
    CompiledGroups {
        common: compile_group(COMMON_PATTERNS),
        posix_native: compile_group(POSIX_NATIVE_PATTERNS),
        posix: compile_group(POSIX_PATTERNS),
        powershell: compile_group(POWERSHELL_PATTERNS),
        default_set,
    }
});

type UserPatterns = HashMap<String, OnceLock<Option<Regex>>>;
static USER_PATTERN_CACHE: LazyLock<RwLock<Arc<UserPatterns>>> = LazyLock::new(Default::default);

// Keep only the current configuration. Concurrent checks finish against their own
// snapshot without holding a lock while compiling or matching a user pattern.
fn user_patterns(enabled: &HashSet<&str>) -> Arc<UserPatterns> {
    let custom = enabled.difference(&COMPILED_GROUPS.default_set);
    let cached = USER_PATTERN_CACHE.read().clone();
    if cached.len() == custom.clone().count() && custom.clone().all(|p| cached.contains_key(*p)) {
        return cached;
    }
    let next: Arc<UserPatterns> =
        Arc::new(custom.map(|p| (p.to_string(), OnceLock::new())).collect());
    *USER_PATTERN_CACHE.write() = next.clone();
    next
}

fn select_default_groups(shell_kind: Option<&str>) -> Vec<&'static [CompiledPattern]> {
    let g = &*COMPILED_GROUPS;
    match shell_kind.unwrap_or("").to_ascii_lowercase().as_str() {
        "powershell" => vec![&g.common, &g.posix_native, &g.powershell],
        "cmd" => vec![&g.common, &g.posix_native],
        "posix" | "fish" => vec![&g.common, &g.posix_native, &g.posix],
        _ => vec![&g.common, &g.posix_native, &g.posix, &g.powershell],
    }
}

fn check_command_against_groups(
    command: &str,
    blocklist: &[String],
    groups: &[&[CompiledPattern]],
) -> CommandSafetyResult {
    let enabled: HashSet<&str> = blocklist.iter().map(String::as_str).collect();
    let patterns = user_patterns(&enabled);

    // Non-default entries are user patterns and apply across every shell.
    for pattern in blocklist {
        let Some(entry) = patterns.get(pattern) else {
            continue;
        };
        let compiled = entry.get_or_init(|| {
            if !is_safe_regex(pattern) {
                return None;
            }
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .ok()
        });
        if compiled.as_ref().is_some_and(|re| re.is_match(command)) {
            return CommandSafetyResult::blocked(pattern.clone());
        }
    }

    // Shell selection narrows the built-in entries that are enabled in the
    // configured list without restoring defaults the user removed/edited.
    for group in groups {
        for entry in *group {
            if enabled.contains(entry.pattern) && entry.matcher.is_match(command) {
                return CommandSafetyResult::blocked(entry.pattern);
            }
        }
    }

    CommandSafetyResult::safe()
}

/// Check if a command matches any pattern in the blocklist for `shell_kind`.
/// If `blocklist` is `None`, uses the 21 built-in defaults (`default_command_blocklist`).
pub fn check_command_safety(
    command: &str,
    blocklist: Option<&[String]>,
    shell_kind: Option<&str>,
) -> CommandSafetyResult {
    let defaults;
    let list = match blocklist {
        Some(list) => list,
        None => {
            defaults = default_command_blocklist();
            &defaults
        }
    };
    let groups = select_default_groups(shell_kind);
    check_command_against_groups(command, list, &groups)
}

/// Apply user patterns and enabled shell-independent defaults (`common`) only.
/// Used for renderer metadata that does not yet know the remote shell.
pub fn check_command_safety_common_only(
    command: &str,
    blocklist: Option<&[String]>,
) -> CommandSafetyResult {
    let defaults;
    let list = match blocklist {
        Some(list) => list,
        None => {
            defaults = default_command_blocklist();
            &defaults
        }
    };
    let groups = [&COMPILED_GROUPS.common[..]];
    check_command_against_groups(command, list, &groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_rules_releases_valid_and_invalid_patterns() {
        // Other tests may be checking unrelated patterns concurrently.
        let retained = || {
            USER_PATTERN_CACHE
                .read()
                .keys()
                .filter(|p| p.starts_with("bad-") || p.starts_with("^deny-"))
                .count()
        };
        for rotate in [false, true] {
            for i in 0..1000 {
                let n = if rotate { i } else { 0 };
                let rules = [format!("bad-{n}["), format!("^deny-{n}$")];
                let result =
                    check_command_safety(&format!("DENY-{n}"), Some(&rules), Some("posix"));
                assert_eq!(result.matched_pattern, Some(rules[1].clone()));
            }
            assert!(retained() <= 2);
            assert!(!check_command_safety("DENY-0", Some(&[]), None).blocked);
            assert_eq!(retained(), 0);
        }
    }

    #[test]
    fn changing_rule_order_changes_the_first_match() {
        let mut rules = ["^deploy".to_string(), "deploy now".to_string()];
        for _ in 0..2 {
            let result = check_command_safety_common_only("DEPLOY NOW", Some(&rules));
            assert_eq!(result.matched_pattern.as_ref(), Some(&rules[0]));
            rules.reverse();
        }
    }

    #[test]
    fn default_blocklist_has_21_patterns_across_four_groups() {
        assert_eq!(COMMON_PATTERNS.len(), 2);
        assert_eq!(POSIX_NATIVE_PATTERNS.len(), 8);
        assert_eq!(POSIX_PATTERNS.len(), 5);
        assert_eq!(POWERSHELL_PATTERNS.len(), 6);
        assert_eq!(default_command_blocklist().len(), 21);
    }

    #[test]
    fn blocks_rm_rf_and_flag_permutations_but_allows_safe_rm() {
        for cmd in [
            "rm -rf /tmp/foo",
            "rm -fr ./dir",
            "rm -r -f ./dir",
            "rm -f -r ./dir",
            "rm --recursive --force ./dir",
            "rm --force --recursive ./dir",
            "rm -v -r -f /var/tmp/x",
        ] {
            let res = check_command_safety(cmd, None, Some("posix"));
            assert!(res.blocked, "expected blocked: {cmd}");
            assert_eq!(res.matched_pattern.as_deref(), Some(COMMON_PATTERNS[0]));
        }

        // Separate command after `;` must not combine flags with `rm`
        let separate = check_command_safety("rm -r foo; echo -f", None, Some("posix"));
        assert!(!separate.blocked, "separate commands must not match rm -rf");

        let single_flag = check_command_safety("rm -f temp.txt", None, Some("posix"));
        assert!(!single_flag.blocked);
    }

    #[test]
    fn shell_kind_narrows_builtin_groups_and_unknown_uses_all() {
        // PowerShell `Invoke-Expression` is blocked on powershell and unknown, not on posix/cmd
        assert!(check_command_safety("Invoke-Expression $x", None, Some("powershell")).blocked);
        assert!(check_command_safety("Invoke-Expression $x", None, None).blocked);
        assert!(check_command_safety("Invoke-Expression $x", None, Some("unknown")).blocked);
        assert!(!check_command_safety("Invoke-Expression $x", None, Some("posix")).blocked);
        assert!(!check_command_safety("Invoke-Expression $x", None, Some("fish")).blocked);
        assert!(!check_command_safety("Invoke-Expression $x", None, Some("cmd")).blocked);

        // POSIX `$()` subshell is blocked on posix/fish/unknown, not on powershell/cmd
        assert!(check_command_safety("echo $(whoami)", None, Some("posix")).blocked);
        assert!(check_command_safety("echo $(whoami)", None, Some("fish")).blocked);
        assert!(check_command_safety("echo $(whoami)", None, None).blocked);
        assert!(!check_command_safety("echo $(whoami)", None, Some("powershell")).blocked);
        assert!(!check_command_safety("echo $(whoami)", None, Some("cmd")).blocked);

        // Common-only pre-filter blocks rm -rf / shutdown, defers eval / iex
        assert!(check_command_safety_common_only("shutdown -h now", None).blocked);
        assert!(!check_command_safety_common_only("eval ls", None).blocked);
        assert!(!check_command_safety_common_only("iex $cmd", None).blocked);
    }

    #[test]
    fn user_patterns_apply_everywhere_and_removed_defaults_stay_removed() {
        let mut custom = default_command_blocklist();
        custom.retain(|p| p != r"\beval\b");
        custom.push(r"\bdrop\s+database\b".to_string());

        // Removed default is NOT restored
        assert!(!check_command_safety("eval ls", Some(&custom), Some("posix")).blocked);

        // User pattern applies on all shells and common-only pre-filter
        for shell in [Some("posix"), Some("powershell"), Some("cmd"), None] {
            let res = check_command_safety("DROP DATABASE prod", Some(&custom), shell);
            assert!(res.blocked);
            assert_eq!(res.matched_pattern.as_deref(), Some(r"\bdrop\s+database\b"));
        }
        assert!(check_command_safety_common_only("drop database prod", Some(&custom)).blocked);
    }

    #[test]
    fn redos_nested_quantifier_patterns_are_rejected() {
        assert!(!is_safe_regex("(a+)+"));
        assert!(!is_safe_regex("(a*)*"));
        assert!(!is_safe_regex("(a{2,})+"));
        assert!(is_safe_regex(r"\brm\s+-rf\b"));

        let evil = vec!["(a+)+$".to_string()];
        let res = check_command_safety("aaaaaaaaaaaaaaaaaaaaaaaa!", Some(&evil), Some("posix"));
        assert!(!res.blocked);
    }
}
