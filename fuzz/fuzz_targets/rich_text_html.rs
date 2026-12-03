#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = irori_ui::rich_text::html::prepare_markdown(text);
        let _ = irori_ui::rich_text::html::prepare_html_news(text, Some("https://example.com"));
    }
});
