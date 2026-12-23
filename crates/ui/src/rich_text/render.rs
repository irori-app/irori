//! GPUI rendering bridge for sanitized Markdown and inline Markdown images.
//!
//! Pure HTML/BBCode/Markdown preparation lives in [`irori_rich_text`]; this
//! module connects prepared Markdown to GPUI's `TextView::markdown` and a
//! bounded local `ArtStore`-backed [`LruImageCache`].

use std::sync::Arc;

use gpui_kit::base::TextView;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, Global, ImageCache as _, ImageSource, IntoElement,
    Resource, SharedString, SharedUri, Window,
};
use irori_core::GameId;
use irori_rich_text::{is_blocked_image_ext, prepare_markdown_cached};

use crate::art::{Art, LruImageCache, try_art_store};

/// Physical width bucket requested from `ArtStore` for inline Markdown images.
const MARKDOWN_IMAGE_PX: u32 = 960;
/// Bounded LRU capacity for decoded images rendered inside `TextView::markdown`.
const MARKDOWN_IMAGE_CACHE_CAPACITY: usize = 12;

struct MarkdownImageCache(Entity<LruImageCache>);

impl Global for MarkdownImageCache {}

pub(super) fn install_markdown_image_cache(cx: &mut App) {
    let cache = LruImageCache::new(MARKDOWN_IMAGE_CACHE_CAPACITY, cx);
    cx.set_global(MarkdownImageCache(cache));
}

pub(super) fn clear_markdown_image_cache(window: Option<&mut Window>, cx: &mut App) {
    if let Some(cache) = cx.try_global::<MarkdownImageCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(window, cx));
    }
}

/// Resolve a Markdown image URI through resized local `ArtStore` thumbnails
/// and our bounded `MarkdownImageCache`, never delegating remote URLs to GPUI's
/// `HttpClient` or `App::loading_assets`.
fn resolve_markdown_image_source(uri: &SharedUri) -> ImageSource {
    let Some(url) = crate::web_url(uri.as_ref()).filter(|u| !is_blocked_image_ext(u)) else {
        return ImageSource::Custom(Arc::new(|_, _| None));
    };
    ImageSource::Custom(Arc::new(move |window, cx| {
        let store = try_art_store(cx)?;
        let cache = cx.try_global::<MarkdownImageCache>().map(|c| c.0.clone())?;
        let Art::Ready(path) = store.update(cx, |s, cx| s.get(&url, MARKDOWN_IMAGE_PX, false, cx))
        else {
            return None;
        };
        let resource = Resource::Path(path);
        cache.update(cx, |c, cx| c.load(&resource, window, cx))
    }))
}

/// Render store description or changelog text scoped to `game_id`.
pub fn rich_text(kind: &str, game_id: &GameId, text: &str) -> AnyElement {
    rich_text_keyed(format!("{kind}:{}", game_id.key()), text)
}

/// Render Markdown or HTML text scoped to an arbitrary stable `ElementId` key.
pub fn rich_text_keyed(key: impl Into<SharedString>, text: &str) -> AnyElement {
    let id = ElementId::Name(key.into());
    let markdown: SharedString = prepare_markdown_cached(text).into();
    TextView::markdown(id, markdown)
        .image_source(resolve_markdown_image_source)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        Window, WindowOptions, div, px,
    };
    use irori_core::{GameId, Runner};
    use irori_rich_text::prepare_markdown;

    use super::rich_text;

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
}
