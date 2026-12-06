use gpui_kit::{
    AppContext as _, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window,
    WindowOptions, div, px,
};
use irori_core::{GameId, Runner};

use super::{
    NewsBlock, html_to_markdown, prepare_html_news, prepare_markdown, rich_text, web_links_only,
};

#[test]
fn keeps_web_links_and_tags_and_empties_the_rest() {
    for kept in [
        "[site](https://example.org/a)",
        "<a href=\"http://example.org\">x</a>",
        "<p>text</p><br/>",
        "[ref]: https://example.org",
    ] {
        assert_eq!(web_links_only(kept), kept);
    }
    for (bad, secret) in [
        ("[x](file:///etc/passwd)", "passwd"),
        ("<a href=\"\\\\host\\share\\x.exe\">x</a>", "share"),
        ("<a href='smb://host/x'>x</a>", "smb"),
        ("[ref]: steam://run/1", "steam"),
        ("<ms-msdt:/id>", "msdt"),
    ] {
        assert!(!web_links_only(bad).contains(secret), "{bad}");
    }
}

#[test]
fn converts_steam_style_html_with_images_and_code() {
    let html = r#"
            <h2 class="bb_tag">About This Game</h2>
            <p class="bb_paragraph"><span class="bb_img_ctn"><img class="bb_img" src="https://cdn.example.com/banner1.png" alt="Banner 1" /></span><br>Explore the world with <code>WASD</code>.</p>
            <ul class="bb_ul">
                <li><p class="bb_paragraph"><strong> Fast combat </strong> and <em>deep lore</em></p></li>
                <li><img src="https://cdn.example.com/icon.png" alt="Icon" /> Co-op mode</li>
            </ul>
        "#;
    let md = prepare_markdown(html);
    assert!(md.contains("## About This Game"), "{md}");
    assert!(
        md.contains("![Banner 1](https://cdn.example.com/banner1.png)"),
        "{md}"
    );
    assert!(md.contains("`WASD`"), "{md}");
    assert!(md.contains("- **Fast combat** and *deep lore*"), "{md}");
    assert!(
        md.contains("- ![Icon](https://cdn.example.com/icon.png) Co-op mode"),
        "{md}"
    );
    assert!(!md.contains("<p"), "{md}");
    assert!(!md.contains("<span"), "{md}");
    assert!(!md.contains("<img"), "{md}");
}

#[test]
fn converts_links_linked_images_tables_and_code_blocks() {
    let html = r#"
            <p><a href="https://example.com/home"><img src="https://example.com/logo.png" alt="Logo" /></a></p>
            <p>See <a href='https://example.com/docs?a=1&amp;b=2'>the docs</a> and <a href="&#102;ile:///etc/passwd">blocked</a>.</p>
            <pre><code>fn main() {
    println!("hi");
}</code></pre>
            <table>
                <thead><tr><th>Mode</th><th>Notes</th></tr></thead>
                <tbody><tr><td>Solo</td><td>Uses <code>--solo</code> | fast</td></tr></tbody>
            </table>
        "#;
    let md = prepare_markdown(html);
    assert!(
        md.contains("[![Logo](https://example.com/logo.png)](https://example.com/home)"),
        "{md}"
    );
    assert!(
        md.contains("[the docs](https://example.com/docs?a=1&b=2)"),
        "{md}"
    );
    assert!(!md.contains("passwd"), "{md}");
    assert!(md.contains("blocked"), "{md}");
    assert!(
        md.contains("```\nfn main() {\n    println!(\"hi\");\n}\n```"),
        "{md}"
    );
    assert!(md.contains("| Mode | Notes |"), "{md}");
    assert!(md.contains("| --- | --- |"), "{md}");
    assert!(md.contains("| Solo | Uses `--solo` \\| fast |"), "{md}");
}

