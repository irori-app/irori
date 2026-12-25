//! SteamGridDB artwork lookup, picker integration, and live Library preview panel.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
#[cfg(test)]
use gpui_kit::component::{WindowExt as _, notification::Notification};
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
use irori_ui::store_ports::sideload::SideloadPlatform;
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;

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
            Err(e) => irori_ui::toast::notify_error(
                t("library.sideload.fetch_art_failed"),
                &e,
                window,
                cx,
            ),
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
                    if target == ArtUrlTarget::Icon {
                        this.s.icon_from_exe = false;
                    }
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
                            if target == ArtUrlTarget::Icon {
                                t.s.icon_from_exe = false;
                            }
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
        let visible_filled = usize::from(has_cover) + usize::from(has_bg) + usize::from(has_icon);
        let label = t_args(
            "library.sideload.art_visible_count",
            &[("filled", &visible_filled.to_string()), ("total", "3")],
        );
        let pill = if visible_filled == 3 {
            Pill::tonal(label, PillTone::Success)
        } else {
            Pill::neutral(label)
        };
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
            .child(pill)
            .into_any_element()
    }

    fn render_extra_art_line(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let mut names = Vec::new();
        if self.s.pending_wide.is_some() {
            names.push(t("library.sideload.extra_wide").to_string());
        }
        if self.s.pending_logo.is_some() {
            names.push(t("library.sideload.extra_logo").to_string());
        }
        if self.s.pending_square.is_some() {
            names.push(t("library.sideload.extra_square").to_string());
        }
        if names.is_empty() {
            return None;
        }
        let joined = names.join(", ");
        Some(
            muted_xs(
                t_args("library.sideload.extra_art_filled", &[("slots", &joined)]),
                cx,
            )
            .px_1()
            .truncate()
            .into_any_element(),
        )
    }

    fn render_icon_card(
        &self,
        icon_img: Option<gpui_kit::Img>,
        has_icon: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, border_strong) = (UiColors::of(cx), hairline_strong(cx));
        let (scrim_bg, editor_bg) = (c.bg.opacity(0.86), c.bg.opacity(0.55));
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
        let show_exe_hint = !has_icon
            && !self.s.emulated
            && self.platform == SideloadPlatform::Windows
            && optional_text(&self.executable, cx).is_none();
        art_frame(has_icon, c, border_strong)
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
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(if has_icon { c.fg } else { c.muted })
                                            .truncate()
                                            .child(t("library.sideload.preview.icon")),
                                    )
                                    .when(has_icon && self.s.icon_from_exe, |row| {
                                        row.child(Pill::neutral(t(
                                            "library.sideload.icon_from_exe",
                                        )))
                                    }),
                            )
                            .when(show_exe_hint, |col| {
                                col.child(
                                    muted_xs(t("library.sideload.icon_auto_exe_hint"), cx)
                                        .truncate(),
                                )
                            }),
                    ),
            )
            .child(self.render_art_actions(
                ArtUrlTarget::Icon,
                has_icon,
                scrim_bg,
                border_strong,
                cx,
            ))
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
        } else if self.s.flatpak_mode {
            t("library.sideload.platform.flatpak")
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

        let icon_card = self.render_icon_card(icon_img, has_icon, cx);
        let extra_art_line = self.render_extra_art_line(cx);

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
            .children(extra_art_line)
            .child(self.render_ambient_media_section(cx))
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

    fn render_ambient_media_section(&self, cx: &mut Context<Self>) -> AnyElement {
        use super::super::media_picker::{
            MediaCardSpec, MediaKind, MediaOrigin, pick_media_file, pick_music_folder,
            remember_dir, render_media_card,
        };
        v_flex()
            .w_full()
            .gap_1p5()
            .child(render_media_card(
                MediaCardSpec {
                    id_prefix: "sideload-preview-video",
                    kind: MediaKind::Video,
                    title: t("library.media.preview_video"),
                    path: self.s.preview_video.as_deref(),
                    origin: MediaOrigin::Custom,
                    probe: self.s.video_probe.info.as_ref(),
                    poster: self.s.video_probe.poster.as_deref(),
                    can_clear: self.s.preview_video.is_some(),
                    tracks: &[],
                    main_track: None,
                    on_main_track: None,
                },
                cx.listener(|_, _, w, cx| {
                    let fut = pick_media_file(MediaKind::Video, t("library.media.pick_video"), cx);
                    cx.spawn_in(w, async move |this, cx| {
                        if let Some(p) = fut.await {
                            this.update_in(cx, |this, _, cx| {
                                remember_dir(MediaKind::Video, &p, false, cx);
                                this.s.preview_video = Some(p.to_string_lossy().into_owned());
                                this.refresh_media_probes(cx);
                                cx.notify();
                            })
                            .ok();
                        }
                    })
                    .detach();
                }),
                None,
                cx.listener(|this, _, _, cx| {
                    this.s.preview_video = None;
                    this.refresh_media_probes(cx);
                    cx.notify();
                }),
                cx,
            ))
            .child({
                let entity = cx.entity().clone();
                render_media_card(
                    MediaCardSpec {
                        id_prefix: "sideload-preview-audio",
                        kind: MediaKind::Audio,
                        title: t("library.media.theme_music"),
                        path: self.s.preview_audio.as_deref(),
                        origin: MediaOrigin::Custom,
                        probe: self.s.audio_probe.info.as_ref(),
                        poster: None,
                        can_clear: self.s.preview_audio.is_some(),
                        tracks: &self.s.audio_probe.tracks,
                        main_track: self.s.preview_audio_main_track.as_deref(),
                        on_main_track: Some(std::rc::Rc::new(move |next, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.s.preview_audio_main_track = next;
                                cx.notify();
                            });
                        })),
                    },
                    cx.listener(|_, _, w, cx| {
                        let fut =
                            pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    remember_dir(MediaKind::Audio, &p, false, cx);
                                    let val = Some(p.to_string_lossy().into_owned());
                                    if this.s.preview_audio != val {
                                        this.s.preview_audio = val;
                                        this.s.preview_audio_main_track = None;
                                    }
                                    this.refresh_media_probes(cx);
                                    cx.notify();
                                })
                                .ok();
                            }
                        })
                        .detach();
                    }),
                    Some(Box::new(cx.listener(|_, _, w, cx| {
                        let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    remember_dir(MediaKind::Audio, &p, true, cx);
                                    let val = Some(p.to_string_lossy().into_owned());
                                    if this.s.preview_audio != val {
                                        this.s.preview_audio = val;
                                        this.s.preview_audio_main_track = None;
                                    }
                                    this.refresh_media_probes(cx);
                                    cx.notify();
                                })
                                .ok();
                            }
                        })
                        .detach();
                    }))),
                    cx.listener(|this, _, _, cx| {
                        this.s.preview_audio = None;
                        this.s.preview_audio_main_track = None;
                        this.refresh_media_probes(cx);
                        cx.notify();
                    }),
                    cx,
                )
            })
            .into_any_element()
    }
}
