use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rquickjs::{TypedArray, function::Opt};

// rquickjs 0.15's as_array_buffer probes with JS_GetArrayBuffer, leaving
// a pending TypeError for valid typed-array views. It can break the next
// dynamic import (e.g. loading the database dashboard after decoding rows).
pub(super) fn buffer<'a, 'js>(obj: &'a Object<'js>) -> Option<&'a rquickjs::ArrayBuffer<'a>> {
    // SAFETY: the borrowed live value is checked with QuickJS's non-throwing predicate.
    unsafe { rquickjs::qjs::JS_IsArrayBuffer(obj.as_raw()).then(|| obj.ref_array_buffer()) }
}

fn encoder<'js>(ctx: Ctx<'js>) -> Result<Object<'js>> {
    let obj = Object::new(ctx.clone())?;
    obj.set("encoding", "utf-8")?;
    obj.set(
        "encode",
        Function::new(ctx, |cx: Ctx<'js>, text: Opt<String>| {
            TypedArray::<u8>::new_copy(cx, text.0.unwrap_or_default().as_bytes())
        })?,
    )?;
    Ok(obj)
}

fn decoder<'js>(ctx: Ctx<'js>, label: Opt<String>, opts: Opt<Object<'js>>) -> Result<Object<'js>> {
    let encoding = match label.0.as_deref() {
        None => encoding_rs::UTF_8,
        Some(raw) => match encoding_rs::Encoding::for_label(raw.trim().as_bytes()) {
            Some(enc) if enc != encoding_rs::REPLACEMENT => enc,
            _ => {
                return Err(Exception::throw_range(
                    &ctx,
                    &format!("unsupported encoding: {}", raw.trim()),
                ));
            }
        },
    };
    let flag = |key: &str| {
        opts.0
            .as_ref()
            .and_then(|o| o.get::<_, bool>(key).ok())
            .unwrap_or(false)
    };
    let fatal = flag("fatal");
    let ignore_bom = flag("ignoreBOM");
    let make_decoder = move || {
        if ignore_bom {
            encoding.new_decoder_without_bom_handling()
        } else {
            encoding.new_decoder_with_bom_removal()
        }
    };
    let state = RefCell::new(make_decoder());
    let obj = Object::new(ctx.clone())?;
    obj.set("encoding", encoding.name().to_ascii_lowercase())?;
    obj.set("fatal", fatal)?;
    obj.set("ignoreBOM", ignore_bom)?;
    obj.set(
        "decode",
        Function::new(
            ctx,
            move |ctx: Ctx<'js>, bytes: Opt<Value<'js>>, opts: Opt<Object<'js>>| {
                let stream = opts
                    .0
                    .and_then(|o| o.get::<_, bool>("stream").ok())
                    .unwrap_or(false);
                let owned;
                let bytes_val = bytes.0.filter(|v| !v.is_undefined());
                let data: &[u8] = if let Some(ref v) = bytes_val {
                    let slice = if let Some(buf) = v.as_object().and_then(buffer) {
                        unsafe { buf.as_bytes() }
                    } else if let Some(buf) = v.as_object().and_then(|o| o.as_typed_array::<u8>()) {
                        // No JS calls until decoding finishes.
                        unsafe { buf.as_bytes() }
                    } else if let Some(obj) = v.as_object() {
                        if let (Ok(buf), Ok(offset), Ok(len)) = (
                            obj.get::<_, rquickjs::ArrayBuffer>("buffer"),
                            obj.get::<_, usize>("byteOffset"),
                            obj.get::<_, usize>("byteLength"),
                        ) {
                            owned = unsafe {
                                buf.as_bytes()
                                    .and_then(|b| b.get(offset..offset.checked_add(len)?))
                                    .map(|b| b.to_vec())
                            };
                            owned.as_deref()
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let Some(slice) = slice else {
                        return Err(Exception::throw_type(
                            &ctx,
                            "expected Uint8Array or ArrayBuffer",
                        ));
                    };
                    slice
                } else {
                    &[]
                };

                let last = !stream;
                let mut dec = state.borrow_mut();
                let mut output = String::with_capacity(
                    if fatal {
                        dec.max_utf8_buffer_length_without_replacement(data.len())
                    } else {
                        dec.max_utf8_buffer_length(data.len())
                    }
                    .unwrap_or(data.len().saturating_mul(3).saturating_add(16)),
                );
                let mut rest = data;
                loop {
                    if fatal {
                        let (res, read) =
                            dec.decode_to_string_without_replacement(rest, &mut output, last);
                        rest = &rest[read..];
                        match res {
                            encoding_rs::DecoderResult::InputEmpty => break,
                            encoding_rs::DecoderResult::OutputFull => {
                                let extra = dec
                                    .max_utf8_buffer_length_without_replacement(rest.len())
                                    .unwrap_or(rest.len().saturating_mul(3).saturating_add(16))
                                    .max(16);
                                output.reserve(extra);
                            }
                            encoding_rs::DecoderResult::Malformed(_, _) => {
                                *dec = make_decoder();
                                return Err(Exception::throw_type(
                                    &ctx,
                                    "The encoded data was not valid for encoding",
                                ));
                            }
                        }
                    } else {
                        let (res, read, _) = dec.decode_to_string(rest, &mut output, last);
                        rest = &rest[read..];
                        match res {
                            encoding_rs::CoderResult::InputEmpty => break,
                            encoding_rs::CoderResult::OutputFull => {
                                let extra = dec
                                    .max_utf8_buffer_length(rest.len())
                                    .unwrap_or(rest.len().saturating_mul(3).saturating_add(16))
                                    .max(16);
                                output.reserve(extra);
                            }
                        }
                    }
                }
                if last {
                    *dec = make_decoder();
                }
                Ok(output)
            },
        )?,
    )?;
    Ok(obj)
}

pub(super) fn install(ctx: &Ctx) -> Result<()> {
    let g = ctx.globals();
    g.set(
        "TextEncoder",
        Function::new(ctx.clone(), encoder)?.with_constructor(true),
    )?;
    g.set(
        "TextDecoder",
        Function::new(ctx.clone(), decoder)?.with_constructor(true),
    )?;
    g.set(
        "btoa",
        Function::new(ctx.clone(), |ctx: Ctx, text: String| {
            let bytes = text
                .chars()
                .map(|c| u8::try_from(c as u32))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| Exception::throw_type(&ctx, "invalid binary string"))?;
            Ok::<_, Error>(STANDARD.encode(bytes))
        })?,
    )?;
    g.set(
        "atob",
        Function::new(ctx.clone(), |ctx: Ctx, mut text: String| {
            text.retain(|c| !c.is_ascii_whitespace());
            if !text.contains('=') {
                while text.len() % 4 != 0 {
                    text.push('=');
                }
            }
            STANDARD
                .decode(text)
                .map(|v| v.into_iter().map(char::from).collect::<String>())
                .map_err(|_| Exception::throw_type(&ctx, "invalid base64"))
        })?,
    )?;
    Ok(())
}
