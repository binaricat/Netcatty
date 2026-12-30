//! Bounded inference over syntax only. Retain the original field range through aliases.
use super::*;

pub(super) type Fields = BTreeMap<String, (Range<usize>, String)>;

pub(super) fn documentation(node: Node, src: &str) -> Option<String> {
    let prev = node.prev_named_sibling()?;
    let text = &src[prev.byte_range()];
    (prev.kind() == "comment" && text.starts_with("/**") && text.len() <= 4096).then(|| {
        text.trim_start_matches("/**")
            .trim_end_matches("*/")
            .lines()
            .map(|line| line.trim().trim_start_matches('*').trim())
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    })
}

pub(super) fn annotation(doc: &str, tag: &str) -> Option<String> {
    let raw = doc
        .split_once(tag)?
        .1
        .trim_start_matches('s')
        .trim_start()
        .strip_prefix('{')?
        .split_once('}')?
        .0
        .trim();
    Some(
        match raw {
            "String" => "string",
            "Number" => "number",
            "Boolean" => "boolean",
            s if s.ends_with("[]") || s.starts_with("Array<") => "Array",
            other => other,
        }
        .into(),
    )
}

pub(super) fn param_types(n: Node, src: &str, params: &mut [Binding]) {
    let owner = n
        .parent()
        .filter(|p| p.kind() == "variable_declarator")
        .and_then(|v| v.parent())
        .unwrap_or(n);
    let Some(doc) = documentation(owner, src) else {
        return;
    };
    for entry in doc.split("@param").skip(1).take(32) {
        let Some((ty, rest)) = entry
            .trim_start()
            .strip_prefix('{')
            .and_then(|s| s.split_once('}'))
        else {
            continue;
        };
        let mut words = rest.split_whitespace();
        let Some(raw) = words.next() else { continue };
        let key = raw.trim_matches(['[', ']']).split('=').next().unwrap_or("");
        if let Some(b) = params.iter_mut().find(|p| p.name == key) {
            b.ty =
                annotation(&format!("@type {{{ty}}}"), "@type").unwrap_or_else(|| "unknown".into());
            b.doc = rest
                .trim_start()
                .strip_prefix(raw)
                .unwrap_or("")
                .split('@')
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches('-')
                .trim()
                .into();
        }
    }
}
fn returned(body: Node) -> Option<Node> {
    if body.kind() != "statement_block" {
        return Some(body);
    }
    let mut c = body.walk();
    let stmt = body
        .named_children(&mut c)
        .find(|n| n.kind() == "return_statement")?;
    stmt.named_child(0)
}

impl Analysis {
    pub(super) fn receiver(&self, path: &str, at: usize) -> Option<(&Binding, &str)> {
        let (root, key) = path.split_once('.').unwrap_or((path, ""));
        let b = self.find(root, at)?;
        let ty = if key.is_empty() {
            &b.ty
        } else {
            &b.fields.get(key)?.1
        };
        Some((b, ty))
    }
    pub(super) fn fields_of(
        &self,
        n: Node,
        src: &str,
        prefix: &str,
        out: &mut Fields,
        depth: usize,
    ) {
        if depth > 8 || out.len() >= 128 || prefix.len() > 512 {
            return;
        }
        match n.kind() {
            "parenthesized_expression" | "await_expression" => {
                if let Some(child) = n.named_child(0) {
                    self.fields_of(child, src, prefix, out, depth + 1)
                }
            }
            "call_expression"
            | "identifier"
            | "shorthand_property_identifier"
            | "member_expression" => {
                let receiver = n.child_by_field_name("function").unwrap_or(n);
                let path = &src[receiver.byte_range()];
                let (root, key) = path.split_once('.').unwrap_or((path, ""));
                let Some(binding) = self.find(root, n.start_byte()) else {
                    return;
                };
                let source = if n.kind() == "call_expression" {
                    &binding.return_fields
                } else {
                    &binding.fields
                };
                for (name, field) in source {
                    if out.len() >= 128 {
                        break;
                    }
                    let Some(name) = name.strip_prefix(key) else {
                        continue;
                    };
                    let name = if key.is_empty() {
                        name
                    } else if let Some(s) = name.strip_prefix('.') {
                        s
                    } else {
                        continue;
                    };
                    if prefix.len() + name.len() <= 512 {
                        out.insert(format!("{prefix}{name}"), field.clone());
                    }
                }
            }
            "object" => {
                let mut cursor = n.walk();
                for p in n.named_children(&mut cursor).take(128) {
                    if out.len() >= 128 {
                        break;
                    }
                    if p.kind() == "spread_element" {
                        if let Some(v) = p.named_child(0) {
                            self.fields_of(v, src, prefix, out, depth + 1);
                        }
                        continue;
                    }
                    let Some(key) = p
                        .child_by_field_name("key")
                        .or_else(|| p.child_by_field_name("name"))
                        .or_else(|| (p.kind() == "shorthand_property_identifier").then_some(p))
                    else {
                        continue;
                    };
                    if key.byte_range().len() > 128 {
                        continue;
                    }
                    let name = format!(
                        "{prefix}{}",
                        src[key.byte_range()].trim_matches(['\'', '"'])
                    );
                    let value = p.child_by_field_name("value").unwrap_or(p);
                    let ty = if function(p.kind()) {
                        "Function".into()
                    } else {
                        self.infer(value, src)
                    };
                    out.insert(name.clone(), (key.byte_range(), ty));
                    self.fields_of(value, src, &format!("{name}."), out, depth + 1);
                }
            }
            _ => {}
        }
    }
    pub(super) fn describe_function(&mut self, n: Node, src: &str) {
        let var = n.parent().filter(|p| p.kind() == "variable_declarator");
        let Some(name) = var.unwrap_or(n).child_by_field_name("name") else {
            return;
        };
        let Some(idx) = self
            .bindings
            .iter()
            .rposition(|b| b.declaration == name.byte_range())
        else {
            return;
        };
        let doc = description_for(var.and_then(|v| v.parent()).unwrap_or(n), src);
        let result = n.child_by_field_name("body").and_then(returned);
        let mut fields = Fields::new();
        if let Some(r) = result {
            self.fields_of(r, src, "", &mut fields, 0)
        }
        let mut ty = annotation(&doc, "@return")
            .or_else(|| result.map(|r| self.infer(r, src)))
            .unwrap_or_else(|| "void".into());
        let mut asynchronous = n.child(0).is_some_and(|c| c.kind() == "async");
        if let Some(inner) = ty
            .strip_prefix("Promise<")
            .and_then(|t| t.strip_suffix('>'))
        {
            asynchronous = true;
            ty = inner.to_owned();
        }
        let b = &mut self.bindings[idx];
        b.doc = doc;
        b.return_fields = fields;
        b.result = Some((asynchronous, ty));
        if let Some(args) = n
            .child_by_field_name("parameters")
            .or_else(|| n.child_by_field_name("parameter"))
        {
            let mut c = args.walk();
            b.params = Some(if args.kind() == "identifier" {
                vec![src[args.byte_range()].into()]
            } else {
                args.named_children(&mut c)
                    .filter(|x| x.kind() != "comment")
                    .take(32)
                    .filter(|x| x.byte_range().len() < 128)
                    .map(|x| src[x.byte_range()].to_owned())
                    .collect()
            });
        }
    }
}

fn description_for(node: Node, src: &str) -> String {
    documentation(node, src).unwrap_or_default()
}
