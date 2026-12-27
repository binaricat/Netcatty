use super::{Host, HostIconColorId, HostIconColorMode, HostIconId, HostIconMode};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// A cosmetic field from a legacy desktop file must not invalidate the host.
/// Run before typed decoding and only on local or legacy records. Convergent
/// sync validates the original field set before applying local defaults.
pub(crate) fn discard_invalid_icon_values(host: &mut Value) {
    fn check<T: DeserializeOwned>(host: &mut Value, key: &str) {
        if let Some(fields) = host.as_object_mut() {
            if fields.get(key).is_some_and(|v| T::deserialize(v).is_err()) {
                fields.remove(key);
            }
        }
    }
    check::<HostIconMode>(host, "iconMode");
    check::<HostIconId>(host, "iconId");
    check::<HostIconColorMode>(host, "iconColorMode");
    check::<HostIconColorId>(host, "iconColor");
    check::<String>(host, "iconColorCustom");
}

impl Host {
    pub fn clear_icon_appearance(&mut self) {
        self.icon_mode = None;
        self.icon_id = None;
        self.icon_color_mode = None;
        self.icon_color = None;
        self.icon_color_custom = None;
    }

    /// Electron domain/hostIcon.ts sanitizeHostIconFields. Only the picker
    /// substitutes a default server icon for an unfinished custom selection.
    pub fn sanitize_icon_appearance(&mut self) {
        let custom = self.icon_mode == Some(HostIconMode::Custom);
        if custom && self.icon_id.is_none() {
            self.clear_icon_appearance();
            return;
        }
        self.icon_color_custom = self.icon_color_custom.take().filter(|value| {
            value.len() == 7
                && value.starts_with('#')
                && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        });
        let manual = match self.icon_color_mode {
            Some(HostIconColorMode::Manual) => true,
            Some(HostIconColorMode::Auto) => false,
            None => self.icon_color.is_some() || self.icon_color_custom.is_some(),
        };
        if !custom {
            self.icon_id = None;
            self.icon_mode = manual.then_some(HostIconMode::Auto);
        }
        self.icon_color_mode = manual.then_some(HostIconColorMode::Manual);
        if !manual {
            self.icon_color = None;
            self.icon_color_custom = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SyncPayload;
    use serde_json::json;

    #[test]
    fn legacy_icon_fields_cannot_drop_a_host_or_its_neighbors() {
        let payload: SyncPayload = serde_json::from_value(json!({"hosts":[
            {"id":"a","label":"A","hostname":"alpha","iconMode":"custom","iconId":"bad",
             "iconColor":"blue","iconColorCustom":"#123456","future":{"id":1}},
            {"id":"b","label":"B","hostname":"beta","iconMode":42,"iconId":"cloud",
             "iconColorMode":"legacy","iconColor":"violet","iconColorCustom":[]},
            {"id":"c","label":"C","hostname":"gamma","iconMode":"custom","iconId":"database",
             "iconColorMode":"auto","iconColor":"violet","iconColorCustom":"#12ABEF"},
            {"id":"d","label":"D","hostname":"delta","iconColor":"bad","iconColorCustom":" #112233"}
        ]}))
        .unwrap();
        let icons = |host: &Host| {
            let mut value = serde_json::to_value(host).unwrap();
            value
                .as_object_mut()
                .unwrap()
                .retain(|k, _| k.starts_with("icon"));
            value
        };
        assert_eq!(payload.hosts.len(), 4);
        assert_eq!(payload.hosts[0].extras["future"]["id"], 1);
        assert_eq!(icons(&payload.hosts[0]), json!({}));
        assert_eq!(
            icons(&payload.hosts[1]),
            json!({"iconMode":"auto","iconColorMode":"manual","iconColor":"violet"})
        );
        assert_eq!(
            icons(&payload.hosts[2]),
            json!({"iconMode":"custom","iconId":"database"})
        );
        assert_eq!(icons(&payload.hosts[3]), json!({}));
    }

    #[test]
    fn local_icon_cleanup_preserves_manual_colors_and_convergent_wire_values() {
        let raw = json!({"hosts":[{"id":"a","label":"A","hostname":"alpha","iconColor":"cyan",
            "iconColorCustom":"#12abEF"}],"convergentSync":{"version":2}});
        let payload: SyncPayload = serde_json::from_value(raw).unwrap();
        let mut host = payload.hosts[0].clone();
        assert_eq!(host.icon_mode, None);
        assert_eq!(host.icon_color_mode, None);
        host.sanitize_icon_appearance();
        assert_eq!(host.icon_mode, Some(HostIconMode::Auto));
        assert_eq!(host.icon_color_mode, Some(HostIconColorMode::Manual));
        assert_eq!(host.icon_color, Some(HostIconColorId::Cyan));
        assert_eq!(host.icon_color_custom.as_deref(), Some("#12abEF"));
        let expected = host.clone();
        host.sanitize_icon_appearance();
        assert_eq!(host, expected);
        host.clear_icon_appearance();
        assert_eq!(host.hostname, "alpha");
        assert!(
            host.icon_mode.is_none()
                && host.icon_color_custom.is_none()
                && host.icon_color.is_none()
        );
    }
}
