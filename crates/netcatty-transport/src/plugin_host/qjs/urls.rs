//! Parsing and serialization only. No networking is exposed by these objects.
use super::*;
use rquickjs::{
    Coerced,
    function::{Opt, This},
    object::Accessor,
};
use url::{Url, form_urlencoded};

const URL_LIMIT: usize = 65_536;

// Unknown becomes an uncatchable QuickJS internal error. Invalid URL input
// must be catchable by the plugin, and may contain credentials. Use only
// static conversion metadata so the error never echoes the supplied URL.
fn invalid_url() -> Error {
    Error::new_from_js_message("string", "URL", "Invalid URL")
}

fn parse(input: &str) -> Result<Url> {
    if input.len() > URL_LIMIT {
        return Err(invalid_url());
    }
    Url::parse(input).map_err(|_| invalid_url())
}
fn read(obj: &Object) -> Result<Url> {
    parse(&obj.get::<_, String>("_url")?)
}

fn params<'js>(ctx: Ctx<'js>, owner: Object<'js>) -> Result<Object<'js>> {
    let obj = Object::new(ctx.clone())?;
    obj.set("_owner", owner)?;
    obj.set(
        "toString",
        Function::new(ctx.clone(), |This(obj): This<Object>| {
            Ok::<_, Error>(read(&obj.get("_owner")?)?.query().unwrap_or("").to_owned())
        })?,
    )?;
    obj.set(
        "get",
        Function::new(ctx.clone(), |This(obj): This<Object>, key: String| {
            let url = read(&obj.get("_owner")?)?;
            Ok::<_, Error>(
                url.query_pairs()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.into_owned()),
            )
        })?,
    )?;
    obj.set(
        "has",
        Function::new(ctx.clone(), |This(obj): This<Object>, key: String| {
            Ok::<_, Error>(
                read(&obj.get("_owner")?)?
                    .query_pairs()
                    .any(|(k, _)| k == key),
            )
        })?,
    )?;
    for op in ["set", "append", "delete"] {
        obj.set(
            op,
            Function::new(
                ctx.clone(),
                move |This(obj): This<Object>, key: String, value: Opt<Coerced<String>>| {
                    let owner: Object = obj.get("_owner")?;
                    let mut url = read(&owner)?;
                    let value = value.0.map(|v| v.0).unwrap_or_default();
                    let mut serializer = form_urlencoded::Serializer::new(String::new());
                    let mut found = false;
                    for (k, v) in url.query_pairs() {
                        if k != key || op == "append" {
                            serializer.append_pair(&k, &v);
                        } else if op == "set" && !found {
                            serializer.append_pair(&key, &value);
                            found = true;
                        }
                    }
                    if !found && op != "delete" {
                        serializer.append_pair(&key, &value);
                    }
                    let query = serializer.finish();
                    url.set_query((!query.is_empty()).then_some(query.as_str()));
                    if url.as_str().len() > URL_LIMIT {
                        return Err(invalid_url());
                    }
                    owner.set("_url", url.as_str())
                },
            )?,
        )?;
    }
    Ok(obj)
}

