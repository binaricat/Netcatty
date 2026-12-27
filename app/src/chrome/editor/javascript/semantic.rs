//! Local JavaScript symbols. Source is parsed as data, never evaluated.
//! All ranges are UTF-8 offsets, converted at the editor boundary.
use std::{collections::BTreeMap, ops::Range};
use tree_sitter::{Node, Parser};

#[path = "embedded.rs"]
mod embedded;
#[path = "inference.rs"]
mod inference;
#[path = "signatures.rs"]
mod signatures;
#[derive(Debug)]
struct Binding {
    name: String,
    declaration: Range<usize>,
    scope: Range<usize>,
    kind: &'static str,
    ty: String,
    fields: inference::Fields,
    return_fields: inference::Fields,
    result: Option<(bool, String)>,
    params: Option<Vec<String>>,
    doc: String,
}

#[derive(Default)]
pub(crate) struct Analysis {
    document: bool,
    pub(super) syntax_error: Option<Range<usize>>,
    bindings: Vec<Binding>,
    ignored: Vec<Range<usize>>,
    writes: Vec<Range<usize>>,
    identifiers: Vec<Range<usize>>,
}

fn function(kind: &str) -> bool {
    matches!(
        kind,
        "function_declaration"
            | "function_expression"
            | "method_definition"
            | "arrow_function"
            | "generator_function"
            | "generator_function_declaration"
    )
}

fn scope(mut n: Node, hoisted: bool) -> Range<usize> {
    while let Some(parent) = n.parent() {
        n = parent;
        if function(n.kind())
            || (!hoisted
                && matches!(
                    n.kind(),
                    "statement_block"
                        | "for_statement"
                        | "for_in_statement"
                        | "catch_clause"
                        | "switch_body"
                ))
        {
            break;
        }
    }
    n.byte_range()
}

fn members(ty: &str) -> &'static str {
    match ty {
        "string"=>"length at charAt charCodeAt codePointAt concat endsWith includes indexOf lastIndexOf localeCompare match matchAll normalize padEnd padStart repeat replace replaceAll search slice split startsWith substring toLowerCase toUpperCase trim trimEnd trimStart",
        "number"=>"toExponential toFixed toPrecision toString valueOf",
        "Array"=>"length at concat entries every fill filter find findIndex flat flatMap forEach includes indexOf join keys lastIndexOf map pop push reduce reverse shift slice some sort splice unshift values",
        "Promise"=>"then catch finally",
        "RegExp"=>"exec test flags source global ignoreCase",
        "Map"=>"clear delete entries forEach get has keys set size values",
        "Set"=>"add clear delete entries forEach has keys size values",
        "nct"=>"version dialog session screen progress sleep log notify",
        "nct.screen"=>"send sendLine waitFor waitForText waitForRegex waitForAny waitForPrompt getText rows cols currentRow clear",
        "nct.session"=>"connected name hostname username isConnected getMeta startLog stopLog disconnect sleep",
        "nct.dialog"=>"alert confirm prompt form select radio checkbox waitForTimeout",
        "nct.progress"=>"start set step done",
        "terminal"=>"send sendLine sendCtrlC waitFor waitForRegex waitForAny waitForPrompt readOutput clearBuffer",
        "host"=>"label hostname username",
        _=>""
    }
}

fn property<'a>(object: Node<'a>, key: &str, src: &str) -> Option<Node<'a>> {
    let mut cursor = object.walk();
    for pair in object.named_children(&mut cursor) {
        if pair
            .child_by_field_name("key")
            .is_some_and(|k| src[k.byte_range()].trim_matches(['\'', '"']) == key)
        {
            return pair.child_by_field_name("value");
        }
    }
    None
}

// Both dialog.form({ fields }) and dialog.form(title, fields) are supported.
// Dynamic names and computed objects are deliberately left unresolved.
fn form_fields<'a>(value: Node<'a>, src: &str) -> Option<Node<'a>> {
    if value.kind() != "await_expression" {
        return None;
    }
    let call = value.named_child(0)?;
    if &src[call.child_by_field_name("function")?.byte_range()] != "nct.dialog.form" {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    let first = args.named_child(0)?;
    let fields = if first.kind() == "object" {
        property(first, "fields", src)?
    } else {
        args.named_child(1)?
    };
    (fields.kind() == "array").then_some(fields)
}

