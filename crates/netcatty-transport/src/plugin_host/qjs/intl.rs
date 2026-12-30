//! Small locale surface used by the bundled monitoring and database views.
use super::*;
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences, preferences::CollationNumericOrdering,
};
use rquickjs::function::{Opt, This};

fn collator(locale: Option<String>, options: Option<Object>) -> Result<CollatorBorrowed<'static>> {
    let mut prefs = match locale {
        Some(tag) => CollatorPreferences::from(
            tag.parse::<icu_locale_core::Locale>()
                .map_err(|_| Error::Unknown)?,
        ),
        None => CollatorPreferences::default(),
    };
    if options
        .and_then(|o| o.get::<_, bool>("numeric").ok())
        .unwrap_or(false)
    {
        prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    }
    Collator::try_new(prefs, Default::default()).map_err(|_| Error::Unknown)
}

fn decimal(n: f64, max: usize, min: usize, grouping: bool) -> String {
    if !n.is_finite() {
        return n.to_string();
    }
    let raw = format!("{:.*}", max, n.abs());
    let (whole, fraction) = raw.split_once('.').unwrap_or((&raw, ""));
    let mut result = String::new();
    if n.is_sign_negative() {
        result.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if grouping && i > 0 && (whole.len() - i) % 3 == 0 {
            result.push(',');
        }
        result.push(c);
    }
    let end = fraction.trim_end_matches('0').len().max(min);
    if end > 0 {
        result.push('.');
        result.push_str(&fraction[..end]);
    }
    result
}

pub(super) fn install<'js>(cx: &Ctx<'js>) -> Result<()> {
    let intl = Object::new(cx.clone())?;
    let strings: Object = cx.globals().get("String")?;
    strings.get::<_, Object>("prototype")?.set(
        "localeCompare",
        Function::new(
            cx.clone(),
            |This(a): This<String>, b: String, locale: Opt<Option<String>>, opts: Opt<Object>| {
                Ok::<_, Error>(collator(locale.0.flatten(), opts.0)?.compare(&a, &b) as i32)
            },
        )?,
    )?;
    intl.set(
        "Collator",
        Function::new(
            cx.clone(),
            |ctx: Ctx<'js>, locale: Opt<Option<String>>, opts: Opt<Object>| {
                let col = collator(locale.0.flatten(), opts.0)?;
                let obj = Object::new(ctx.clone())?;
                obj.set(
                    "compare",
                    Function::new(ctx, move |a: String, b: String| col.compare(&a, &b) as i32)?,
                )?;
                Ok::<_, Error>(obj)
            },
        )?
        .with_constructor(true),
    )?;
    intl.set(
        "NumberFormat",
        Function::new(
            cx.clone(),
            |ctx: Ctx<'js>, _locale: Opt<Option<String>>, opts: Opt<Object>| {
                let digits = |key: &str, default: usize| {
                    opts.0
                        .as_ref()
                        .and_then(|o| o.get::<_, usize>(key).ok())
                        .unwrap_or(default)
                        .min(20)
                };
                let min = digits("minimumFractionDigits", 0);
                let max = digits("maximumFractionDigits", 3).max(min);
                let grouping = opts
                    .0
                    .and_then(|o| o.get::<_, bool>("useGrouping").ok())
                    .unwrap_or(true);
                let obj = Object::new(ctx.clone())?;
                obj.set(
                    "format",
                    Function::new(ctx, move |value: f64| decimal(value, max, min, grouping))?,
                )?;
                Ok::<_, Error>(obj)
            },
        )?
        .with_constructor(true),
    )?;
    intl.set(
        "DateTimeFormat",
        Function::new(
            cx.clone(),
            |ctx: Ctx<'js>, locale: Opt<Option<String>>, opts: Opt<Object>| {
                let obj = Object::new(ctx.clone())?;
                let chinese = locale.0.flatten().is_some_and(|l| l.starts_with("zh"));
                let utc = opts
                    .0
                    .as_ref()
                    .and_then(|o| o.get::<_, String>("timeZone").ok())
                    .is_some_and(|s| s == "UTC");
                let time = opts
                    .0
                    .as_ref()
                    .is_some_and(|o| o.contains_key("hour").unwrap_or(false));
                obj.set(
                    "format",
                    Function::new(ctx, move |date: Opt<Value<'js>>| {
                        let millis = match date.0 {
                            None => chrono::Utc::now().timestamp_millis(),
                            Some(v) if v.is_number() => v.as_number().ok_or(Error::Unknown)? as i64,
                            Some(v) => v
                                .as_object()
                                .ok_or(Error::Unknown)?
                                .get::<_, Function>("getTime")?
                                .call::<_, f64>((This(v),))?
                                as i64,
                        };
                        let date = chrono::DateTime::from_timestamp_millis(millis)
                            .ok_or(Error::Unknown)?;
                        let pattern = if time {
                            "%H:%M:%S"
                        } else if chinese {
                            "%Y/%-m/%-d"
                        } else {
                            "%-m/%-d/%Y"
                        };
                        Ok::<_, Error>(if utc {
                            date.format(pattern).to_string()
                        } else {
                            date.with_timezone(&chrono::Local)
                                .format(pattern)
                                .to_string()
                        })
                    })?,
                )?;
                Ok::<_, Error>(obj)
            },
        )?
        .with_constructor(true),
    )?;
    cx.globals().set("Intl", intl)
}
