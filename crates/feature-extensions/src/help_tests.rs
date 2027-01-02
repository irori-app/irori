use super::*;
#[test]
fn every_offline_topic_has_one_public_fragment_and_a_recovery_path() {
    let book: Value = handbook().unwrap();
    assert_eq!(
        book,
        serde_json::from_str::<Value>(include_str!("../../../assets/docs/handbook.json")).unwrap()
    );
    for (pt, lang) in [(true, "pt-BR"), (false, "en")] {
        assert_eq!(book[lang].as_array().unwrap().len(), ORDER.len());
        for key in ["title", "check", "fix", "more"] {
            assert!(!field(chrome(&book, pt), key).is_empty());
        }
        let mut ids = std::collections::HashSet::new();
        for &topic in ORDER {
            assert!(ids.insert(topic.anchor()));
            let page = topic.find(&book, pt).unwrap();
            for key in ["title", "check", "fix"] {
                assert!(!field(page, key).is_empty());
            }
            assert!(!page["steps"].as_array().unwrap().is_empty());
            let url = topic.url(pt);
            assert!(url.starts_with("https://irori.app/docs/addons/"));
            assert!(url.ends_with(&format!("#{}", topic.anchor())));
            assert!(!url.contains('?'));
        }
    }
}
#[test]
fn untrusted_diagnostic_never_becomes_a_link() {
    assert_eq!(diagnostic("desktop.transitions"), Overlay);
    assert_eq!(diagnostic("desktop.game_page"), Layout);
    assert_eq!(
        diagnostic("PRIVATE?secret=/home/me").url(true),
        "https://irori.app/docs/addons/pt-br/#build"
    );
}
