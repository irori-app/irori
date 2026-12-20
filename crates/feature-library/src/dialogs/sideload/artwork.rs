//! SteamGridDB artwork lookup, picker integration, and live Library preview panel.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
#[cfg(test)]
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, BoxShadow, Context, Div, ElementId,
    Entity, Focusable as _, Hsla, Img, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, Styled as _, StyledImage as _, Window, div, point, px, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;

use crate::dialogs::metadata_fetch::{
    ExistingMetadata, FetchedMetadata, FetcherMode, MetadataFetchEvent, MetadataFetcher,
};
use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent, ArtSource};
use crate::dialogs::{CapsuleBtnExt as _, ghost_btn, icon_btn, muted_xs, optional_text, text};

use super::SideloadDialog;
use super::helpers::*;

fn art_frame(has_art: bool, c: UiColors, border_strong: Hsla) -> Div {
    div()
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(rems(0.65))
        .bg(c.muted_bg)
        .border_1()
        .border_color(border_strong)
        .when(!has_art, |el| el.border_dashed())
}

fn art_content(img: Option<Img>, label: SharedString, large: bool, c: UiColors) -> AnyElement {
    if let Some(i) = img {
        return i
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element();
    }
    let icon = if large {
        Icon::new(IconName::Image).large()
    } else {
        Icon::new(IconName::Image).small()
    };
    let text_el = div()
        .text_xs()
        .when(large, |d| d.px_2())
        .truncate()
        .child(label);
    let container = if large {
        v_flex().pb_8().gap_1()
    } else {
        h_flex().gap_1p5()
    };
    container
        .size_full()
        .items_center()
        .justify_center()
        .text_color(c.muted)
        .child(icon)
        .child(text_el)
        .into_any_element()
}

impl SideloadDialog {
    fn art_input(&self, target: ArtUrlTarget) -> &Entity<InputState> {
        match target {
            ArtUrlTarget::Cover => &self.cover,
            ArtUrlTarget::Background => &self.background,
            ArtUrlTarget::Icon => &self.icon,
        }
    }

    fn art_input_fn(target: ArtUrlTarget) -> fn(&Self) -> &Entity<InputState> {
        match target {
            ArtUrlTarget::Cover => |d| &d.cover,
            ArtUrlTarget::Background => |d| &d.background,
            ArtUrlTarget::Icon => |d| &d.icon,
        }
    }

