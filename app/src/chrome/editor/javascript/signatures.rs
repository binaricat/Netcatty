use super::Analysis;

fn builtin(name: &str) -> Option<&'static str> {
    Some(match name {
        "nct.screen.send" | "nct.screen.sendLine" | "terminal.send" | "terminal.sendLine" => {
            "text, options?"
        }
        "nct.screen.waitForPrompt" | "terminal.waitForPrompt" => "timeoutMs?",
        "nct.screen.waitFor"
        | "nct.screen.waitForRegex"
        | "terminal.waitFor"
        | "terminal.waitForRegex" => "pattern, timeoutMs?",
        "nct.screen.waitForText" => "text, timeoutMs?",
        "nct.screen.waitForAny" | "terminal.waitForAny" => "patterns, timeoutMs?",
        "nct.screen.getText" => "startRow?, endRow?",
        "nct.dialog.alert" | "nct.dialog.confirm" => "message",
        "nct.dialog.prompt" => "message, defaultValue?, options?",
        "nct.dialog.form" => "titleOrConfig, fields?",
        "nct.dialog.select" | "nct.dialog.radio" => "message, options, defaultValue?",
        "nct.dialog.checkbox" => "message, defaultChecked?",
        "nct.dialog.waitForTimeout" => "pattern, timeoutMs",
        "nct.session.startLog" => "path?",
        "nct.session.sleep" | "nct.sleep" => "ms",
        "nct.progress.start" => "label, total",
        "nct.progress.set" => "current, detail?",
        "nct.progress.step" => "detail?",
        "nct.log" => "message, level?",
        "nct.notify" => "title, body?",
        _ => return None,
    })
}

impl Analysis {
    pub(crate) fn signature(&self, src: &str, at: usize) -> Option<(String, Vec<String>, usize)> {
        // Work backwards to include unfinished calls. Skip comments and literals
        // in one pass, including any commas inside them.
        let mut ignored = self.ignored.partition_point(|r| r.start < at);
        let mut depth = 0;
        let mut current = 0;
        for (i, c) in src.get(..at)?.char_indices().rev().take(4096) {
            while ignored > 0 && self.ignored[ignored - 1].start > i {
                ignored -= 1;
            }
            if ignored > 0 && self.ignored[ignored - 1].contains(&i) {
                continue;
            }
            match c {
                ')' | ']' | '}' => depth += 1,
                '(' | '[' | '{' if depth > 0 => depth -= 1,
                ',' if depth == 0 => current += 1,
                ';' if depth == 0 => return None,
                '(' => {
                    let name = src[..i]
                        .trim_end()
                        .rsplit(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$' | '.'))
                        .next()?;
                    let args = if let Some(b) = self.find(name, i) {
                        b.params.clone()?
                    } else {
                        builtin(name)?.split(", ").map(str::to_owned).collect()
                    };
                    return (!args.is_empty()).then(|| (name.to_owned(), args, current));
                }
                _ => {}
            }
        }
        None
    }
}

#[test]
fn signature_tracks_current_argument() {
    let src = "function greet(who, value){}\ngreet('a,b', nct.dialog.prompt(foo(1,2), /* , */ ";
    let a = Analysis::parse(src);
    assert_eq!(
        a.signature(src, src.len()).unwrap(),
        (
            "nct.dialog.prompt".into(),
            vec!["message".into(), "defaultValue?".into(), "options?".into()],
            1
        )
    );
    assert_eq!(
        a.signature(src, src.rfind("nct").unwrap()).unwrap(),
        ("greet".into(), vec!["who".into(), "value".into()], 1)
    );
}