#[test]
fn handles_malformed_html_entities_quotes_and_scripts() {
    let html = r#"<!-- comment --><script>alert("x")</script><style>.a{}</style>
            <P>Escaped &lt;div&gt; and 1 &lt; 2 &amp; &#39;ok&#39; &#x21;</P>
            <p><img alt="a > b [1]" src="https://example.com/a (1).png"><b>unclosed bold"#;
    let md = html_to_markdown(html);
    assert!(!md.contains("alert"), "{md}");
    assert!(!md.contains("comment"), "{md}");
    assert!(md.contains(r"\<div>"), "{md}");
    assert!(md.contains("1 < 2 & 'ok' !"), "{md}");
    assert!(
        md.contains("![a > b \\[1\\]](https://example.com/a%20%281%29.png)"),
        "{md}"
    );
    assert!(md.contains("**unclosed bold**"), "{md}");
}

#[test]
fn leaves_plain_markdown_and_empty_text_intact() {
    assert_eq!(prepare_markdown(""), "");
    let md = "# Title\n\nUse `<code>` for spans and [link](https://example.org).";
    assert_eq!(prepare_markdown(md), md);
}

#[test]
fn inline_code_with_backticks_uses_longer_fence() {
    let md = html_to_markdown("<p>Run <code>`cmd`</code> now</p>");
    assert_eq!(md, "Run `` `cmd` `` now");
}

struct RichTextHost {
    game_id: GameId,
    text: String,
}

impl Render for RichTextHost {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(640.))
            .child(rich_text("game-description", &self.game_id, &self.text))
    }
}

#[test]
fn handles_utf8_in_skipped_containers_and_unclosed_code() {
    let html =
        "<script>const x = '</日本語>';</script><p>First <code>unclosed</p><p>Second 日本語</p>";
    let md = html_to_markdown(html);
    assert_eq!(md, "First `unclosed`\n\nSecond 日本語");
}

#[gpui_kit::test]
fn multi_paragraph_html_inline_flows_and_rapid_switches_do_not_panic(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    // Two sibling HTML paragraphs with inline images and text where the
    // second paragraph has more inline flow items than the first. Before
    // converting HTML to Markdown, gpui-base 0.8.0's TextView::html gave
    // both paragraphs ElementId("p") and panicked in inline_flow.rs.
    let steam_html = r#"
            <p><a href="https://example.com"><img src="https://example.com/1.png" /></a> first <a href="https://example.com"><img src="https://example.com/2.png" /></a></p>
            <p><a href="https://example.com"><img src="https://example.com/3.png" /></a> one <a href="https://example.com"><img src="https://example.com/4.png" /></a> two <a href="https://example.com"><img src="https://example.com/5.png" /></a> three</p>
            <ul>
                <li><img src="https://example.com/i1.png" /> item one with <code>alpha</code></li>
                <li><img src="https://example.com/i2.png" /> item two <img src="https://example.com/i3.png" /> with <code>beta</code> and <code>gamma</code></li>
            </ul>
            <table>
                <tr><th>A</th><th>B</th></tr>
                <tr><td><img src="https://example.com/t1.png" /> cell 1</td><td><code>x</code> <img src="https://example.com/t2.png" /> cell 2</td></tr>
            </table>
        "#;
    let gog_html = r#"
            <h2><img src="https://example.com/h.png" /> Patch Notes</h2>
            <p>Fixed <code>crash</code> when switching games.</p>
            <p>Added <span class="bb_img_ctn"><img src="https://example.com/a.png" /></span> and <span class="bb_img_ctn"><img src="https://example.com/b.png" /></span> support.</p>
        "#;

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| RichTextHost {
                game_id: GameId::new(Runner::Steam, "1091500"),
                text: steam_html.to_string(),
            })
        })
        .expect("open window")
    });
    cx.run_until_parked();
    cx.refresh().expect("draw steam html");

    // Rapidly switch games and redraw multiple times.
    for (runner, app, html) in [
        (Runner::Gog, "1207658924", gog_html),
        (Runner::Steam, "1091500", steam_html),
        (Runner::Gog, "1441974651", gog_html),
    ] {
        cx.update_window(handle, |_, _, cx| {
            view.update(cx, |host, cx| {
                host.game_id = GameId::new(runner, app);
                host.text = html.to_string();
                cx.notify();
            });
        })
        .expect("switch game");
        cx.run_until_parked();
        cx.refresh().expect("draw after switch");
    }
}

