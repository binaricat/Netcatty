//! Parse a draft as the same async function body as the runtime. The caller
//! passes source as data and the resulting function is never invoked.
use rquickjs::{CaughtError, Context, Function, Runtime};
use std::time::{Duration, Instant};

pub fn javascript_diagnostic(source: &str) -> Option<(usize, String)> {
    if source.trim().is_empty() || source.len() > 1024 * 1024 {
        return None;
    }
    let runtime = Runtime::new().ok()?;
    runtime.set_memory_limit(32 << 20);
    runtime.set_max_stack_size(384 << 10);
    let deadline = Instant::now() + Duration::from_millis(200);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let context = Context::full(&runtime).ok()?;
    context.with(|ctx| {
        let compile: Function = ctx
            .eval(
                r#"(body => {
            const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
            new AsyncFunction("terminal", "nct", "host", "sleep", "log", "notify", "console", body);
        })"#,
            )
            .ok()?;
        let err = compile.call::<_, ()>((source,)).err()?;
        let CaughtError::Exception(ex) = CaughtError::from_error(&ctx, err) else {
            return None;
        };
        if ex.as_object().get::<_, String>("name").ok()? != "SyntaxError" {
            return None;
        }
        // QuickJS adds two lines to wrap the body. Clamp an EOF diagnostic
        // to the last line typed by the user.
        let line = ex
            .stack()?
            .split("<input>:")
            .nth(1)?
            .split(':')
            .next()?
            .parse::<usize>()
            .ok()?;
        Some((
            line.saturating_sub(3)
                .min(source.lines().count().saturating_sub(1)),
            ex.message()?,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_use_draft_lines_and_never_execute_code() {
        assert!(javascript_diagnostic("throw Error('never run'); await nct.sleep(1);").is_none());
        let (line, message) = javascript_diagnostic("// 中文\nconst a = ;\nreturn 1;").unwrap();
        assert_eq!(line, 1);
        assert!(!message.is_empty());
    }
}
