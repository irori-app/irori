//! Artwork source and geometry are independent. An omitted override inherits.
use super::*;
use gpui_kit::assets::IconName as I;
use gpui_kit::component::{Icon, Sizable as _};

use crate::host::components::GameCover;

pub(super) fn supports_game_image(source: Source) -> bool {
    matches!(
        source,
        Source::Resume
            | Source::Pin
            | Source::Random
            | Source::Shelf
            | Source::Picture
            | Source::Selection
            | Source::Rediscover
            | Source::Slideshow
            | Source::Extension
    )
}

const SOURCES: [(GameImage, &str, I); 7] = [
    (GameImage::Icon, "addons.studio.game_icon", I::Gamepad2),
    (GameImage::Cover, "library.edit.slot.cover", I::Image),
    (GameImage::Banner, "addons.studio.banner", I::PanelTop),
    (GameImage::Square, "library.edit.slot.square", I::LayoutGrid),
    (GameImage::Logo, "library.edit.slot.logo", I::Images),
    (GameImage::Text, "addons.studio.text", I::FileText),
    (GameImage::Auto, "addons.scene.origin.auto", I::Monitor),
];
pub(super) const TARGETS: [(&str, &str); 10] = [
    ("", "settings.group.theme"),
    ("grid", "addons.scene.grid"),
    ("list", "settings.option.library_layout.list"),
    ("shelf", "settings.bp.layout.shelves"),
    ("orbit", "addons.compose.orbit"),
    ("widgets", "ui.studio.widgets"),
    ("search", "library.art.search"),
    ("game", "settings.group.game_page"),
    ("details", "game.info.details"),
    ("feature", "ui.studio.spotlight"),
];
impl Editor {
    fn picked_image(&self) -> Option<GameImage> {
        let images = &self.panel.desk.images;
        if self.image_slot.is_empty() {
            Some(images.source)
        } else {
            images.slots.get(&self.image_slot).copied()
        }
    }
    pub(super) fn image_sources(&self, tile: Option<&Tile>, cx: &Context<Self>) -> Div {
        let active = match tile {
            Some(t) => t.layout.image,
            None => self.picked_image(),
        };
        let change = |source| {
            if tile.is_some() {
                Edit::Set(Set::TileImage(source))
            } else {
                Edit::Set(Set::Image(self.image_slot.clone(), source))
            }
        };
        let mut options = row();
        if tile.is_some() || !self.image_slot.is_empty() {
            options = options.child(button(
                "picture-inherit",
                t("settings.addons.slots.inherit_option"),
                active.is_none(),
                change(None),
                cx,
            ));
        }
        for (mode, k, icon) in SOURCES {
            let selected = active == Some(mode);
            options = options.child(
                button(
                    format!("picture-{mode:?}"),
                    t(k),
                    selected,
                    change(Some(mode)),
                    cx,
                )
                .flex_row_reverse()
                .gap_2()
                .child(Icon::new(icon).small().text_color(if selected {
                    cx.theme().primary
                } else {
                    cx.theme().muted_foreground
                })),
            );
        }
        v_flex()
            .gap_1()
            .child(label(t("settings.media.images")))
            .child(options)
    }
    pub(super) fn image_panel(&self, cx: &Context<Self>) -> Div {
        let mut slots = row();
        for (id, k) in TARGETS {
            let title = if self.panel.desk.images.slots.contains_key(id) {
                format!("{} •", t(k))
            } else {
                t(k).to_string()
            };
            slots = slots.child(button(
                format!("scope-{id}"),
                title,
                self.image_slot == id,
                Edit::Slot(id.into()),
                cx,
            ));
        }
        let images = &self.panel.desk.images;
        let mut sizes = row().child(label(t("library.list.size")));
        for (size, k) in [
            (IconScale::Small, "library.look.focus_small"),
            (IconScale::Medium, "library.look.focus_medium"),
            (IconScale::Large, "library.look.focus_large"),
        ] {
            sizes = sizes.child(button(
                format!("icon-size-{size:?}"),
                t(k),
                images.size == size,
                Edit::Set(Set::Size(size)),
                cx,
            ));
        }
        let mut opts = row();
        for (id, k, on, op) in [
            (
                "icon-clear",
                "addons.widgets.clear",
                images.transparent,
                Set::Clear,
            ),
            (
                "icon-title",
                "library.edit.field.title",
                images.title,
                Set::Title,
            ),
            (
                "icon-fallback",
                "addons.studio.fallback_cover",
                images.cover_fallback,
                Set::Fallback,
            ),
        ] {
            opts = opts.child(button(id, t(k), on, Edit::Set(op), cx));
        }
        let mut d = v_flex()
            .w_full()
            .gap_3()
            .child(label(t("settings.addons.target.desktop")))
            .child(slots)
            .child(self.recipes(cx))
            .child(self.image_sources(None, cx));
        if self.image_spec().source == GameImage::Icon {
            d = d
                .child(label(format!(
                    "{} · {}",
                    t("addons.studio.game_icon"),
                    t("settings.group.theme")
                )))
                .child(sizes)
                .child(opts);
        }
        d
    }
    pub(super) fn image_preview(&self, cx: &Context<Self>) -> Div {
        let spec = self.image_spec();
        let mut preview = v_flex().gap_3().child(label(t("addons.label.preview")));
        let models = crate::host::models(cx);
        let lib = models.library.read(cx);
        let mut games = lib
            .snapshot
            .games
            .iter()
            .take(64)
            .filter(|g| !lib.is_hidden(&g.id()));
        for i in 0..3 {
            let mut line = h_flex()
                .items_center()
                .gap_3()
                .p_2()
                .rounded_lg()
                .bg(cx.theme().background);
            let (art, title) = if let Some(g) = games.next() {
                (
                    GameCover::new(g.clone())
                        .image(spec)
                        .width(rems(5.))
                        .height(rems(4.))
                        .into_any_element(),
                    SharedString::from(g.title.clone()),
                )
            } else {
                let title = crate::host::pack_theme::studio_art::sample(i).title;
                (
                    images::sample(i, spec, 4., title.into(), true)
                        .w(rems(5.))
                        .into_any_element(),
                    SharedString::from(title),
                )
            };
            line = line
                .child(art)
                .child(div().min_w_0().truncate().text_sm().child(title));
            preview = preview.child(line);
        }
        preview
    }
}