#[gpui_kit::test]
fn unclosed_backtick_and_split_entity_html_do_not_panic(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let unclosed_backtick = "Don`t miss this!\n<p><a href=\"https://example.com\"><img src=\"https://example.com/1.png\" /></a> first <a href=\"https://example.com\"><img src=\"https://example.com/2.png\" /></a></p>\n<p><a href=\"https://example.com\"><img src=\"https://example.com/3.png\" /></a> one <a href=\"https://example.com\"><img src=\"https://example.com/4.png\" /></a> two <a href=\"https://example.com\"><img src=\"https://example.com/5.png\" /></a> three</p>";
    let split_entity = "<p>&lt;<span>p></span>&lt;<span>a href=\"https://example.com\"></span>&lt;<span>img src=\"https://example.com/1.png\" /></span>&lt;<span>/a></span> first &lt;<span>a href=\"https://example.com\"></span>&lt;<span>img src=\"https://example.com/2.png\" /></span>&lt;<span>/a></span>&lt;<span>/p></span></p>\n<p>&lt;<span>p></span>&lt;<span>a href=\"https://example.com\"></span>&lt;<span>img src=\"https://example.com/3.png\" /></span>&lt;<span>/a></span> one &lt;<span>a href=\"https://example.com\"></span>&lt;<span>img src=\"https://example.com/4.png\" /></span>&lt;<span>/a></span> two &lt;<span>a href=\"https://example.com\"></span>&lt;<span>img src=\"https://example.com/5.png\" /></span>&lt;<span>/a></span> three&lt;<span>/p></span></p>";

    let escaped = prepare_markdown(split_entity);
    assert!(
        escaped.starts_with(r"\<p>"),
        "expected escaped tag: {escaped}"
    );
    assert!(
        !escaped.contains("\n<p>"),
        "unexpected unescaped block tag: {escaped}"
    );

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| RichTextHost {
                game_id: GameId::new(Runner::Steam, "999001"),
                text: unclosed_backtick.to_string(),
            })
        })
        .expect("open window")
    });
    cx.run_until_parked();
    cx.refresh().expect("draw unclosed backtick html");

    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |host, cx| {
            host.game_id = GameId::new(Runner::Steam, "999002");
            host.text = split_entity.to_string();
            cx.notify();
        });
    })
    .expect("switch to split entity html");
    cx.run_until_parked();
    cx.refresh().expect("draw split entity html");
}

#[test]
fn mixed_markdown_with_br_preserves_structure_and_neutralizes_raw_html() {
    let md_with_br = "## v1.2.0\n\n- Fixed crash<br>on startup\n- Added `<code>` support\n- Visit <https://example.org>\n\n```html\n<p>kept in fence</p>\n```\n\n<custom-widget>hello</custom-widget>\n\n## v1.1.0\n\nInitial release.";
    let out = prepare_markdown(md_with_br);
    assert!(out.contains("## v1.2.0\n\n"), "lost heading break: {out:?}");
    assert!(
        out.contains("- Fixed crash  \non startup"),
        "expected hard line break: {out:?}"
    );
    assert!(
        out.contains("- Added `<code>` support"),
        "lost code span: {out:?}"
    );
    assert!(
        out.contains("<https://example.org>"),
        "lost web autolink: {out:?}"
    );
    assert!(
        out.contains("```html\n<p>kept in fence</p>\n```"),
        "modified fenced code block: {out:?}"
    );
    assert!(
        out.contains(r"\<custom-widget>hello\</custom-widget>"),
        "raw HTML tag not neutralized: {out:?}"
    );
    assert!(
        out.contains("\n\n## v1.1.0\n\n"),
        "lost second heading: {out:?}"
    );
}

