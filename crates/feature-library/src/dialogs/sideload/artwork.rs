//! SteamGridDB artwork lookup, picker integration, and live Library preview panel.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, App, AppContext as _, BoxShadow, Context, ElementId,
    Focusable as _, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, point, px, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::{optional_text, text};
use crate::dialogs::metadata_fetch::{
    ExistingMetadata, FetchedMetadata, FetcherMode, MetadataFetchEvent, MetadataFetcher,
};
use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent, ArtSource};

use super::SideloadDialog;
use super::helpers::*;

impl SideloadDialog {
    /// Open the shared Playnite-style "Download metadata" view to fetch cover,
    /// background, icon, developer, release date, genres, and Steam/IGDB link
    /// in one step.
    pub(super) fn open_metadata_fetcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = text(&self.title, cx);
        let linked_steam_app = self.pending_steam_link.or_else(|| {
            self.editing.as_deref().and_then(|app_name| {
                let b = backend(cx);
                let id = GameId::new(Runner::Sideload, app_name);
                let library = b.library();
                let game = library.get(&id)?;
                b.steam_link(game).app_id()
            })
        });
        let existing = ExistingMetadata {
            linked_steam_app,
            exe_path: optional_text(&self.executable, cx).map(std::path::PathBuf::from),
            emulated: self.emulated,
            rom_system: self
                .emulated
                .then(|| self.selected_rom_system(cx))
                .flatten(),
        };
        let fetcher =
            cx.new(|cx| MetadataFetcher::new(FetcherMode::Sideload, &query, existing, window, cx));
        fetcher.update(cx, |f, cx| f.focus(window, cx));
        self._fetcher_subscription = Some(cx.subscribe_in(
            &fetcher,
            window,
            |this, _, event: &MetadataFetchEvent, window, cx| match event {
                MetadataFetchEvent::Applied(data) => {
                    this.apply_fetched_metadata((**data).clone(), window, cx);
                    this.fetcher = None;
                    this._fetcher_subscription = None;
                    cx.notify();
                }
                MetadataFetchEvent::SearchWeb(q) => {
                    let q = q.clone();
                    this.fetcher = None;
                    this._fetcher_subscription = None;
                    this.find_art_with_source(
                        ArtKind::Cover,
                        Some(&q),
                        Some(ArtSource::Web),
                        window,
                        cx,
                    );
                }
                MetadataFetchEvent::Cancelled => {
                    this.fetcher = None;
                    this._fetcher_subscription = None;
                    cx.notify();
                }
            },
        ));
        self.fetcher = Some(fetcher);
        cx.notify();
    }

    fn apply_fetched_metadata(
        &mut self,
        data: FetchedMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(title) = data.title {
            self.title
                .update(cx, |s, cx| s.set_value(title, window, cx));
        }
        if let Some(dev) = data.developer {
            self.developer
                .update(cx, |s, cx| s.set_value(dev, window, cx));
        }
        if let Some(date) = data.release_date {
            self.release_date
                .update(cx, |s, cx| s.set_value(date, window, cx));
        }
        if let Some(genres) = data.genres {
            let joined = genres.join(", ");
            self.genres
                .update(cx, |s, cx| s.set_value(joined, window, cx));
        }
        if let Some(cover) = data.art[0].clone() {
            self.cover
                .update(cx, |s, cx| s.set_value(cover, window, cx));
        }
        if let Some(bg) = data.art[3].clone() {
            self.background
                .update(cx, |s, cx| s.set_value(bg, window, cx));
        }
        if let Some(icon) = data.art[5].clone() {
            self.icon.update(cx, |s, cx| s.set_value(icon, window, cx));
        }
        if self.emulated
            && let Some(sys_id) = data.rom_system
        {
            self.rom_system_select
                .update(cx, |s, cx| s.set_selected_value(&sys_id, window, cx));
        }
        if let Some(app_id) = data.steam_app_id {
            self.pending_steam_link = Some(app_id);
        }
        if let Some(igdb_id) = data.igdb_id {
            self.pending_igdb_id = Some(igdb_id);
        }
        self.find_online_flash = None;
        if !data.matched_name.is_empty() {
            let msg = t_args(
                "library.meta_fetch.applied_toast",
                &[("name", &data.matched_name)],
            );
            window.push_notification(irori_ui::toast::Toast::success(msg).build(cx), cx);
        }
    }

    /// Apply the outcome of a keyless Steam artwork fetch to the dialog.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn apply_fetch_art_result(
        &mut self,
        title: &str,
        result: anyhow::Result<Option<(String, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fetching_art = false;
        match result {
            Ok(Some((name, cover_url, hero_url))) => {
                self.cover
                    .update(cx, |s, cx| s.set_value(cover_url, window, cx));
                self.background
                    .update(cx, |s, cx| s.set_value(hero_url, window, cx));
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
                self.next_flash_seq = self.next_flash_seq.wrapping_add(1).max(1);
                self.find_online_flash = Some(self.next_flash_seq);
                window.push_notification(
                    Notification::info(t_args(
                        "library.sideload.fetch_art_none",
                        &[("title", title)],
                    )),
                    cx,
                );
            }
            Err(e) => {
                crate::notify_error(t("library.sideload.fetch_art_failed"), &e, window, cx);
            }
        }
        cx.notify();
    }

    /// Remove the entry created for an installer when the app was not saved.
    pub(super) fn discard_provisional(&mut self, cx: &mut App) {
        if let InstallerState::Running { cancel, .. } = &self.installer {
            cancel.cancel();
        }
        self.prefix_state.cancel();
        let Some(name) = self.provisional.take().filter(|_| !self.saved) else {
            return;
        };
        let Some(store) = crate::sideload_store(cx) else {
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
        let title = if self.emulated
            && !title.is_empty()
            && let Some(sys_name) = self
                .selected_rom_system(cx)
                .and_then(|id| irori_engines::systems::get(&id))
                .map(|s| s.name.as_str())
            && !title
                .to_ascii_lowercase()
                .contains(&sys_name.to_ascii_lowercase())
        {
            format!("{title} {sys_name}")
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
        self._picker_subscription = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ArtPickerEvent, window, cx| {
                if let ArtPickerEvent::Picked(url) = event {
                    let input = match kind {
                        ArtKind::Background => &this.background,
                        ArtKind::Icon => &this.icon,
                        _ => &this.cover,
                    };
                    let url = url.clone();
                    input.update(cx, |s, cx| s.set_value(url, window, cx));
                }
                this.picker = None;
                this._picker_subscription = None;
                this.title.focus_handle(cx).focus(window, cx);
                cx.notify();
            },
        ));
        self.picker = Some(picker);
        cx.notify();
    }

    /// Always-visible Library preview & artwork panel (Proposal B right column).
    pub(super) fn render_artwork_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let cover_url = optional_text(&self.cover, cx);
        let bg_url = optional_text(&self.background, cx);
        let icon_url = optional_text(&self.icon, cx);
        let has_cover = cover_url.is_some();
        let has_bg = bg_url.is_some();
        let has_icon = icon_url.is_some();
        let cover_img = cover_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(16.), window), false, cx));
        let bg_img = bg_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(16.), window), false, cx));
        let icon_img = icon_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(3.), window), true, cx));

        let title_text = text(&self.title, cx);
        let title_empty = title_text.is_empty();
        let display_title: SharedString = if title_empty {
            t("library.sideload.preview.untitled")
        } else {
            title_text.into()
        };
        let platform_badge = if self.emulated {
            self.selected_rom_system(cx)
                .and_then(|id| irori_engines::systems::get(&id))
                .map(|s| SharedString::from(s.short.clone()))
                .unwrap_or_else(|| t("library.sideload.platform.emulator"))
        } else {
            platform_label(self.platform)
        };
        let fetching_art = self.fetching_art;

        let hairline = irori_ui::surface::hairline_color(cx);
        let hairline_strong = irori_ui::surface::hairline_strong(cx);
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let muted_bg = theme.muted;
        let card_bg = theme.secondary.opacity(0.36);
        let scrim_bg = theme.background.opacity(0.86);
        let editor_bg = theme.background.opacity(0.55);
        let primary = theme.primary;
        let active_fg = active_accent(cx);

        let base_border = theme.input;
        let accent = theme.ring;
        let flash_seq = self.find_online_flash;

        let art_actions = |target: ArtUrlTarget,
                           browse_id: &'static str,
                           url_id: &'static str,
                           find_id: &'static str,
                           clear_id: &'static str,
                           has_value: bool,
                           cx: &mut Context<Self>| {
            let (kind, flash_name, upload_tip, remove_tip) = match target {
                ArtUrlTarget::Cover => (
                    ArtKind::Cover,
                    "find-cover-flash",
                    t("library.sideload.preview.upload_cover"),
                    t("library.sideload.preview.remove_cover"),
                ),
                ArtUrlTarget::Background => (
                    ArtKind::Background,
                    "find-background-flash",
                    t("library.sideload.preview.upload_background"),
                    t("library.sideload.preview.remove_background"),
                ),
                ArtUrlTarget::Icon => (
                    ArtKind::Icon,
                    "find-icon-flash",
                    t("library.sideload.preview.upload_icon"),
                    t("library.sideload.preview.remove_icon"),
                ),
            };
            let url_active = self.art_url_editor == Some(target);
            let find_button = Button::new(find_id)
                .debug_selector(move || find_id.into())
                .xsmall()
                .ghost()
                .icon(IconName::Search)
                .tooltip(t("library.common.find_online"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.art_url_editor = None;
                    this.find_art(kind, window, cx);
                }));
            let find_btn = match flash_seq.filter(|_| target != ArtUrlTarget::Icon) {
                Some(seq) => find_button
                    .with_animation(
                        ElementId::NamedInteger(flash_name.into(), seq),
                        Animation::new(FIND_ONLINE_FLASH_DURATION),
                        move |btn, delta| {
                            let s = double_flash_strength(delta);
                            if s <= 0.01 {
                                return btn;
                            }
                            btn.border_color(base_border.blend(accent.opacity(s)))
                                .shadow(vec![BoxShadow {
                                    color: accent.opacity(0.45 * s),
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(2. * s),
                                    spread_radius: px(1.5 * s),
                                    inset: false,
                                }])
                        },
                    )
                    .into_any_element(),
                None => find_button.into_any_element(),
            };
            h_flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_full()
                .bg(scrim_bg)
                .border_1()
                .border_color(hairline_strong)
                .child(
                    Button::new(browse_id)
                        .xsmall()
                        .ghost()
                        .icon(IconName::Upload)
                        .tooltip(upload_tip)
                        .on_click(cx.listener(move |this, _, window, cx| match target {
                            ArtUrlTarget::Cover => this.browse(|d| &d.cover, false, window, cx),
                            ArtUrlTarget::Background => {
                                this.browse(|d| &d.background, false, window, cx)
                            }
                            ArtUrlTarget::Icon => this.browse(|d| &d.icon, false, window, cx),
                        })),
                )
                .child(
                    Button::new(url_id)
                        .xsmall()
                        .ghost()
                        .selected(url_active)
                        .icon(IconName::Link)
                        .tooltip(t("library.sideload.preview.url_action"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.art_url_editor == Some(target) {
                                this.art_url_editor = None;
                            } else {
                                this.art_url_editor = Some(target);
                                let input = match target {
                                    ArtUrlTarget::Cover => &this.cover,
                                    ArtUrlTarget::Background => &this.background,
                                    ArtUrlTarget::Icon => &this.icon,
                                };
                                input.focus_handle(cx).focus(window, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(find_btn)
                .when(has_value, |bar| {
                    bar.child(
                        Button::new(clear_id)
                            .xsmall()
                            .ghost()
                            .icon(IconName::Trash)
                            .tooltip(remove_tip)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let input = match target {
                                    ArtUrlTarget::Cover => &this.cover,
                                    ArtUrlTarget::Background => &this.background,
                                    ArtUrlTarget::Icon => &this.icon,
                                };
                                input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                cx.notify();
                            })),
                    )
                })
        };

        let cover_card = div()
            .relative()
            .w_full()
            .h(rems(12.25))
            .overflow_hidden()
            .rounded(rems(0.65))
            .bg(muted_bg)
            .border_1()
            .border_color(hairline_strong)
            .when(!has_cover, |el| el.border_dashed())
            .map(|frame| match cover_img {
                Some(img) => frame.child(img.size_full().object_fit(ObjectFit::Cover)),
                None => frame.child(
                    v_flex()
                        .size_full()
                        .pb_8()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image).large())
                        .child(
                            div()
                                .text_xs()
                                .px_2()
                                .truncate()
                                .child(t("library.sideload.preview.cover")),
                        ),
                ),
            })
            .child(div().absolute().top_2().right_2().child(art_actions(
                ArtUrlTarget::Cover,
                "browse-cover",
                "edit-cover-url",
                "find-cover",
                "clear-cover",
                has_cover,
                cx,
            )))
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
                    .border_color(hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .when(!title_empty, |d| d.font_semibold().text_color(fg))
                            .when(title_empty, |d| d.text_color(muted))
                            .truncate()
                            .child(display_title),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(primary.opacity(0.16))
                            .border_1()
                            .border_color(primary.opacity(0.4))
                            .text_xs()
                            .font_medium()
                            .text_color(active_fg)
                            .child(platform_badge),
                    ),
            );

        let banner_card = div()
            .relative()
            .w_full()
            .h(rems(5.0))
            .overflow_hidden()
            .rounded(rems(0.65))
            .bg(muted_bg)
            .border_1()
            .border_color(hairline_strong)
            .when(!has_bg, |el| el.border_dashed())
            .map(|frame| match bg_img {
                Some(img) => frame.child(img.size_full().object_fit(ObjectFit::Cover)),
                None => frame.child(
                    h_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image).small())
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .child(t("library.sideload.preview.background")),
                        ),
                ),
            })
            .child(
                div()
                    .absolute()
                    .top_2()
                    .left_2()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(scrim_bg)
                    .border_1()
                    .border_color(hairline_strong)
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(t("library.sideload.preview.banner")),
            )
            .child(div().absolute().top_2().right_2().child(art_actions(
                ArtUrlTarget::Background,
                "browse-background",
                "edit-background-url",
                "find-background",
                "clear-background",
                has_bg,
                cx,
            )));

        let icon_card = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded(rems(0.65))
            .bg(muted_bg)
            .border_1()
            .border_color(hairline_strong)
            .when(!has_icon, |el| el.border_dashed())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(rems(2.25))
                            .flex_shrink_0()
                            .rounded(rems(0.45))
                            .overflow_hidden()
                            .bg(editor_bg)
                            .border_1()
                            .border_color(hairline)
                            .map(|frame| match icon_img {
                                Some(img) => frame
                                    .p_0p5()
                                    .child(img.size_full().object_fit(ObjectFit::Contain)),
                                None => frame.child(
                                    v_flex()
                                        .size_full()
                                        .items_center()
                                        .justify_center()
                                        .text_color(muted)
                                        .child(Icon::new(IconName::Image).small()),
                                ),
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(if has_icon { fg } else { muted })
                            .truncate()
                            .child(t("library.sideload.preview.icon")),
                    ),
            )
            .child(art_actions(
                ArtUrlTarget::Icon,
                "browse-icon",
                "edit-icon-url",
                "find-icon",
                "clear-icon",
                has_icon,
                cx,
            ));

        let url_editor = self.art_url_editor.map(|target| {
            let (label, input) = match target {
                ArtUrlTarget::Cover => (t("library.common.cover_art"), &self.cover),
                ArtUrlTarget::Background => {
                    (t("library.sideload.field.background"), &self.background)
                }
                ArtUrlTarget::Icon => (t("library.edit.icon_art"), &self.icon),
            };
            v_flex()
                .id("sideload-art-url-editor")
                .w_full()
                .gap_1p5()
                .p_2()
                .rounded(rems(0.65))
                .bg(editor_bg)
                .border_1()
                .border_color(hairline_strong)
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
                                .text_color(fg)
                                .truncate()
                                .child(label),
                        )
                        .child(
                            Button::new("sideload-art-url-done")
                                .xsmall()
                                .ghost()
                                .rounded_full()
                                .label(t("library.sideload.preview.done"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.art_url_editor = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(Input::new(input).small())
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("library.sideload.art_hint")),
                )
        });

        let fetch_label = t("library.meta_fetch.button");
        let fetch_tip = t("library.meta_fetch.tooltip");
        let highlight_fetch = !title_empty && !fetching_art && !has_cover && !has_bg;

        v_flex()
            .id("sideload-panel-artwork")
            .debug_selector(|| "sideload-panel-artwork".into())
            .relative()
            .overflow_hidden()
            .w_full()
            .gap_2p5()
            .p_3()
            .rounded(rems(0.85))
            .bg(card_bg)
            .border_1()
            .border_color(hairline)
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .truncate()
                    .child(t("library.sideload.preview.title")),
            )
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
                        btn.bg(primary.opacity(0.12))
                            .border_color(primary.opacity(0.38))
                            .text_color(active_fg)
                    })
                    .icon(IconName::Sparkles)
                    .label(fetch_label)
                    .tooltip(fetch_tip)
                    .loading(fetching_art)
                    .disabled(fetching_art)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_metadata_fetcher(window, cx)),
                    ),
            )
            .into_any_element()
    }
}
