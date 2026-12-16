use super::*;

#[test]
fn converts_steam_bbcode_and_extracts_banner() {
    let raw = "[img]{STEAM_CLAN_IMAGE}/1234/banner.jpg[/img]\n\
        [h1]Patch 8[/h1]\n\
        [b]Fixes[/b] in [i]Act 3[/i]:\n\
        [list][*]Fixed [code]Champion Challenge[/code][/*][*]Improved [url=https://larian.com]Cross-Play[/url][/*][/list]\n\
        [previewyoutube=dQw4w9WgXcQ;full][/previewyoutube]";
    let prep = prepare_steam_news(raw);
    assert_eq!(
        prep.first_image_url(),
        Some("https://clan.fastly.steamstatic.com/images/1234/banner.jpg")
    );
    assert!(matches!(
        prep.blocks.first(),
        Some(NewsBlock::Image { url, link_url: None })
            if url == "https://clan.fastly.steamstatic.com/images/1234/banner.jpg"
    ));
    assert!(prep.markdown.contains("## Patch 8"));
    assert!(prep.markdown.contains("**Fixes**"));
    assert!(prep.markdown.contains("*Act 3*"));
    assert!(prep.markdown.contains("- Fixed `Champion Challenge`"));
    assert!(prep.markdown.contains("[Cross-Play](https://larian.com)"));
    assert!(prep.blocks.contains(&NewsBlock::YouTube {
        video_id: "dQw4w9WgXcQ".into(),
        watch_url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        thumbnail_url: "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg".into(),
        fallback_thumbnail_url: "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into(),
    }));
    assert!(!prep.excerpt.is_empty());
}