#[test]
fn malformed_quotes_nested_tables_list_paragraphs_and_inline_breaks() {
    // Unquoted apostrophe and unclosed double quote in attributes do not swallow body text.
    let unquoted = "<p title=it's>Hello world</p><p>Don't lose this!</p>";
    assert_eq!(
        html_to_markdown(unquoted),
        "Hello world\n\nDon't lose this!"
    );

    let unclosed_quote = "<p title=\"unclosed>Keep me</p>";
    assert_eq!(html_to_markdown(unclosed_quote), "Keep me");

    // Nested table inside a table cell does not destroy the outer table.
    let nested_table = "<table><tr><th>A</th><th>B</th></tr><tr><td>outer <table><tr><td>inner</td></tr></table> after</td><td>col2</td></tr></table>";
    let md_table = html_to_markdown(nested_table);
    assert!(md_table.contains("| A | B |"), "{md_table}");
    assert!(
        md_table.contains("| outer inner after | col2 |"),
        "{md_table}"
    );

    // Continuation paragraphs stay indented inside their list item.
    let list_paras = "<ul><li><p>First para</p><p>Second para</p></li><li>Next item</li></ul>";
    assert_eq!(
        html_to_markdown(list_paras),
        "- First para\n\n  Second para\n- Next item"
    );

    // Double <br> inside <strong> emits a valid single hard line break instead of breaking bold.
    let bold_br = "<p><strong>Line 1<br><br>Line 2</strong></p>";
    let md_bold = html_to_markdown(bold_br);
    assert_eq!(md_bold, "**Line 1  \nLine 2**");

    // Double <br> inside <blockquote> keeps blockquote prefixes clean.
    let quote_br = "<blockquote>Line 1<br><br>Line 2</blockquote>";
    assert_eq!(html_to_markdown(quote_br), "> Line 1\n\n> Line 2");

    // Alt text escapes tag-like `<p>` and URLs encode whitespace/angle brackets.
    let img = "<p><img alt=\"<p>banner</p>\" src=\"https://example.com/a\tb.png\" /></p>";
    assert_eq!(
        html_to_markdown(img),
        "![\\<p>banner\\</p>](https://example.com/a%09b.png)"
    );
}

#[test]
fn prepare_html_news_splits_images_youtube_and_videos_without_empty_bullets() {
    let html = r#"
            <p>Opening paragraph with [bracketed] text left untouched.</p>
            <img src="https://cdn.example.com/hero.jpg?w=750" />
            <ul class="splide__list">
                <li><figure><img src="https://cdn.example.com/shot1.jpg?w=750"></figure></li>
                <li><figure><a href="https://example.com/full"><img src="https://cdn.example.com/shot2.png"></a></figure></li>
                <li><figure><img src="https://cdn.example.com/shot1.jpg?w=1600"></figure></li>
            </ul>
            <iframe src="https://www.youtube.com/embed/EkE3tqJoPKs"></iframe>
            <video src="https://video.example.com/clip.mp4" poster="https://cdn.example.com/poster.png">Fallback ignored</video>
            <p>Closing paragraph.</p>
        "#;

    let blocks = prepare_html_news(html, Some("https://cdn.example.com/hero.jpg?w=1200"));
    assert_eq!(
        blocks,
        vec![
            NewsBlock::Markdown("Opening paragraph with [bracketed] text left untouched.".into()),
            NewsBlock::Image {
                url: "https://cdn.example.com/shot1.jpg?w=750".into(),
                link_url: None,
            },
            NewsBlock::Image {
                url: "https://cdn.example.com/shot2.png".into(),
                link_url: Some("https://example.com/full".into()),
            },
            NewsBlock::YouTube {
                video_id: "EkE3tqJoPKs".into(),
                watch_url: "https://www.youtube.com/watch?v=EkE3tqJoPKs".into(),
                thumbnail_url: "https://i.ytimg.com/vi/EkE3tqJoPKs/maxresdefault.jpg".into(),
                fallback_thumbnail_url: "https://i.ytimg.com/vi/EkE3tqJoPKs/hqdefault.jpg".into(),
            },
            NewsBlock::Video {
                stream_url: "https://video.example.com/clip.mp4".into(),
                poster_url: Some("https://cdn.example.com/poster.png".into()),
            },
            NewsBlock::Markdown("Closing paragraph.".into()),
        ]
    );
}

