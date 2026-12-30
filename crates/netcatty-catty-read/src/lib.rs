//! Read-only projections. The caller authorizes the request and supplies its snapshot.
pub mod history_search;
mod notes;
mod snippets;
mod vault;

pub use notes::summary as note_summary;
pub use vault::{host_metadata, read};

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::models::SyncPayload;
    use serde_json::json;

    #[test]
    fn script_list_preserves_empty_scope_and_omits_commands() {
        let payload = SyncPayload {
            snippets: serde_json::from_value(json!([
                {"id":"a","label":"plain","command":"one"},
                {"id":"b","kind":"script","label":"disabled","command":"two","targetGroups":[]},
                {"id":"c","kind":"script","label":"legacy","command":"three"}
            ])).unwrap(),
            ..Default::default()
        };
        let list = read(&payload, "scripts_list", &json!({}));
        let rows = list["scripts"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["targetGroups"], json!([]));
        assert!(rows[1].get("targetGroups").is_none());
        assert!(rows.iter().all(|row| row.get("command").is_none()));
        assert_eq!(read(&payload, "scripts_get", &json!({"scriptId":"a"}))["ok"], false);
        assert_eq!(read(&payload, "scripts_get", &json!({"scriptId":"b"}))["script"]["command"], "two");
    }

    #[test]
    fn host_details_keep_save_preference_without_password() {
        let payload = SyncPayload {
            hosts: serde_json::from_value(json!([{
                "id":"h","label":"test","hostname":"example.invalid","username":"user",
                "password":"synthetic-marker","savePassword":true
            }])).unwrap(),
            ..Default::default()
        };
        let result = read(&payload, "host_get", &json!({"hostId":"h"}));
        assert_eq!(result["host"]["savePassword"], true);
        assert!(!result.to_string().contains("synthetic-marker"));
    }
}