    pub(super) fn open_metadata_fetcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = text(&self.title, cx);
        let linked_steam_app = self.s.pending_links.steam_link.or_else(|| {
            let b = backend(cx);
            let id = GameId::new(Runner::Sideload, self.editing.as_deref()?);
            b.steam_link(b.library().get(&id)?).app_id()
        });
        let game_id = self
            .editing
            .as_deref()
            .map(|name| GameId::new(Runner::Sideload, name));
        let (has_series, has_themes) = game_id
            .as_ref()
            .map(|id| backend(cx).learned_series_and_themes(id))
            .unwrap_or((false, false));
        let existing = ExistingMetadata {
            game_id,
            linked_steam_app,
            exe_path: optional_text(&self.executable, cx).map(std::path::PathBuf::from),
            emulated: self.s.emulated,
            rom_system: self
                .s
                .emulated
                .then(|| self.selected_rom_system(cx))
                .flatten(),
            has_title: !text(&self.title, cx).is_empty(),
            has_developer: !text(&self.developer, cx).is_empty(),
            has_publisher: self.s.pending_extra.publisher.is_some(),
            has_genres: !text(&self.genres, cx).is_empty(),
            has_release_date: !text(&self.release_date, cx).is_empty(),
            has_description: !self.description.read(cx).value().trim().is_empty(),
            has_series: has_series || self.s.pending_extra.series.is_some(),
            has_themes: has_themes || self.s.pending_extra.themes.is_some(),
            has_art: [
                !text(&self.cover, cx).is_empty(),
                self.s.pending_square.is_some(),
                self.s.pending_wide.is_some(),
                !text(&self.background, cx).is_empty(),
                self.s.pending_logo.is_some(),
                !text(&self.icon, cx).is_empty(),
            ],
        };
        let fetcher =
            cx.new(|cx| MetadataFetcher::new(FetcherMode::Sideload, &query, existing, window, cx));
        fetcher.update(cx, |f, cx| f.focus(window, cx));
        self.s._fetcher_subscription = Some(cx.subscribe_in(
            &fetcher,
            window,
            |this, _, ev: &MetadataFetchEvent, w, cx| {
                (this.s.fetcher, this.s._fetcher_subscription) = (None, None);
                match ev {
                    MetadataFetchEvent::Applied(data) => {
                        this.apply_fetched_metadata((**data).clone(), w, cx);
                        cx.notify();
                    }
                    MetadataFetchEvent::SearchWeb(q) => {
                        let q = q.clone();
                        this.find_art_with_source(
                            ArtKind::Cover,
                            Some(&q),
                            Some(ArtSource::Web),
                            w,
                            cx,
                        );
                    }
                    MetadataFetchEvent::Cancelled => cx.notify(),
                }
            },
        ));
        self.s.fetcher = Some(fetcher);
        cx.notify();
    }

    pub(super) fn apply_fetched_metadata(
        &mut self,
        data: FetchedMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [cover, square, wide, bg, logo, icon] = data.art;
        for (input, val) in [
            (&self.title, data.title),
            (&self.developer, data.developer),
            (&self.release_date, data.release_date),
            (&self.genres, data.genres.map(|g| g.join(", "))),
            (&self.cover, cover),
            (&self.background, bg),
            (&self.icon, icon),
        ] {
            if let Some(val) = val {
                set_input(input, val, window, cx);
            }
        }
        if let Some(desc) = data.description {
            self.description
                .update(cx, |s, cx| s.set_value(desc, window, cx));
        }
        if data.publisher.is_some() {
            self.s.pending_extra.publisher = data.publisher;
        }
        if data.series.is_some() {
            self.s.pending_extra.series = data.series;
        }
        if data.themes.is_some() {
            self.s.pending_extra.themes = data.themes;
        }
        if data.screenshots.is_some() {
            self.s.pending_extra.screenshots = data.screenshots;
        }
        if square.is_some() {
            self.s.pending_square = square;
        }
        if wide.is_some() {
            self.s.pending_wide = wide;
        }
        if logo.is_some() {
            self.s.pending_logo = logo;
        }
        if self.s.emulated
            && let Some(sys_id) = data.rom_system
        {
            self.rom_system_select
                .update(cx, |s, cx| s.set_selected_value(&sys_id, window, cx));
        }
        let has_structured_pin = data.steam_app_id.is_some()
            || data.igdb_id.is_some()
            || data.gamedb_id.is_some()
            || data.launchbox_id.is_some()
            || data.lutris_slug.is_some();
        if has_structured_pin {
            self.s.pending_links = PendingLinks {
                steam_link: data.steam_app_id,
                igdb_id: data.igdb_id,
                gamedb_id: data.gamedb_id,
                launchbox_id: data.launchbox_id,
                lutris_slug: data.lutris_slug,
            };
        }
        self.s.auto_match_query = text(&self.title, cx);
        self.s.auto_match = None;
        self.find_online_flash = None;
        if !data.matched_name.is_empty() {
            let msg = t_args(
                "library.meta_fetch.applied_toast",
                &[("name", &data.matched_name)],
            );
            window.push_notification(irori_ui::toast::Toast::success(msg).build(cx), cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn apply_fetch_art_result(
        &mut self,
        title: &str,
        result: anyhow::Result<Option<(String, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.s.fetching_art = false;
        match result {
            Ok(Some((name, cover_url, hero_url))) => {
                set_input(&self.cover, cover_url, window, cx);
                set_input(&self.background, hero_url, window, cx);
                self.find_online_flash = None;
                window.push_notification(
                    Notification::success(t_args(
                        "library.sideload.fetch_art_found",
                        &[("name", &name)],
                    )),
                    cx,
                );
            }
            Ok(None) => {
                self.s.next_flash_seq = self.s.next_flash_seq.wrapping_add(1).max(1);
                self.find_online_flash = Some(self.s.next_flash_seq);
                window.push_notification(
                    Notification::info(t_args(
                        "library.sideload.fetch_art_none",
                        &[("title", title)],
                    )),
                    cx,
                );
            }
            Err(e) => crate::notify_error(t("library.sideload.fetch_art_failed"), &e, window, cx),
        }
        cx.notify();
    }

    pub(super) fn discard_provisional(&mut self, cx: &mut gpui_kit::App) {
        if let InstallerState::Running { cancel, .. } = &self.installer {
            cancel.cancel();
        }
        self.s.prefix_state.cancel();
        let (Some(name), Some(store)) = (
            self.s.provisional.take().filter(|_| !self.s.saved),
            crate::sideload_store(cx),
        ) else {
            return;
        };
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            if let Err(e) = store.remove_app(&name, false).await {
                tracing::warn!("removing unsaved app {name}: {e:#}");
            }
            b.settings
                .remove_game(&GameId::new(Runner::Sideload, name.as_str()));
        })
        .detach();
    }

    pub(super) fn find_art(&mut self, kind: ArtKind, window: &mut Window, cx: &mut Context<Self>) {
        self.find_art_with_source(kind, None, None, window, cx);
    }

    pub(super) fn find_art_with_source(
        &mut self,
        kind: ArtKind,
        custom_query: Option<&str>,
        initial_source: Option<ArtSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find_online_flash = None;
        let title = custom_query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| text(&self.title, cx));
        let title = if self.s.emulated
            && !title.is_empty()
            && let Some(sys) = self
                .selected_rom_system(cx)
                .and_then(|id| irori_engines::systems::get(&id))
            && !title
                .to_ascii_lowercase()
                .contains(&sys.name.to_ascii_lowercase())
        {
            format!("{title} {}", sys.name)
        } else {
            title
        };
        let picker = cx.new(|cx| {
            let mut p = ArtPicker::for_sideload(kind, &title, window, cx);
            if let Some(src) = initial_source {
                p.set_source(src, cx);
            }
            p
        });
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.s._picker_subscription = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, ev: &ArtPickerEvent, w, cx| {
                if let ArtPickerEvent::Picked(url) = ev {
                    let target = match kind {
                        ArtKind::Background => ArtUrlTarget::Background,
                        ArtKind::Icon => ArtUrlTarget::Icon,
                        _ => ArtUrlTarget::Cover,
                    };
                    let input = this.art_input(target).clone();
                    set_input(&input, url.clone(), w, cx);
                }
                (this.picker, this.s._picker_subscription) = (None, None);
                this.title.focus_handle(cx).focus(w, cx);
                cx.notify();
            },
        ));
        self.picker = Some(picker);
        cx.notify();
    }

    fn render_art_actions(
        &self,
        target: ArtUrlTarget,
        has_value: bool,
        scrim_bg: Hsla,
        border_strong: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (kind, slug, find_id, upload_tip, remove_tip) = match target {
            ArtUrlTarget::Cover => (
                ArtKind::Cover,
                "cover",
                "find-cover",
                t("library.sideload.preview.upload_cover"),
                t("library.sideload.preview.remove_cover"),
            ),
            ArtUrlTarget::Background => (
                ArtKind::Background,
                "background",
                "find-background",
                t("library.sideload.preview.upload_background"),
                t("library.sideload.preview.remove_background"),
            ),
            ArtUrlTarget::Icon => (
                ArtKind::Icon,
                "icon",
                "find-icon",
                t("library.sideload.preview.upload_icon"),
                t("library.sideload.preview.remove_icon"),
            ),
        };
        let (base_border, accent) = (cx.theme().input, cx.theme().ring);
        let find_button = Button::new(find_id)
            .debug_selector(move || find_id.into())
            .xsmall()
            .ghost()
            .icon(IconName::Search)
            .tooltip(t("library.common.find_online"))
            .on_click(cx.listener(move |t, _, w, cx| {
                t.s.art_url_editor = None;
                t.find_art(kind, w, cx);
            }));
        let find_btn = match self
            .find_online_flash
            .filter(|_| target != ArtUrlTarget::Icon)
        {
            Some(seq) => find_button
                .with_animation(
                    ElementId::NamedInteger(format!("{find_id}-flash").into(), seq),
                    Animation::new(FIND_ONLINE_FLASH_DURATION),
                    move |btn, delta| {
                        let k = double_flash_strength(delta);
                        if k <= 0.01 {
                            return btn;
                        }
                        btn.border_color(base_border.blend(accent.opacity(k)))
                            .shadow(vec![BoxShadow {
                                color: accent.opacity(0.45 * k),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(2. * k),
                                spread_radius: px(1.5 * k),
                                inset: false,
                            }])
                    },
                )
                .into_any_element(),
            None => find_button.into_any_element(),
        };
        let browse = icon_btn(
            ElementId::Name(format!("browse-{slug}").into()),
            IconName::Upload,
            upload_tip,
            cx.listener(move |t, _, w, cx| t.browse(Self::art_input_fn(target), false, w, cx)),
        )
        .with_size(Size::XSmall);
        let link = icon_btn(
            ElementId::Name(format!("edit-{slug}-url").into()),
            IconName::Link,
            t("library.sideload.preview.url_action"),
            cx.listener(move |t, _, w, cx| {
                t.s.art_url_editor = if t.s.art_url_editor == Some(target) {
                    None
                } else {
                    t.art_input(target).focus_handle(cx).focus(w, cx);
                    Some(target)
                };
                cx.notify();
            }),
        )
        .with_size(Size::XSmall)
        .with_toggled(self.s.art_url_editor == Some(target));
        h_flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_full()
            .bg(scrim_bg)
            .border_1()
            .border_color(border_strong)
            .child(browse)
            .child(link)
            .child(find_btn)
            .when(has_value, |bar| {
                bar.child(
                    icon_btn(
                        ElementId::Name(format!("clear-{slug}").into()),
                        IconName::Trash,
                        remove_tip,
                        cx.listener(move |t, _, w, cx| {
                            let input = t.art_input(target).clone();
                            set_input(&input, String::new(), w, cx);
                            cx.notify();
                        }),
                    )
                    .with_size(Size::XSmall),
                )
            })
            .into_any_element()
    }

    fn render_artwork_header(
        &self,
        has_cover: bool,
        has_bg: bool,
        has_icon: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let filled = usize::from(has_cover)
            + usize::from(self.s.pending_square.is_some())
            + usize::from(self.s.pending_wide.is_some())
            + usize::from(has_bg)
            + usize::from(self.s.pending_logo.is_some())
            + usize::from(has_icon);
        let pill = (filled > 0).then(|| {
            Pill::tonal(
                t_args(
                    "library.sideload.art_ready",
                    &[("filled", &filled.to_string()), ("total", "6")],
                ),
                PillTone::Success,
            )
        });
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                muted_xs(t("library.sideload.preview.title"), cx)
                    .min_w_0()
                    .font_semibold()
                    .truncate(),
            )
            .children(pill)
            .into_any_element()
    }

    pub(super) fn render_artwork_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (cover_url, bg_url, icon_url) = (
            optional_text(&self.cover, cx),
            optional_text(&self.background, cx),
            optional_text(&self.icon, cx),
        );
        let (has_cover, has_bg, has_icon) =
            (cover_url.is_some(), bg_url.is_some(), icon_url.is_some());
        let load = |u: &Option<String>, w: f32, alpha: bool, cx: &mut Context<Self>| {
            u.as_deref()
                .and_then(|u| art_img(u, physical_width(rems(w), window), alpha, cx))
        };
        let cover_img = load(&cover_url, 16., false, cx);
        let bg_img = load(&bg_url, 16., false, cx);
        let icon_img = load(&icon_url, 3., true, cx);

        let title_text = text(&self.title, cx);
        let title_empty = title_text.is_empty();
        let display_title: SharedString = if title_empty {
            t("library.sideload.preview.untitled")
        } else {
            title_text.into()
        };
        let platform_badge = if self.s.emulated {
            self.selected_rom_system(cx)
                .and_then(|id| irori_engines::systems::get(&id))
                .map(|s| SharedString::from(s.short.clone()))
                .unwrap_or_else(|| t("library.sideload.platform.emulator"))
        } else {
            platform_label(self.platform)
        };
        let (c, border_strong, active_fg) =
            (UiColors::of(cx), hairline_strong(cx), active_accent(cx));
        let (scrim_bg, editor_bg) = (c.bg.opacity(0.86), c.bg.opacity(0.55));
        let corner_actions = |target, has, cx: &mut Context<Self>| {
            div()
                .absolute()
                .top_2()
                .right_2()
                .child(self.render_art_actions(target, has, scrim_bg, border_strong, cx))
        };

        let cover_card = art_frame(has_cover, c, border_strong)
            .h(rems(12.25))
            .child(art_content(
                cover_img,
                t("library.sideload.preview.cover"),
                true,
                c,
            ))
            .child(corner_actions(ArtUrlTarget::Cover, has_cover, cx))
            .child(
                h_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .bg(scrim_bg)
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .when(!title_empty, |d| d.font_semibold().text_color(c.fg))
                            .when(title_empty, |d| d.text_color(c.muted))
                            .truncate()
                            .child(display_title),
                    )
                    .child(Pill::tonal(platform_badge, PillTone::Primary)),
            );

        let banner_card = art_frame(has_bg, c, border_strong)
            .h(rems(5.0))
            .child(art_content(
                bg_img,
                t("library.sideload.preview.background"),
                false,
                c,
            ))
            .child(
                div()
                    .absolute()
                    .top_2()
                    .left_2()
                    .child(Pill::neutral(t("library.sideload.preview.banner"))),
            )
            .child(corner_actions(ArtUrlTarget::Background, has_bg, cx));

        let icon_thumb = div()
            .size(rems(2.25))
            .flex_shrink_0()
            .rounded(rems(0.45))
            .overflow_hidden()
            .bg(editor_bg)
            .border_1()
            .border_color(c.hairline)
            .map(|f| match icon_img {
                Some(img) => f
                    .p_0p5()
                    .child(img.size_full().object_fit(ObjectFit::Contain)),
                None => f.child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_color(c.muted)
                        .child(Icon::new(IconName::Image).small()),
                ),
            });
        let icon_card = art_frame(has_icon, c, border_strong)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(icon_thumb)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(if has_icon { c.fg } else { c.muted })
                            .truncate()
                            .child(t("library.sideload.preview.icon")),
                    ),
            )
            .child(self.render_art_actions(
                ArtUrlTarget::Icon,
                has_icon,
                scrim_bg,
                border_strong,
                cx,
            ));

        let url_editor = self.s.art_url_editor.map(|target| {
            let label = match target {
                ArtUrlTarget::Cover => t("library.common.cover_art"),
                ArtUrlTarget::Background => t("library.sideload.field.background"),
                ArtUrlTarget::Icon => t("library.edit.icon_art"),
            };
            let done = ghost_btn(
                "sideload-art-url-done",
                t("library.sideload.preview.done"),
                cx.listener(|t, _, _, cx| {
                    t.s.art_url_editor = None;
                    cx.notify();
                }),
            )
            .with_size(Size::XSmall);
            v_flex()
                .id("sideload-art-url-editor")
                .w_full()
                .gap_1p5()
                .p_2()
                .rounded(rems(0.65))
                .bg(editor_bg)
                .border_1()
                .border_color(border_strong)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(c.fg)
                                .truncate()
                                .child(label),
                        )
                        .child(done),
                )
                .child(Input::new(self.art_input(target)).small())
                .child(muted_xs(t("library.sideload.art_hint"), cx))
        });

        let highlight_fetch = !title_empty && !self.s.fetching_art && !has_cover && !has_bg;
        v_flex()
            .id("sideload-panel-artwork")
            .debug_selector(|| "sideload-panel-artwork".into())
            .relative()
            .overflow_hidden()
            .w_full()
            .gap_2p5()
            .p_3()
            .rounded(rems(0.85))
            .bg(c.secondary.opacity(0.36))
            .border_1()
            .border_color(c.hairline)
            .child(self.render_artwork_header(has_cover, has_bg, has_icon, cx))
            .child(cover_card)
            .child(banner_card)
            .child(icon_card)
            .children(url_editor)
            .child(
                Button::new("sideload-fetch-art")
                    .debug_selector(|| "sideload-fetch-art".into())
                    .w_full()
                    .outline()
                    .rounded_full()
                    .when(highlight_fetch, |btn| {
                        btn.bg(c.primary.opacity(0.12))
                            .border_color(c.primary.opacity(0.38))
                            .text_color(active_fg)
                    })
                    .icon(IconName::Sparkles)
                    .label(t("library.meta_fetch.button"))
                    .tooltip(t("library.meta_fetch.tooltip"))
                    .loading(self.s.fetching_art)
                    .disabled(self.s.fetching_art)
                    .on_click(cx.listener(|t, _, w, cx| t.open_metadata_fetcher(w, cx))),
            )
            .into_any_element()
    }
}