fn url<'js>(
    ctx: Ctx<'js>,
    Coerced(input): Coerced<String>,
    base: Opt<Coerced<String>>,
) -> Result<Object<'js>> {
    if input.len() > URL_LIMIT {
        return Err(invalid_url());
    }
    let url = match base.0 {
        Some(base) => parse(&base.0)?.join(&input).map_err(|_| invalid_url())?,
        None => parse(&input)?,
    };
    if url.as_str().len() > URL_LIMIT {
        return Err(invalid_url());
    }
    let obj = Object::new(ctx.clone())?;
    obj.set("_url", url.as_str())?;
    obj.set(
        "toString",
        Function::new(ctx.clone(), |This(obj): This<Object>| {
            obj.get::<_, String>("_url")
        })?,
    )?;
    obj.set("searchParams", params(ctx, obj.clone())?)?;
    for field in [
        "href", "origin", "protocol", "username", "password", "host", "hostname", "port",
        "pathname", "search", "hash",
    ] {
        obj.prop(
            field,
            Accessor::new(
                move |This(obj): This<Object>| {
                    let u = read(&obj)?;
                    Ok::<String, Error>(match field {
                        "href" => u.into(),
                        "origin" => u.origin().ascii_serialization(),
                        "protocol" => format!("{}:", u.scheme()),
                        "username" => u.username().into(),
                        "password" => u.password().unwrap_or("").into(),
                        "host" => u[url::Position::BeforeHost..url::Position::AfterPort].into(),
                        "hostname" => u.host_str().unwrap_or("").into(),
                        "port" => u.port().map(|v| v.to_string()).unwrap_or_default(),
                        "pathname" => u.path().into(),
                        "search" => u
                            .query()
                            .filter(|q| !q.is_empty())
                            .map(|q| format!("?{q}"))
                            .unwrap_or_default(),
                        _ => u
                            .fragment()
                            .filter(|q| !q.is_empty())
                            .map(|q| format!("#{q}"))
                            .unwrap_or_default(),
                    })
                },
                move |This(obj): This<Object>, Coerced(s): Coerced<String>| {
                    let mut u = read(&obj)?;
                    match field {
                        "href" => u = parse(&s)?,
                        "protocol" => u
                            .set_scheme(s.trim_end_matches(':'))
                            .map_err(|_| invalid_url())?,
                        "username" => u.set_username(&s).map_err(|_| invalid_url())?,
                        "password" => u.set_password(Some(&s)).map_err(|_| invalid_url())?,
                        "hostname" => u.set_host(Some(&s)).map_err(|_| invalid_url())?,
                        "host" => url::quirks::set_host(&mut u, &s).map_err(|_| invalid_url())?,
                        "port" => url::quirks::set_port(&mut u, &s).map_err(|_| invalid_url())?,
                        "pathname" => u.set_path(&s),
                        "search" => url::quirks::set_search(&mut u, &s),
                        "hash" => url::quirks::set_hash(&mut u, &s),
                        _ => return Err(invalid_url()),
                    }
                    if u.as_str().len() > URL_LIMIT {
                        return Err(invalid_url());
                    }
                    obj.set("_url", u.as_str())
                },
            ),
        )?;
    }
    Ok(obj)
}
pub(super) fn install<'js>(cx: &Ctx<'js>) -> Result<()> {
    cx.globals().set(
        "URL",
        Function::new(cx.clone(), url)?.with_constructor(true),
    )?;
    cx.globals().set(
        "URLSearchParams",
        Function::new(cx.clone(), |ctx: Ctx<'js>, text: Opt<String>| {
            let owner = Object::new(ctx.clone())?;
            let mut url = parse("https://params.invalid")?;
            let text = text.0.unwrap_or_default();
            let input = text.strip_prefix('?').unwrap_or(&text);
            if input.len() > URL_LIMIT {
                return Err(invalid_url());
            }
            url.query_pairs_mut()
                .extend_pairs(form_urlencoded::parse(input.as_bytes()));
            if url.as_str().len() > URL_LIMIT {
                return Err(invalid_url());
            }
            owner.set("_url", url.as_str())?;
            params(ctx, owner)
        })?
        .with_constructor(true),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_url_is_a_catchable_type_error() {
        let runtime = Runtime::new().unwrap();
        let context = Context::full(&runtime).unwrap();
        context.with(|ctx| {
            install(&ctx).unwrap();
            let result: String = ctx
                .eval(
                    r#"
                (() => {
                    try { new URL("http://db.invalid:nope"); }
                    catch (error) { return error.name; }
                    return "accepted";
                })()
            "#,
                )
                .unwrap();
            assert_eq!(result, "TypeError");
        });
    }

    #[test]
    fn invalid_inputs_do_not_leak_values_or_break_the_next_parse() {
        let runtime = Runtime::new().unwrap();
        let context = Context::full(&runtime).unwrap();
        context.with(|ctx| {
            install(&ctx).unwrap();
            let result: String=ctx.eval(r#"
                (() => {
                    const bad = 'http://test:privateProbe@db.invalid:nope';
                    const base = new URL('https://db.invalid/hello?enabled=1');
                    const original = base.href;
                    const large = 'a'.repeat(65537);
                    for (const attempt of [
                        () => new URL(bad),
                        () => new URL('/data',bad),
                        () => new URL(bad,original),
                        () => { base.href = bad; },
                        () => new URL(large,original),
                        () => new URL('http://db.invalid/'+'中'.repeat(10000)),
                        () => new URLSearchParams(large),
                        () => base.searchParams.set('x',large),
                    ]) {
                        try { attempt(); return 'accepted'; }
                        catch (e) {
                            if (!(e instanceof TypeError)) return 'wrong exception';
                            if (/privateProbe|db[.]invalid/.test(String(e))) return 'echoed input';
                        }
                        if (base.href!==original) return 'changed state';
                    }
                    const u = new URL("http://qa%20user:p%40ss@db.invalid:8765/audit%20db?sslmode=require");
                    if (u.hostname !== "db.invalid" || u.port !== "8765" ||
                        decodeURIComponent(u.username)!=="qa user" || decodeURIComponent(u.password)!=="p@ss" ||
                        decodeURIComponent(u.pathname)!=="/audit db" || u.searchParams.get("sslmode")!=="require")
                        return "invalid round trip";
                    if (typeof fetch!=="undefined" || typeof XMLHttpRequest!=="undefined" ||
                        typeof WebSocket!=="undefined") return "unexpected network API";
                    return "pass";
                })()
            "#).unwrap();
            assert_eq!(result, "pass");
        });
    }
}
