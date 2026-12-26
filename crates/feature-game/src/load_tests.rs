use super::*;

#[test]
fn language_names() {
    crate::i18n::register();
    assert_eq!(language_name("de-DE"), "German (de-DE)");
    assert_eq!(language_name("english"), "English");
    assert_eq!(language_name("xx"), "xx");
}

#[test]
fn preferred() {
    let langs: Vec<String> = ["de-DE", "en-US", "fr-FR"].map(String::from).to_vec();
    assert_eq!(
        preferred_language(&langs, Some("FR-fr"), "de").as_deref(),
        Some("fr-FR")
    );
    assert_eq!(
        preferred_language(&langs, None, "de").as_deref(),
        Some("de-DE")
    );
    assert_eq!(
        preferred_language(&langs, None, "ja").as_deref(),
        Some("en-US")
    );
    assert_eq!(preferred_language(&[], None, "ja"), None);
}

#[test]
fn days() {
    crate::i18n::register();
    // Dates come from `irori_ui::dates`, in its catalogs.
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    let now = 1_700_000_000;
    let iso = |t: i64| {
        time::OffsetDateTime::from_unix_timestamp(t)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    assert_eq!(format_day(&iso(now - 60), now), "Today");
    assert_eq!(format_day(&iso(now - 86_400 - 5), now), "Yesterday");
    assert_eq!(format_day(&iso(now - 3 * 86_400), now), "3 days ago");
    assert_eq!(format_day("2020-01-02T00:00:00Z", now), "Jan 2, 2020");
}

#[test]
fn html_detection() {
    assert!(looks_like_html("<p>Hi</p>"));
    assert!(looks_like_html("Text<br/>more"));
    assert!(looks_like_html("Intro <p class=\"bb_paragraph\">body</p>"));
    assert!(looks_like_html(
        "Banner <span class=\"bb_img_ctn\"><img src=\"https://example.com/a.png\"/></span>"
    ));
    assert!(looks_like_html("Uppercase <H2>Title</H2>"));
    assert!(!looks_like_html("# Title\n\n- item"));
    assert!(!looks_like_html("Visit <https://example.org> for details."));
    assert!(!looks_like_html(
        "Use `<code>` or `<img src=\"x\">` in docs."
    ));
    assert!(!looks_like_html("```html\n<p>example</p>\n```"));
    assert!(!looks_like_html("## v1.2\n\n- Fixed crash<br>on startup"));
    assert!(looks_like_html("Don`t miss <p>this update</p>"));
    assert!(looks_like_html(
        "Don`t miss\n\n<p>this update</p>\n\nAlso `code`"
    ));
    assert!(!looks_like_html("1 < 2 and 3 > 1"));
}
