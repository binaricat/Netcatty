use super::ElicitationField;
use serde_json::Value;

impl ElicitationField {
    /// Validate the wire value both before enabling the UI and after a channel reply.
    pub fn accepts_answer(&self, value: &Value) -> bool {
        let offered = |v: &Value| self.options.iter().any(|o| o.value == *v);
        if self.field_type == "array" {
            return value.as_array().is_some_and(|xs| {
                self.min_items.is_none_or(|n| xs.len() >= n)
                    && xs.len() <= self.options.len()
                    && self.max_items.is_none_or(|n| xs.len() <= n)
                    && xs
                        .iter()
                        .enumerate()
                        .all(|(i, v)| offered(v) && !xs[..i].contains(v))
            });
        }
        if !self.options.is_empty() && !offered(value) {
            return false;
        }
        match self.field_type.as_str() {
            "string" => value.as_str().is_some_and(|s| {
                let n = s.chars().count();
                matches_format(s, self.format.as_deref())
                    && self.min_length.is_none_or(|min| n >= min)
                    && self.max_length.is_none_or(|max| n <= max)
            }),
            "boolean" => value.is_boolean(),
            "integer" | "number" => value.as_f64().is_some_and(|n| {
                (self.field_type != "integer" || value.is_i64())
                    && self.minimum.is_none_or(|min| n >= min)
                    && self.maximum.is_none_or(|max| n <= max)
            }),
            _ => false,
        }
    }
}

fn matches_format(value: &str, format: Option<&str>) -> bool {
    match format {
        Some("email") => {
            static EMAIL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(r"(?i-u)^[a-z0-9!#$%&'*+/=?^_`{|}~-]+(?:\.[a-z0-9!#$%&'*+/=?^_`{|}~-]+)*@(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$").expect("email pattern")
            });
            EMAIL.is_match(value)
        }
        Some("uri") => url::Url::parse(value).is_ok(),
        Some("date") => {
            value.len() == 10 && chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        }
        Some("date-time") => chrono::DateTime::parse_from_rfc3339(value).is_ok(),
        _ => true,
    }
}
