use super::*;
use std::collections::BTreeSet;

pub(super) struct Kind {
    pub opens: bool,
    pub closes: Vec<usize>,
    pub colored: bool,
}
pub(super) struct Rules {
    pub pattern: Option<regex::Regex>,
    pub longest: usize,
    pub has_colors: bool,
    pub tokens: HashMap<String, usize>,
    pub kinds: Vec<Kind>,
}
impl Rules {
    fn new(pairs: &[[String; 2]], colors: &[[String; 2]]) -> Self {
        let mut strings: BTreeSet<_> = BTreeSet::new();
        for [a, b] in pairs.iter().chain(colors) {
            strings.extend([a.to_ascii_lowercase(), b.to_ascii_lowercase()]);
        }
        let mut strings: Vec<_> = strings.into_iter().collect();
        strings.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let tokens: HashMap<_, _> = strings
            .iter()
            .enumerate()
            .map(|(i, t)| (t.clone(), i))
            .collect();
        let mut kinds: Vec<_> = strings
            .iter()
            .map(|_| Kind {
                opens: false,
                closes: vec![],
                colored: false,
            })
            .collect();
        for [a, b] in pairs.iter().chain(colors) {
            let i = tokens[&a.to_ascii_lowercase()];
            let j = tokens[&b.to_ascii_lowercase()];
            kinds[i].opens = true;
            kinds[j].closes.push(i);
        }
        for [a, b] in colors {
            kinds[tokens[&a.to_ascii_lowercase()]].colored = true;
            kinds[tokens[&b.to_ascii_lowercase()]].colored = true;
        }
        let alternatives = strings
            .iter()
            .map(|s| {
                let mut pat = regex::escape(s);
                if s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    pat.insert_str(0, r"\b");
                }
                if s.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    pat.push_str(r"\b");
                }
                pat
            })
            .collect::<Vec<_>>()
            .join("|");
        let pattern = (!alternatives.is_empty()).then(|| {
            regex::RegexBuilder::new(&alternatives)
                .case_insensitive(true)
                .unicode(false)
                .build()
                .expect("known bracket grammar")
        });
        Self {
            longest: strings.first().map_or(0, |s| s.len()),
            has_colors: !colors.is_empty(),
            pattern,
            tokens,
            kinds,
        }
    }
}
// Configuration read from the same Monaco 0.55.1 language contributions used by the
// Electron editor, including Netcatty's nginxLanguage.ts. Monaco's license is in
// app/assets/editor-minimap/LICENSE. An explicit empty color list means no rainbow.
static CATALOG: LazyLock<(Vec<Rules>, HashMap<String, usize>)> = LazyLock::new(|| {
    type Group = (Vec<String>, Vec<[String; 2]>, Vec<[String; 2]>);
    let groups: Vec<Group> =
        serde_json::from_str(include_str!("languages.json")).expect("bundled bracket rules");
    let mut rules = Vec::new();
    let mut index = HashMap::new();
    for (names, pairs, colors) in groups {
        let i = rules.len();
        rules.push(Rules::new(&pairs, &colors));
        for name in names {
            index.insert(name, i);
        }
    }
    (rules, index)
});
pub(super) fn for_language(language: &str) -> &'static Rules {
    let (rules, index) = &*CATALOG;
    &rules[*index.get(language).unwrap_or(&index["plaintext"])]
}
