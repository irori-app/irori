use super::*;

#[test]
fn old_profiles_keep_order_and_custom_orders_round_trip() {
    let mut settings: VkBasaltSettings =
        serde_json::from_str(r#"{"cas":65,"enabled":true}"#).unwrap();
    assert_eq!(
        settings.ordered_builtins(),
        [("smaa", 0), ("fxaa", 0), ("cas", 65), ("dls", 0)]
    );
    assert!(
        serde_json::to_value(&settings)
            .unwrap()
            .get("builtinOrder")
            .is_none()
    );
    settings.builtin_order = vec!["cas".into(), "bad".into(), "cas".into(), "fxaa".into()];
    let restored: VkBasaltSettings =
        serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
    assert_eq!(
        restored.ordered_builtins(),
        [("cas", 65), ("fxaa", 0), ("smaa", 0), ("dls", 0)]
    );
}
