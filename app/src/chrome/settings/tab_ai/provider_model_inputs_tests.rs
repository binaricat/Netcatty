use super::*;
use crate::chrome::i18n::Messages;

#[::core::prelude::v1::test]
fn model_context_is_bound_to_the_current_completed_discovery() {
    let mut discovery = ModelDiscoveryState::default();
    discovery.sync_discovery_key("provider-profile".into());
    discovery.models = vec![FetchedModel {
        id: "demo-v1".into(),
        name: Some("Demo".into()),
        context_window: Some(65536),
    }];
    assert_eq!(selected_context(&discovery, "demo-v1"), None);
    discovery.has_fetched = true;
    assert_eq!(selected_context(&discovery, " demo-v1 "), Some(65536));
    for typed in ["", "demo", "Demo", "DEMO-V1"] {
        assert_eq!(selected_context(&discovery, typed), None);
    }
    discovery.sync_discovery_key("tls-changed".into());
    assert_eq!(selected_context(&discovery, "demo-v1"), None);
}

#[::core::prelude::v1::test]
fn localized_provider_labels_keep_wire_values_and_translate_counts() {
    for locale in ["en", "zh-CN", "zh-TW", "ar", "ru", "es"] {
        let m = Messages::for_locale(locale);
        let options = reasoning_options(m);
        assert_eq!(
            options.map(|o| o.0),
            ["", "low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(options[0].1, m.text("ai.providers.advancedParams.default"));
        for key in [
            "ai.providers.skipTLSVerify",
            "ai.providers.searchModel",
            "ai.providers.loadingModels",
            "ai.providers.noMatchingModels",
            "ai.providers.clickToLoadModels",
            "ai.providers.test",
            "ai.providers.test.testing",
            "common.save",
            "ai.providers.advancedParams.reasoningEffort.help",
            "ai.providers.advancedParams.hint",
        ] {
            assert_ne!(m.text(key), key);
        }
        let summary = m.format("ai.providers.showingModels", &[("count", "137")]);
        assert!(summary.contains("137"), "{locale}: {summary}");
    }
    assert_eq!(
        reasoning_options(Messages::for_locale("zh-CN"))[0].1,
        "提供商默认"
    );
}