#[test]
fn prepare_html_news_promotes_linked_youtube_thumbnail_and_handles_plain_text() {
    let html = r#"<p><a href="https://www.youtube.com/watch?v=zCY0C8tTddM"><img src="https://i.ytimg.com/vi/zCY0C8tTddM/hqdefault.jpg"></a></p>"#;
    let blocks = prepare_html_news(html, None);
    assert_eq!(blocks.len(), 1);
    assert!(matches!(
        &blocks[0],
        NewsBlock::YouTube { video_id, .. } if video_id == "zCY0C8tTddM"
    ));

    let plain = prepare_html_news("Plain RSS summary without HTML tags.", None);
    assert_eq!(
        plain,
        vec![NewsBlock::Markdown(
            "Plain RSS summary without HTML tags.".into()
        )]
    );
}

#[test]
fn avif_and_unsupported_images_are_omitted_while_supported_rasters_remain() {
    // HTML -> Markdown drops `.avif` and `format=avif` images while keeping supported formats.
    let html = concat!(
        r#"<p>Before <img src="https://cdn.example.com/hero.avif" alt="hero" /></p>"#,
        r#"<p><img src="https://cdn.example.com/img?id=42&format=avif" alt="q" /></p>"#,
        r#"<p><img src="https://cdn.example.com/shot.webp" alt="shot" /></p>"#,
        r#"<p><img src="https://cdn.example.com/icon.png" alt="icon" /></p>"#,
    );
    let md = prepare_markdown(html);
    assert!(
        !md.contains(".avif"),
        "avif image leaked into markdown: {md}"
    );
    assert!(
        !md.contains("format=avif"),
        "query avif image leaked into markdown: {md}"
    );
    assert!(
        md.contains("![shot](https://cdn.example.com/shot.webp)"),
        "{md}"
    );
    assert!(
        md.contains("![icon](https://cdn.example.com/icon.png)"),
        "{md}"
    );

    // Raw Markdown strips `.avif` and `.svg` outside code spans while keeping png/jpg/webp/gif.
    let raw_md = concat!(
        "Intro ![bad](https://cdn.example.com/pic.avif) ",
        "![ok](https://cdn.example.com/pic.jpg) ",
        "`![code](https://cdn.example.com/kept.avif)` ",
        "![svg](https://cdn.example.com/logo.svg) ",
        "![anim](https://cdn.example.com/clip.gif)",
    );
    let prepared = prepare_markdown(raw_md);
    assert!(!prepared.contains("pic.avif"), "{prepared}");
    assert!(!prepared.contains("logo.svg"), "{prepared}");
    assert!(
        prepared.contains("![ok](https://cdn.example.com/pic.jpg)"),
        "{prepared}"
    );
    assert!(
        prepared.contains("![anim](https://cdn.example.com/clip.gif)"),
        "{prepared}"
    );
    assert!(
        prepared.contains("`![code](https://cdn.example.com/kept.avif)`"),
        "{prepared}"
    );

    // HTML news blocks also omit `.avif` images and `.avif` video posters.
    let news_html = concat!(
        r#"<p>News body</p>"#,
        r#"<img src="https://cdn.example.com/banner.avif" />"#,
        r#"<img src="https://cdn.example.com/banner.jpg" />"#,
        r#"<video src="https://cdn.example.com/v.mp4" poster="https://cdn.example.com/p.avif"></video>"#,
    );
    let blocks = prepare_html_news(news_html, None);
    assert_eq!(
        blocks,
        vec![
            NewsBlock::Markdown("News body".into()),
            NewsBlock::Image {
                url: "https://cdn.example.com/banner.jpg".into(),
                link_url: None,
            },
            NewsBlock::Video {
                stream_url: "https://cdn.example.com/v.mp4".into(),
                poster_url: None,
            },
        ]
    );
}
