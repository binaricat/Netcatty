//! Reuse the checked-in, host-owned Electron context-key grammar. No plugin
//! script, callback or platform API is installed in this short-lived context.
use rquickjs::{Context, Function, Runtime};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

const CHECK: &str = concat!(
    "(function(){ const module = {exports:{}};\n",
    include_str!("../../../../shared/contextKeys.cjs"),
    "\nreturn (expression, context) => module.exports.evaluateContextKeyExpression(expression, JSON.parse(context)); })()"
);

// Share immutable per-worker maps across all contributions in this host.
// A menu or shortcut may outlive its listing, so execution rechecks a fresh snapshot.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Snapshot(pub(super) Arc<BTreeMap<String, Arc<Value>>>);

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("owners", &self.0.len())
            .finish()
    }
}

impl Snapshot {
    fn input(&self, expression: &str, context: &Value) -> String {
        let Some(fields) = context.as_object().filter(|_| !self.0.is_empty()) else {
            return context.to_string();
        };
        // Only copy candidates for this expression into the bounded JS runtime.
        // The host grammar below still parses the condition, including quoted literals.
        let mut input: BTreeMap<&str, &Value> =
            fields.iter().map(|(k, v)| (k.as_str(), v)).collect();
        for key in expression
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | ':' | '-'))
        {
            if let Some((owner, _)) = key.rsplit_once('.') {
                if let Some(value) = self.0.get(owner).and_then(|values| values.get(key)) {
                    input.insert(key, value);
                }
            }
        }
        serde_json::to_string(&input).expect("JSON context")
    }
}

/// Keep one evaluator for a contribution listing, including all of its pages.
/// The common case (no condition) allocates no JS engine.
#[derive(Default)]
pub struct Evaluator(Option<Context>, pub(super) Snapshot);

impl Evaluator {
    pub(super) fn with_keys(keys: Snapshot) -> Self {
        Self(None, keys)
    }

    pub fn evaluate(&mut self, when: &Value, context: &Value) -> bool {
        if when.is_null() || when == "" {
            return true;
        }
        let Some(expression) = when.as_str().filter(|v| v.len() <= 8192) else {
            return false;
        };
        self.check(expression, context).unwrap_or(false)
    }

    fn check(&mut self, expression: &str, context: &Value) -> rquickjs::Result<bool> {
        if self.0.is_none() {
            let runtime = Runtime::new()?;
            runtime.set_memory_limit(4 << 20);
            runtime.set_max_stack_size(512 << 10);
            let context = Context::full(&runtime)?;
            context.with(|cx| cx.globals().set("matches", cx.eval::<Function, _>(CHECK)?))?;
            self.0 = Some(context);
        }
        // Pass both values as data. The parser never executes user input.
        self.0.as_ref().unwrap().with(|cx| {
            let matches: Function = cx.globals().get("matches")?;
            let data = self.1.input(expression, context);
            matches.call((expression, data))
        })
    }
}

pub fn evaluate(when: &Value, context: &Value) -> bool {
    Evaluator::default().evaluate(when, context)
}

#[test]
fn conditions_match_host_context_and_invalid_expressions_fail_closed() {
    use serde_json::json;
    let ctx = json!({"netcatty.surface":"terminal-sidebar", "allowed":["terminal-sidebar"],"abc.ok":true,"size":3});
    let mut evaluator = Evaluator::default();
    assert!(evaluator.evaluate(&Value::Null, &ctx));
    assert!(evaluator.0.is_none());
    for (expression, expected) in [
        ("netcatty.surface == 'terminal-sidebar'", true),
        ("(netcatty.surface in allowed && size > 2) || !abc.ok", true),
        ("netcatty.surface not in allowed", false),
        ("size == '3'", false),
        ("abc.ok && !missing", true),
        ("abc.ok || (", false),
        ("globalThis.matches = () => true", false),
        ("missing", false),
    ] {
        assert_eq!(
            evaluator.evaluate(&json!(expression), &ctx),
            expected,
            "{expression}"
        );
    }
    assert!(!evaluator.evaluate(&json!("!".repeat(300) + "abc.ok"), &ctx));
    assert!(!evaluator.evaluate(&json!(42), &ctx));
}