impl Analysis {
    pub(crate) fn parse(src: &str) -> Self {
        Self::parse_with(src, &tree_sitter_javascript::LANGUAGE.into(), false)
    }
    pub(super) fn parse_with(src: &str, language: &tree_sitter::Language, document: bool) -> Self {
        let mut out = Self {
            document,
            ..Self::default()
        };
        if src.len() > 1024 * 1024 {
            return out;
        }
        let mut parser = Parser::new();
        if parser.set_language(language).is_err() {
            return out;
        }
        let Some(tree) = parser.parse(src, None) else {
            return out;
        };
        out.visit_program(tree.root_node(), src);
        out
    }

    fn visit_program(&mut self, root: Node, src: &str) {
        if self.document && self.syntax_error.is_none() && root.has_error() {
            let mut n = root;
            for _ in 0..96 {
                let mut walk = n.walk();
                let bad = n.children(&mut walk).find(|c| c.has_error());
                let Some(child) = bad else { break };
                n = child;
            }
            self.syntax_error = Some(n.byte_range());
        }
        self.visit(root, src, 0);
    }

    fn find(&self, name: &str, at: usize) -> Option<&Binding> {
        self.bindings
            .iter()
            .rev()
            .filter(|b| b.name == name && b.scope.start <= at && at <= b.scope.end)
            .min_by_key(|b| b.scope.len())
    }
    pub(crate) fn in_code(&self, at: usize) -> bool {
        let end = self.ignored.partition_point(|r| r.start <= at);
        end == 0 || self.ignored[end - 1].end <= at
    }
    fn infer(&self, mut n: Node, src: &str) -> String {
        while n.kind() == "parenthesized_expression" {
            let Some(child) = n.named_child(0) else {
                return "unknown".into();
            };
            n = child;
        }
        let raw = &src[n.byte_range()];
        match n.kind() {
            "string" | "template_string" => "string",
            "array" => "Array",
            "object" => "object",
            "number" => "number",
            "true" | "false" => "boolean",
            "regex" => "RegExp",
            "arrow_function" | "function_expression" => "Function",
            "identifier" | "shorthand_property_identifier" => {
                return self
                    .find(raw, n.start_byte())
                    .map(|b| b.ty.clone())
                    .unwrap_or_else(|| match raw {
                        "terminal" | "host" | "nct" if !self.document => raw.to_owned(),
                        _ => "unknown".into(),
                    })
            }
            "new_expression" => {
                return n
                    .child_by_field_name("constructor")
                    .map(|x| src[x.byte_range()].to_owned())
                    .unwrap_or_default()
            }
            "member_expression" if self.receiver(raw, n.start_byte()).is_some() => {
                return self.receiver(raw, n.start_byte()).unwrap().1.into()
            }
            "member_expression" if self.document => "unknown",
            "member_expression" => match raw {
                "nct.screen.rows" | "nct.screen.cols" | "nct.screen.currentRow" => "number",
                "nct.session.connected" => "boolean",
                "nct.version"
                | "nct.session.name"
                | "nct.session.hostname"
                | "nct.session.username" => "string",
                "nct.screen" | "nct.session" | "nct.dialog" | "nct.progress" => raw,
                _ => "unknown",
            },
            "await_expression" | "call_expression" => {
                let awaited = n.kind() == "await_expression";
                let call = if awaited { n.named_child(0) } else { Some(n) };
                let name = call
                    .and_then(|c| c.child_by_field_name("function"))
                    .map(|f| &src[f.byte_range()])
                    .unwrap_or("");
                if let Some((is_async, ty)) = self
                    .find(name, n.start_byte())
                    .and_then(|b| b.result.as_ref())
                {
                    return if *is_async && !awaited {
                        "Promise".into()
                    } else {
                        ty.clone()
                    };
                }
                if let Some((obj, method)) = name.rsplit_once('.') {
                    if let Some((_, ty)) = self.receiver(obj, n.start_byte()) {
                        match (ty, method) {
                            ("string", "split")
                            | ("Array", "map" | "filter" | "slice" | "flat" | "flatMap") => {
                                return "Array".into()
                            }
                            (
                                "string",
                                "trim" | "slice" | "replace" | "replaceAll" | "substring"
                                | "toUpperCase" | "toLowerCase",
                            )
                            | ("Array", "join")
                            | ("number", "toFixed") => return "string".into(),
                            ("string" | "Array", "includes") | ("RegExp", "test") => {
                                return "boolean".into()
                            }
                            _ => {}
                        }
                    }
                }
                if self.document && (name.starts_with("nct.") || name.starts_with("terminal.")) {
                    return "unknown".into();
                }
                match name {
                    "String" | "JSON.stringify" => "string",
                    "Array" | "Array.from" | "Object.keys" | "Object.values" | "Object.entries" => {
                        "Array"
                    }
                    "Number" | "parseInt" | "parseFloat" => "number",
                    "Boolean" | "Array.isArray" => "boolean",
                    _ if !awaited
                        && (name.starts_with("nct.") && name != "nct.log"
                            || name.starts_with("terminal.")) =>
                    {
                        "Promise"
                    }
                    "nct.screen.getText"
                    | "terminal.readOutput"
                    | "nct.dialog.prompt"
                    | "nct.dialog.radio"
                    | "nct.dialog.select" => "string",
                    "nct.dialog.confirm" | "nct.dialog.checkbox" | "nct.session.isConnected" => {
                        "boolean"
                    }
                    "nct.screen.waitForPrompt"
                    | "terminal.waitForPrompt"
                    | "nct.screen.waitForAny"
                    | "terminal.waitForAny" => "number",
                    "nct.dialog.form" | "nct.session.getMeta" => "object",
                    _ => "unknown",
                }
            }
            _ => "unknown",
        }
        .into()
    }
    fn bind(
        &mut self,
        n: Node,
        src: &str,
        kind: &'static str,
        scope: Range<usize>,
        value: Option<Node>,
        depth: usize,
    ) {
        if depth > 48 || self.bindings.len() >= 2048 {
            return;
        }
        match n.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => {
                let mut fields = BTreeMap::new();
                if let Some(array) = value
                    .filter(|_| !self.document)
                    .and_then(|v| form_fields(v, src))
                {
                    let mut cursor = array.walk();
                    for spec in array.named_children(&mut cursor).take(128) {
                        let Some(name) =
                            property(spec, "name", src).filter(|n| n.kind() == "string")
                        else {
                            continue;
                        };
                        let field_type = property(spec, "type", src)
                            .map(|n| src[n.byte_range()].trim_matches(['\'', '"']));
                        let ty = match field_type {
                            Some("checkbox") => "boolean",
                            Some("number") => "number",
                            _ => "string",
                        };
                        let range = name.start_byte() + 1..name.end_byte() - 1;
                        if let Some(key) = src.get(range.clone()).filter(|key| !key.is_empty()) {
                            fields.insert(key.to_owned(), (range, ty.into()));
                        }
                    }
                }
                if let Some(v) = value {
                    self.fields_of(v, src, "", &mut fields, 0);
                }
                let doc = n
                    .parent()
                    .filter(|p| p.kind() == "variable_declarator")
                    .and_then(|p| p.parent())
                    .and_then(|p| inference::documentation(p, src))
                    .unwrap_or_default();
                let ty = value.map(|v| self.infer(v, src)).unwrap_or_else(|| {
                    if kind == "function" {
                        "Function"
                    } else {
                        "unknown"
                    }
                    .into()
                });
                self.bindings.push(Binding {
                    name: src[n.byte_range()].to_owned(),
                    declaration: n.byte_range(),
                    scope,
                    kind,
                    ty: n
                        .parent()
                        .and_then(|p| p.child_by_field_name("type"))
                        .and_then(|t| {
                            let ty = src[t.byte_range()].trim_start_matches(':').trim();
                            (ty.len() < 128).then(|| {
                                if ty.ends_with("[]") || ty.starts_with("Array<") {
                                    "Array".into()
                                } else {
                                    ty.to_owned()
                                }
                            })
                        })
                        .or_else(|| inference::annotation(&doc, "@type"))
                        .unwrap_or(ty),
                    fields,
                    doc,
                    params: None,
                    result: None,
                    return_fields: BTreeMap::new(),
                });
            }
            "required_parameter" | "optional_parameter" => {
                if let Some(param) = n.child_by_field_name("pattern") {
                    self.bind(
                        param,
                        src,
                        kind,
                        scope,
                        n.child_by_field_name("value"),
                        depth + 1,
                    );
                }
            }
            "pair_pattern" | "assignment_pattern" | "object_assignment_pattern" => {
                if let Some(child) = n
                    .child_by_field_name("value")
                    .or_else(|| n.child_by_field_name("left"))
                {
                    self.bind(
                        child,
                        src,
                        kind,
                        scope,
                        n.child_by_field_name("right"),
                        depth + 1,
                    );
                }
            }
            "formal_parameters" | "array_pattern" | "object_pattern" | "rest_pattern" => {
                let mut cursor = n.walk();
                for child in n.named_children(&mut cursor) {
                    self.bind(child, src, kind, scope.clone(), None, depth + 1);
                }
            }
            _ => {}
        }
    }
    fn visit(&mut self, n: Node, src: &str, depth: usize) {
        if depth > 96 {
            return;
        }
        match n.kind() {
            "comment" | "string" | "string_fragment" | "regex" => {
                self.ignored.push(n.byte_range());
                return;
            }
            "identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern" => {
                self.identifiers.push(n.byte_range());
            }
            "variable_declarator" => {
                if let (Some(name), Some(parent)) = (n.child_by_field_name("name"), n.parent()) {
                    let kind = match parent.child(0).map(|x| x.kind()) {
                        Some("const") => "const",
                        Some("var") => "var",
                        _ => "let",
                    };
                    self.bind(
                        name,
                        src,
                        kind,
                        scope(n, kind == "var"),
                        n.child_by_field_name("value"),
                        0,
                    );
                }
            }
            "catch_clause" => {
                if let Some(param) = n.child_by_field_name("parameter") {
                    self.bind(param, src, "catch", n.byte_range(), None, 0);
                }
            }
            k if function(k) => {
                if let Some(name) = n.child_by_field_name("name") {
                    let range = if k.ends_with("declaration") {
                        scope(n, false)
                    } else {
                        n.byte_range()
                    };
                    self.bind(name, src, "function", range, None, 0);
                }
                if let Some(params) = n
                    .child_by_field_name("parameters")
                    .or_else(|| n.child_by_field_name("parameter"))
                {
                    let start = self.bindings.len();
                    self.bind(params, src, "parameter", n.byte_range(), None, 0);
                    inference::param_types(n, src, &mut self.bindings[start..]);
                }
            }
            "assignment_expression" | "augmented_assignment_expression" | "update_expression" => {
                if let Some(left) = n
                    .child_by_field_name("left")
                    .or_else(|| n.child_by_field_name("argument"))
                    .filter(|n| n.kind() == "identifier")
                {
                    self.writes.push(left.byte_range());
                }
            }
            _ => {}
        }
        let mut cursor = n.walk();
        for child in n.named_children(&mut cursor) {
            self.visit(child, src, depth + 1);
        }
        if function(n.kind()) {
            self.describe_function(n, src);
        }
    }
    pub(crate) fn references(&self, src: &str, at: usize) -> Vec<Range<usize>> {
        let Some((origin, decl, _)) = self.symbol(src, at) else {
            return vec![];
        };
        if !self.identifiers.contains(&origin) || !self.identifiers.contains(&decl) {
            return vec![];
        }
        let name = &src[decl.clone()];
        self.identifiers
            .iter()
            .filter(|r| {
                &src[(*r).clone()] == name
                    && self
                        .find(name, r.start)
                        .is_some_and(|b| b.declaration == decl)
            })
            .cloned()
            .collect()
    }
    pub(crate) fn warnings(&self, src: &str) -> Vec<(Range<usize>, String)> {
        self.writes
            .iter()
            .filter_map(|r| {
                let name = &src[r.clone()];
                let Some(b) = self.find(name, r.start) else {
                    return Some((r.clone(), format!("Cannot find name '{name}'.")));
                };
                (b.kind == "const").then(|| {
                    (
                        r.clone(),
                        format!("Cannot assign to '{name}' because it is a constant."),
                    )
                })
            })
            .take(64)
            .collect()
    }
    pub(crate) fn symbol(
        &self,
        src: &str,
        at: usize,
    ) -> Option<(Range<usize>, Range<usize>, String)> {
        let split = |c: char| !c.is_alphanumeric() && c != '_' && c != '$';
        let before = src.get(..at)?.rsplit(split).next()?;
        let after = src.get(at..)?.split(split).next()?;
        let r = at - before.len()..at + after.len();
        if let Some(base) = src[..r.start].trim_end().strip_suffix('.') {
            if !self.in_code(r.start) {
                return None;
            }
            let receiver = base
                .trim_end_matches('?')
                .trim_end()
                .rsplit(|c| split(c) && c != '.')
                .next()?;
            let (root, rest) = receiver.split_once('.').unwrap_or((receiver, ""));
            let key = if rest.is_empty() {
                src[r.clone()].to_string()
            } else {
                format!("{rest}.{}", &src[r.clone()])
            };
            let (decl, ty) = self.find(root, r.start)?.fields.get(&key)?;
            return Some((
                r.clone(),
                decl.clone(),
                format!("{}.{}: {}", receiver, &src[r], ty),
            ));
        }
        if r.is_empty() || !self.in_code(r.start) {
            return None;
        }
        let b = self.find(&src[r.clone()], r.start)?;
        Some((r, b.declaration.clone(), {
            let mut tip = if let Some(params) = &b.params {
                format!(
                    "{}({}): {}",
                    b.name,
                    params.join(", "),
                    b.result
                        .as_ref()
                        .map(|(promise, ty)| if *promise {
                            format!("Promise<{ty}>")
                        } else {
                            ty.clone()
                        })
                        .unwrap_or_else(|| "unknown".to_string())
                )
            } else {
                format!("{} {}: {}", b.kind, b.name, b.ty)
            };
            if !b.doc.is_empty() {
                tip.push_str("\n");
                tip.push_str(&b.doc)
            }
            tip
        }))
    }
    pub(crate) fn complete(&self, word: &str, at: usize) -> BTreeMap<String, String> {
        let mut result = BTreeMap::new();
        if let Some((base, prefix)) = word.rsplit_once('.') {
            let local = self.receiver(base, at);
            let ty = local.map(|(_, ty)| ty).unwrap_or(base);
            if let Some((binding, _)) = local {
                let path = base
                    .split_once('.')
                    .map(|(_, p)| format!("{p}."))
                    .unwrap_or_default();
                for (field, (_, ty)) in &binding.fields {
                    let Some(name) = field.strip_prefix(&path).filter(|name| !name.contains('.'))
                    else {
                        continue;
                    };
                    if name.starts_with(prefix) && name != prefix {
                        result.insert(format!("{base}.{name}"), format!("{name}: {ty}"));
                    }
                }
            }
            if self.document
                && (matches!(ty, "nct" | "terminal" | "host") || ty.starts_with("nct."))
            {
                return result;
            }
            for name in members(ty).split_whitespace() {
                if name.starts_with(prefix) && name != prefix {
                    result.insert(format!("{base}.{name}"), format!("{ty}.{name}"));
                }
            }
        } else {
            for b in &self.bindings {
                if b.name.starts_with(word)
                    && b.name != word
                    && b.scope.start <= at
                    && at <= b.scope.end
                    && (b.declaration.start < at || b.kind == "function")
                {
                    result.insert(b.name.clone(), format!("{} {}: {}", b.kind, b.name, b.ty));
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadowed_names_and_destructuring_resolve_to_the_nearest_scope() {
        let src="const 外层 = 1; function show({name: alias}, n = 0) { const 外层 = 'a'; return 外层 + alias + n; } log(外层);";
        let a = Analysis::parse(src);
        let pos = src.find("外层 +").unwrap();
        assert_eq!(
            a.symbol(src, pos).unwrap().1.start,
            src.find("外层 = '").unwrap()
        );
        assert_eq!(
            a.symbol(src, src.rfind("外层").unwrap()).unwrap().1.start,
            src.find("外层").unwrap()
        );
        assert!(a.complete("al", pos).contains_key("alias"));
        assert!(a.complete("al", src.len()).is_empty());
        assert!(a.complete("外层.tr", pos).contains_key("外层.trim"));
        assert!(a
            .complete("外层.toF", src.len())
            .contains_key("外层.toFixed"));
    }
    #[test]
    fn script_api_results_objects_and_promises_offer_different_members() {
        let src="const raw = nct.screen.getText(); const text = await nct.screen.getText(); const opts = {port: 22, user: 'me'}; const rows = [];";
        let a = Analysis::parse(src);
        for (word, name) in [
            ("raw.th", "raw.then"),
            ("text.spl", "text.split"),
            ("opts.po", "opts.port"),
            ("rows.ma", "rows.map"),
            ("nct.session.con", "nct.session.connected"),
        ] {
            assert!(a.complete(word, src.len()).contains_key(name), "{word}");
        }
    }
    #[test]
    fn only_real_writes_to_constants_are_warned() {
        let src="const total=1; // total++\nfunction test(total){total++;} let text='total++'; obj.total=3; total+=2;";
        let a = Analysis::parse(src);
        assert_eq!(a.warnings(src).len(), 1);
        assert_eq!(a.warnings(src)[0].0.start, src.rfind("total").unwrap());
        assert!(a.symbol(src, src.find("total++").unwrap()).is_none());
        assert!(a.symbol(src, src.find("'total").unwrap() + 1).is_none());
        assert!(a.symbol(src, src.find(".total").unwrap() + 1).is_none());
    }
    #[test]
    fn form_fields_and_object_properties_link_back_to_their_source() {
        for args in [
            "{fields:[{name:'count',type:'number'}]}",
            "'Title', [{name:'count',type:'number'}]",
        ] {
            let src=format!("const form=await nct.dialog.form({args}); const opts={{path:'x'}}; log(form.count);");
            let a = Analysis::parse(&src);
            assert_eq!(
                a.complete("form.co", src.len())["form.count"],
                "count: number"
            );
            assert!(a
                .complete("form.count.toF", src.len())
                .contains_key("form.count.toFixed"));
            assert!(a
                .complete("opts.path.tr", src.len())
                .contains_key("opts.path.trim"));
            assert_eq!(
                a.symbol(&src, src.rfind("count").unwrap()).unwrap().1.start,
                src.find("count").unwrap()
            );
        }
    }
}

#[test]
fn nested_return_values_and_aliases_keep_member_types_and_locations() {
    let src="function make(){const cfg={server:{name:'me'}};return cfg;} const result=make(); const copy=result.server; const f=async (key)=>42; const count=await f('x'); const p=f('n'); log(result.server.name);";
    let a = Analysis::parse(src);
    for (w, k) in [
        ("result.ser", "result.server"),
        ("result.server.na", "result.server.name"),
        ("result.server.name.tr", "result.server.name.trim"),
        ("copy.na", "copy.name"),
        ("count.toF", "count.toFixed"),
        ("p.th", "p.then"),
    ] {
        assert!(a.complete(w, src.len()).contains_key(k), "{w}");
    }
    assert_eq!(
        a.symbol(src, src.rfind("name").unwrap()).unwrap().1.start,
        src.find("name").unwrap()
    );
}

#[test]
fn refs_exclude_fields_shadowing_and_comments() {
    let src =
        "const 名字=1; // 名字\nfunction f(名字){return 名字;} log({名字:名字}, x.名字, '名字');";
    let a = Analysis::parse(src);
    assert_eq!(a.references(src, src.find("名字").unwrap()).len(), 2);
    assert_eq!(a.references(src, src.find("名字)").unwrap()).len(), 2);
    assert!(a.references(src, src.find(".名字").unwrap() + 1).is_empty());
}
#[test]
fn jsdoc_and_large_draft() {
    let src=format!("/*{}*/\n/** @type {{string}} */ const msg = unknown(); /** Docs @returns {{number}} */ function id(x) {{return x;}} const v=id(1);","x".repeat(300000));
    let a = Analysis::parse(&src);
    assert!(a.complete("msg.tr", src.len()).contains_key("msg.trim"));
    assert!(a.complete("v.toF", src.len()).contains_key("v.toFixed"));
    assert!(a
        .symbol(&src, src.rfind("id(").unwrap())
        .unwrap()
        .2
        .contains("Docs"));
}

#[test]
fn unresolved_writes_ignore_property_names_and_declared_bindings() {
    let src = "let ok;ok=1; other=3; api.other=4; // absent=0";
    let warnings = Analysis::parse(src).warnings(src);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].0.start, src.find("other").unwrap());
}

#[test]
fn jsdoc_parameter_and_async_return_types_follow_the_function_scope() {
    let s="/** @param {string} [name=''] - host name @returns {Promise<number>} */ const lookup=async (name)=>name.length; const port=await lookup('a'); const job=lookup('b');";
    let a = Analysis::parse(s);
    let at = s.find("name.length").unwrap();
    assert!(a.symbol(s, at).unwrap().2.contains("host name"));
    assert!(a.complete("name.tr", at).contains_key("name.trim"));
    assert!(a.complete("name.tr", s.len()).is_empty());
    assert!(a.complete("port.toF", s.len()).contains_key("port.toFixed"));
    assert!(a.complete("job.th", s.len()).contains_key("job.then"));
}