#[test]
fn cleans_crimson_desert_patch_notes_brackets_alignment_and_report_issue() {
    let raw = r#"[p]Fellow Greymanes,
Here are the fixes and improvements that have been added this patch.[/p][p] [/p][p][b]Update[/b][/p][p]Steam (PC): Patch available now
Steam (Mac): Patch available now[/p][p] [/p][p][b]Known Issues[/b][/p][list][*][p]For known issues, please check the notice below:[/p][list][*][p][url="https://crimsondesert.pearlabyss.com/News/Notice/Detail?_boardNo=68"]\[Crimson Desert Known Issues][/url][/p][/*][/list][/*][/list][hr][/hr][p align="center"]
 [url="https://pearlabyss.info/crimsondesertreport"]Report an Issue[/url]
[/p][p]We are truly rooting for the journey that awaits you in Pywel.
Thank you![/p][p] [/p]"#;

    let prep = prepare_steam_news(raw);
    assert!(!prep.markdown.contains("[p align"));
    assert!(!prep.markdown.contains("[["));
    assert!(!prep.markdown.contains("Report an Issue"));
    assert!(prep.markdown.contains(
        "  - [Crimson Desert Known Issues](https://crimsondesert.pearlabyss.com/News/Notice/Detail?_boardNo=68)"
    ));
    assert!(
        prep.markdown
            .contains("Steam (PC): Patch available now  \nSteam (Mac): Patch available now")
    );
    assert!(
        prep.markdown
            .contains("We are truly rooting for the journey")
    );
}

#[test]
fn preserves_report_an_issue_inside_regular_changelog_sentences() {
    let raw =
        "[list][*]Fixed a crash when trying to report an issue from the pause menu.[/*][/list]";
    let prep = prepare_steam_news(raw);
    assert!(
        prep.markdown
            .contains("Fixed a crash when trying to report an issue from the pause menu.")
    );
}

#[test]
fn handles_external_publisher_images_with_extra_attrs_and_gifs() {
    let raw = r#"[p align="center"][img src="https://s1.pearlcdn.com/cd/brand/board/2026/11/18/8e4326907e020261118092942304.png" style="margin: 0px; max-width: 100%;"][/img]

We are happy to announce!

[img src="{STEAM_CLAN_IMAGE}/42496108/6766201be0066339a7dc5aaa30abbbdeb7e194d8.gif"][/img]
[url="https://example.com/promo"][img]{STEAM_CLAN_IMAGE}/45647232/e020ad9e47ce0b1063523b52f449a6909d8581fb.jpg[/img][/url]"#;

    let prep = prepare_steam_news(raw);
    assert!(!prep.markdown.contains("[p align"));
    assert!(!prep.markdown.contains("style="));
    let imgs: Vec<&NewsBlock> = prep
        .blocks
        .iter()
        .filter(|b| matches!(b, NewsBlock::Image { .. }))
        .collect();
    assert_eq!(imgs.len(), 3);
    assert_eq!(
        imgs[0],
        &NewsBlock::Image {
            url:
                "https://s1.pearlcdn.com/cd/brand/board/2026/11/18/8e4326907e020261118092942304.png"
                    .into(),
            link_url: None,
        }
    );
    assert_eq!(
        imgs[1],
        &NewsBlock::Image {
            url: "https://clan.fastly.steamstatic.com/images/42496108/6766201be0066339a7dc5aaa30abbbdeb7e194d8.gif"
                .into(),
            link_url: None,
        }
    );
    assert_eq!(
        imgs[2],
        &NewsBlock::Image {
            url: "https://clan.fastly.steamstatic.com/images/45647232/e020ad9e47ce0b1063523b52f449a6909d8581fb.jpg"
                .into(),
            link_url: Some("https://example.com/promo".into()),
        }
    );
}

#[test]
fn rejects_non_web_image_schemes_and_caps_inline_images() {
    let raw = "[img]file:///etc/passwd.png[/img][img]javascript:alert(1)[/img]Hello";
    let prep = prepare_steam_news(raw);
    assert!(prep.first_image_url().is_none());
    assert_eq!(prep.markdown, "Hello");

    let many: String = (0..(MAX_INLINE_IMAGES + 3))
        .map(|i| format!("[img]https://cdn.example.com/shot{i}.jpg[/img]\n"))
        .collect();
    let prep_many = prepare_steam_news(&many);
    let inline_count = prep_many
        .blocks
        .iter()
        .filter(|b| matches!(b, NewsBlock::Image { .. }))
        .count();
    assert_eq!(inline_count, MAX_INLINE_IMAGES);
    assert!(
        prep_many
            .markdown
            .contains("[Image](https://cdn.example.com/shot20.jpg)")
    );
}

#[test]
fn converts_quoted_youtube_anchored_headings_videos_dynamiclinks_and_block_bold() {
    let raw = r#"[previewyoutube="Uqe7hMyuiVs;full"][/previewyoutube]
[b][list]
[*][url=#NEW]NEW[/url]
[*][url=https://store.steampowered.com/app/3241660/REPO/][here][/url]
[/list][/b]
[h2=NEW]NEW[/h2]
[h4]Subheading[/h4]
[expand]Extra details[/expand]
[dynamiclink href="https://store.steampowered.com/app/1293160/The_Medium/"][/dynamiclink]
[video webm="https://clan.fastly.steamstatic.com/images/1/clip.webm" mp4="https://clan.fastly.steamstatic.com/images/1/clip.mp4" poster="https://clan.fastly.steamstatic.com/images/1/poster.jpg"][/video]"#;

    let prep = prepare_steam_news(raw);
    assert!(prep.blocks.contains(&NewsBlock::YouTube {
        video_id: "Uqe7hMyuiVs".into(),
        watch_url: "https://www.youtube.com/watch?v=Uqe7hMyuiVs".into(),
        thumbnail_url: "https://i.ytimg.com/vi/Uqe7hMyuiVs/maxresdefault.jpg".into(),
        fallback_thumbnail_url: "https://i.ytimg.com/vi/Uqe7hMyuiVs/hqdefault.jpg".into(),
    }));
    assert!(!prep.markdown.contains("[previewyoutube"));
    assert!(!prep.markdown.contains("[h2="));
    assert!(!prep.markdown.contains("[expand"));
    assert!(!prep.markdown.contains("[video"));
    assert!(!prep.markdown.contains("**\n"));
    assert!(prep.markdown.contains("### NEW"));
    assert!(prep.markdown.contains("##### Subheading"));
    assert!(prep.markdown.contains("Extra details"));
    assert!(
        prep.markdown
            .contains("[here](https://store.steampowered.com/app/3241660/REPO/)")
    );
    assert!(
        prep.markdown
            .contains("<https://store.steampowered.com/app/1293160/The_Medium/>")
    );
    assert!(prep.blocks.contains(&NewsBlock::Video {
        stream_url: "https://clan.fastly.steamstatic.com/images/1/clip.mp4".into(),
        poster_url: Some("https://clan.fastly.steamstatic.com/images/1/poster.jpg".into()),
    }));
}

#[test]
fn unescapes_backslash_prefixed_bbcode_tags_without_touching_prose_labels() {
    let raw = r#"[p]\[h4][i]Wield psychic powers.[/i]\[/h4][/p][p]\[AMD] Fixed driver crash.[/p]"#;
    let prep = prepare_steam_news(raw);
    assert!(!prep.markdown.contains("[h4]"));
    assert!(!prep.markdown.contains("[/h4]"));
    assert!(prep.markdown.contains("##### *Wield psychic powers.*"));
    assert!(prep.markdown.contains(r"\[AMD] Fixed driver crash."));
}

#[test]
fn normalizes_paragraph_wrapped_list_items_into_compact_bullets() {
    let single_line = "[p]Patch notes:[/p][list][*][p]Fixed Act 3 crash.[/p][/*]\
        [*][p]Improved [u]frame pacing[/u].[/p][/*][/list][p]Have fun![/p]";
    let prep = prepare_steam_news(single_line);
    assert_eq!(
        prep.markdown,
        "Patch notes:\n\n- Fixed Act 3 crash.\n- Improved frame pacing.\n\nHave fun!"
    );

    let multi_line =
        "[h2]Fixes[/h2]\n[list]\n[*]\n[p]First fix[/p]\n[*][p]Second fix[/p]\n[*][p][/p]\n[/list]";
    let prep_multi = prepare_steam_news(multi_line);
    assert_eq!(
        prep_multi.markdown,
        "### Fixes\n\n- First fix\n- Second fix"
    );
}

#[test]
fn handles_multibyte_utf8_text_in_paragraphs_lists_and_attrs() {
    let raw = "— Opening em-dash [p]• Bullet with emoji 🎮 and CJK 日本語[/p]\
        [list][*]élan & naïve[/*][*][unclosed bracket → trailing text[/*][/list]\
        [img … src=\"https://example.com/banner.png\"][/img]";
    let prep = prepare_steam_news(raw);
    assert!(prep.markdown.contains("— Opening em-dash"));
    assert!(
        prep.markdown
            .contains("• Bullet with emoji 🎮 and CJK 日本語")
    );
    assert!(prep.markdown.contains("- élan & naïve"));
    assert!(prep.markdown.contains("[unclosed bracket → trailing text"));
    assert_eq!(
        prep.first_image_url(),
        Some("https://example.com/banner.png")
    );
}

#[test]
fn crafted_sentinel_code_blocks_do_not_explode_exponentially() {
    let mut raw = String::new();
    for i in 0..30 {
        let next = i + 1;
        raw.push_str(&format!(
            "[code]\u{E000}IRORI_CODE:{next}\u{E001}\u{E000}IRORI_CODE:{next}\u{E001}[/code] "
        ));
    }
    let prep = prepare_steam_news(&raw);
    assert!(prep.markdown.len() < 4096);
    assert!(!prep.markdown.contains('\u{E000}'));
    assert!(!prep.markdown.contains('\u{E001}'));
}

#[test]
fn pathological_unclosed_brackets_complete_in_linear_time() {
    let mut raw = "[".repeat(50_000);
    raw.push(']');
    let start = std::time::Instant::now();
    let prep = prepare_steam_news(&raw);
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
    assert!(!prep.markdown.is_empty());
}

#[test]
fn converts_nexus_bbcode_tags_and_ordered_lists() {
    let raw = "[heading]Install[/heading]\
        Line one[br]Line two[br /]Line three\
        [line]\
        [s]Old step[/s]\
        [list=1][*]First[*]Second[/list]\
        [youtube]dQw4w9WgXcQ[/youtube]\
        [youtube]https://youtu.be/oHg5SJYRHA0[/youtube]";
    let prep = prepare_steam_news(raw);
    assert!(prep.blocks.iter().any(|b| matches!(
        b,
        NewsBlock::Heading { text, .. } if text == "Install"
    )));
    assert!(prep.markdown.contains("Line one"));
    assert!(prep.markdown.contains("Line two"));
    assert!(prep.markdown.contains("~~Old step~~"));
    assert!(prep.markdown.contains("1. First"));
    assert!(prep.markdown.contains("2. Second"));
    let yt_ids: Vec<&str> = prep
        .blocks
        .iter()
        .filter_map(|b| match b {
            NewsBlock::YouTube { video_id, .. } => Some(video_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(yt_ids, vec!["dQw4w9WgXcQ", "oHg5SJYRHA0"]);
}
