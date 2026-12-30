use super::*;

fn skill(name: &str, description: &str, body: &str) -> Skill {
    Skill {
        directory: format!("folder-{name}"),
        slug: slug(name),
        name: name.into(),
        description: description.into(),
        body: body.into(),
        warnings: vec![],
    }
}
fn prompt(skills: &[Skill], message: &str, selected: &[&str]) -> String {
    context(
        skills,
        message,
        &selected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    )
    .unwrap_or_default()
}

#[test]
fn whole_names_directory_mentions_and_overlap_use_stable_catalog_order() {
    let skills = [
        skill("Zulu", "agent task skills disk load", "z-body"),
        skill("Alpha", "disk load", "a-body"),
        skill("Beta", "disk load", "b-body"),
    ];
    for text in [
        "/usr/Zulu",
        "/Zulu",
        "ZuluX",
        "agent task skills",
        "disk",
        "example/Alpha.log",
    ] {
        assert!(!prompt(&skills, text, &[]).contains("###"), "{text}");
    }
    for text in ["please Zulu!", "run FOLDER-zulu:"] {
        assert!(prompt(&skills, text, &[]).ends_with("### Zulu\nz-body"));
    }
    let matched = prompt(&skills, "disk load", &[]);
    assert!(matched.ends_with("### Zulu\nz-body\n\n### Alpha\na-body"));
    assert!(
        prompt(&skills, "disk load Beta", &[]).ends_with("### Beta\nb-body\n\n### Zulu\nz-body")
    );
}

#[test]
fn explicit_choices_include_unavailable_entries_in_the_limit_and_keep_order() {
    let mut skills: Vec<_> = ["Zed", "Alpha", "Beta", "Gamma", "Last"]
        .iter()
        .map(|name| skill(name, "details", "text"))
        .collect();
    skills[1].warnings.push("not ready".into());
    let result = prompt(
        &skills,
        "",
        &["/Beta", "BETA!", "  ", "alpha", "Zed", "Gamma", "Last"],
    );
    assert!(result.contains("selected 1 additional"));
    assert!(result.contains("currently unavailable: /alpha."));
    assert!(result.ends_with("### Beta\ntext\n\n### Zed\ntext\n\n### Gamma\ntext"));
    assert!(prompt(&skills[1..2], "", &["Alpha"]).is_empty());
}

#[test]
fn index_budgets_use_utf16_and_long_descriptions_still_route() {
    let desc = format!("{}   route\nneedle", "🐈".repeat(82));
    let mut skills: Vec<_> = (0..10)
        .map(|n| skill(&format!("Skill {n}"), &desc, "body"))
        .collect();
    let result = prompt(&skills, "route needle", &[]);
    let index = result.lines().nth(2).unwrap();
    assert!(index.contains("; and 2 more."));
    assert!(!index.contains("needle"));
    assert_eq!(index.matches('🐈').count(), 8 * 78);
    assert!(result.contains("### Skill 0\nbody"));
    for s in &mut skills {
        s.name = "x".repeat(120)
    }
    assert!(prompt(&skills, "", &[]).contains("; and 6 more."));
}

#[test]
fn truncated_first_section_stops_and_later_overflow_omits_whole_bodies() {
    let mut skills = [
        skill("One", "a", &"a".repeat(6001)),
        skill("Two", "b", &"b".repeat(6000)),
        skill("Three", "c", " "),
    ];
    let ids = ["One", "Two", "Three"];
    let out = prompt(&skills, "", &ids);
    assert!(out.contains(&format!("### One\n{}\n\n", "a".repeat(6000))));
    assert!(out.contains("truncated to stay within the prompt budget: /one."));
    assert!(out.ends_with("budget: /two, /three."));
    skills[0].body.pop();
    let result = prompt(&skills, "", &ids);
    assert!(!result.contains("truncated") && !result.contains("### Two"));
    assert!(result.ends_with("budget: /two, /three."));
    skills[1].body = "b".repeat(5984);
    assert!(prompt(&skills, "", &ids).contains("### Two"));
}
