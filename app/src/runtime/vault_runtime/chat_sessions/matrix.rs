use super::*;
use serde_json::json;

fn pair(name: &str) -> [Value; 2] {
    [
        json!({"id":format!("{name}-call"),"role":"assistant","timestamp":101,"content":"",
            "toolCalls":[{"id":name,"name":"list_attachments","arguments":{}}]}),
        json!({"id":format!("{name}-result"),"role":"tool","timestamp":102,"content":"",
            "toolResults":[{"toolCallId":name,"content":name}]}),
    ]
}

fn fixture(pinned: usize) -> Value {
    let mut messages: Vec<_> = (0..500)
        .map(|i| {
            json!({"id":format!("m{i}"),
        "role":if i<pinned {"system"} else if i%2==0 {"user"} else {"assistant"},
        "content":format!("line{i}"),"timestamp":i})
        })
        .collect();
    messages.splice(101..103, pair("old"));
    messages.splice(485..487, pair("tail"));
    json!({"id":"chat","title":"test","agentId":"catty","scope":{"type":"terminal","targetId":"origin"},
        "messages":messages,"updatedAt":500,"contextCompaction":{"summary":"prior","compactedMessageCount":484}})
}

#[test]
fn concurrent_retention_preserves_both_turns_and_only_the_covered_prefix() {
    for cap in [500, 600] {
        for pinned in [0, 2] {
            for case in ["solo", "rename", "equal", "ab", "ba", "compact", "race"] {
                for _ in 0..if case == "race" { 5 } else { 1 } {
                    let dir = tempfile::tempdir().unwrap();
                    let store = ChatSessionStore::new(dir.path().into());
                    let mut base = fixture(pinned);
                    if case == "compact" {
                        base.as_object_mut().unwrap().remove("contextCompaction");
                    }
                    store.save(base.clone(), None).unwrap();
                    let turn = |side: &str| {
                        let mut row = base.clone();
                        let ms = row["messages"].as_array_mut().unwrap();
                        ms.push(json!({"id":side,"content":side,"role":"user","timestamp":510}));
                        if side == "b" || case == "equal" {
                            ms.extend(pair(side));
                        }
                        ms.push(json!({"id":format!("{side}-end"),"content":"ok","role":"assistant","timestamp":514}));
                        if cap == 500 {
                            let excess = ms.len() - cap;
                            ms.drain(pinned..pinned + excess);
                            if case != "compact" {
                                row["contextCompaction"]["compactedMessageCount"] =
                                    (484 - excess).into();
                            }
                        }
                        row
                    };
                    let (a, b) = (turn("a"), turn("b"));
                    let both = matches!(case, "ab" | "ba" | "equal" | "race");
                    if case == "race" {
                        let gate = std::sync::Barrier::new(2);
                        std::thread::scope(|s| {
                            for row in [a, b] {
                                let (store, base, gate) = (&store, &base, &gate);
                                s.spawn(move || {
                                    gate.wait();
                                    store
                                        .save_with_retention(row, Some(base), Some(cap))
                                        .unwrap();
                                });
                            }
                        });
                    } else {
                        if case == "rename" {
                            store.rename("chat", "manual").unwrap();
                        }
                        if case == "compact" {
                            store.save_compaction(&base, 484, "prior", None).unwrap();
                        }
                        let (first, last) = if case == "ba" { (a, b) } else { (b, a) };
                        if both {
                            store
                                .save_with_retention(first, Some(&base), Some(cap))
                                .unwrap();
                        }
                        store
                            .save_with_retention(last, Some(&base), Some(cap))
                            .unwrap();
                    }
                    let raw: Value = serde_json::from_slice(
                        &std::fs::read(dir.path().join("vault.json")).unwrap(),
                    )
                    .unwrap();
                    let cold = ChatSessionStore::new(dir.path().into())
                        .read()
                        .unwrap()
                        .remove(0);
                    assert_eq!(raw["payload"]["aiSessions"][0], cold);
                    if case == "rename" {
                        assert_eq!(cold["title"], "manual");
                    }
                    let ms = cold["messages"].as_array().unwrap();
                    let added = if case == "equal" {
                        8
                    } else if both {
                        6
                    } else {
                        2
                    };
                    let boundary = if cap == 500 { 484 - added } else { 484 };
                    assert_eq!(
                        cold["contextCompaction"]["compactedMessageCount"], boundary,
                        "{case} {cap} {pinned}"
                    );
                    assert_eq!(ms[boundary]["id"], "m484");
                    assert_eq!(ms.len(), cap.min(500 + added));
                    assert_eq!(
                        &ms[..pinned],
                        &base["messages"].as_array().unwrap()[..pinned]
                    );
                    for (name, covered) in [("old", true), ("tail", false)] {
                        let pos = ms.windows(2).position(|rows| rows == pair(name)).unwrap();
                        assert_eq!(pos < boundary, covered);
                    }
                    for id in ["a", "a-end", "b", "b-end"] {
                        assert_eq!(
                            ms.iter().filter(|m| m["id"] == id).count(),
                            usize::from(both || id.starts_with('a'))
                        );
                    }
                    if both {
                        assert!(ms.windows(2).any(|rows| rows == pair("b")));
                    }
                    if case == "equal" {
                        assert!(ms.windows(2).any(|rows| rows == pair("a")));
                    }
                }
            }
        }
    }
}

#[test]
fn ambiguous_history_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let base = fixture(2);
    store.save(base.clone(), None).unwrap();
    let path = dir.path().join("vault.json");
    for change in [
        "content",
        "result",
        "scope",
        "order",
        "duplicate",
        "boundary",
        "missing",
    ] {
        let mut other = base.clone();
        match change {
            "content" => other["messages"][4]["content"] = "replacement".into(),
            "result" => other["messages"][102]["toolResults"][0]["content"] = "changed".into(),
            "scope" => other["scope"]["targetId"] = "elsewhere".into(),
            "order" => other["messages"].as_array_mut().unwrap().swap(8, 9),
            "duplicate" => other["messages"][4]["id"] = "m5".into(),
            "boundary" => other["contextCompaction"]["compactedMessageCount"] = 5.into(),
            _ => {
                other.as_object_mut().unwrap().remove("contextCompaction");
            }
        }
        store.save(other.clone(), Some(&base)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut mine = base.clone();
        mine["messages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"draft","content":"unsent","role":"user","timestamp":501}));
        assert!(store.save(mine, Some(&base)).is_err(), "{change}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        store.save(base.clone(), Some(&other)).unwrap();
    }
}
