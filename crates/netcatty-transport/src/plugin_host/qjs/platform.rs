mod canvas;
pub use canvas::register_canvas_fonts;

use super::*;
use rquickjs::{
    Array,
    function::{Opt, This},
    qjs,
};

// QuickJS serializes only supported structured values. Never permit bytecode,
// shared memory or data from outside this call.
fn clone_data<'js>(ctx: Ctx<'js>, input: Value<'js>) -> Result<Value<'js>> {
    // SAFETY: the input and output share this live context. The temporary
    // buffer is allocated and released by the same runtime, including on errors.
    unsafe {
        let raw = ctx.as_raw().as_ptr();
        let mut size = 0;
        let buf = qjs::JS_WriteObject(
            raw,
            &mut size,
            input.as_raw(),
            qjs::JS_WRITE_OBJ_REFERENCE as _,
        );
        if buf.is_null() {
            return Err(Error::Exception);
        }
        let output = qjs::JS_ReadObject(raw, buf, size, qjs::JS_READ_OBJ_REFERENCE as _);
        qjs::js_free(raw, buf.cast());
        if qjs::JS_IsException(output) {
            return Err(Error::Exception);
        }
        Ok(Value::from_raw(ctx, output))
    }
}

fn abort_controller<'js>(ctx: Ctx<'js>) -> Result<Object<'js>> {
    let controller = Object::new(ctx.clone())?;
    let signal = Object::new(ctx.clone())?;
    signal.set("aborted", false)?;
    signal.set("listeners", Array::new(ctx.clone())?)?;
    signal.set(
        "addEventListener",
        Function::new(
            ctx.clone(),
            |This(s): This<Object<'js>>, name: String, f: Function<'js>| {
                if name == "abort" && !s.get::<_, bool>("aborted")? {
                    let callbacks: Array = s.get("listeners")?;
                    if callbacks.len() >= 256 {
                        return Err(Error::Unknown);
                    }
                    callbacks.set(callbacks.len(), f)?;
                }
                Ok::<_, Error>(())
            },
        )?,
    )?;
    signal.set(
        "removeEventListener",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, This(s): This<Object<'js>>, name: String, f: Function<'js>| {
                if name == "abort" {
                    let keep = Array::new(cx)?;
                    for cb in s.get::<_, Array>("listeners")?.iter::<Function>() {
                        let cb = cb?;
                        if cb != f {
                            keep.set(keep.len(), cb)?;
                        }
                    }
                    s.set("listeners", keep)?;
                }
                Ok::<_, Error>(())
            },
        )?,
    )?;
    signal.set(
        "throwIfAborted",
        Function::new(ctx.clone(), |cx: Ctx<'js>, This(s): This<Object<'js>>| {
            if s.get::<_, bool>("aborted")? {
                return Err(cx.throw(s.get("reason")?));
            }
            Ok(())
        })?,
    )?;
    controller.set("signal", signal)?;
    controller.set(
        "abort",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, This(c): This<Object<'js>>, reason: Opt<Value<'js>>| {
                let s: Object = c.get("signal")?;
                if s.get::<_, bool>("aborted")? {
                    return Ok::<_, Error>(());
                }
                s.set("aborted", true)?;
                if let Some(reason) = reason.0 {
                    s.set("reason", reason)?;
                } else {
                    s.set("reason", "AbortError")?;
                }
                let callbacks: Array = s.get("listeners")?;
                s.set("listeners", Array::new(cx.clone())?)?;
                let event = Object::new(cx)?;
                event.set("type", "abort")?;
                event.set("target", s.clone())?;
                for cb in callbacks.iter::<Function>().take(256) {
                    cb?.call::<_, ()>((This(s.clone()), event.clone()))?;
                }
                if let Ok(cb) = s.get::<_, Function>("onabort") {
                    cb.call::<_, ()>((This(s), event))?;
                }
                Ok(())
            },
        )?,
    )?;
    Ok(controller)
}

pub(super) fn install(cx: &Ctx, interrupted: impl Fn() -> bool + 'static) -> Result<()> {
    canvas::install(cx, interrupted)?;
    cx.globals()
        .set("structuredClone", Function::new(cx.clone(), clone_data)?)?;
    cx.globals().set(
        "AbortController",
        Function::new(cx.clone(), abort_controller)?.with_constructor(true),
    )
}
