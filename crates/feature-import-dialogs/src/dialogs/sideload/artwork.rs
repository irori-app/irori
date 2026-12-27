//! SteamGridDB artwork lookup, picker integration, and live Library preview panel.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
#[cfg(test)]
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, BoxShadow, Context, Div, ElementId,
    Entity, Focusable as _, Hsla, Img, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, point, px, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::components::{ArtImage, Pill, PillTone, art_image, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;

use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent, ArtSource};
use crate::dialogs::{muted_xs, optional_text, text};

use super::SideloadDialog;
use super::helpers::*;

fn art_frame(
    has_art: bool,
    c: UiColors,
    border_strong: Hsla,
    target: ArtUrlTarget,
    cx: &mut Context<SideloadDialog>,
) -> Div {
    div()
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(rems(0.65))
        .bg(c.muted_bg)
        .border_1()
        .border_color(border_strong)
        .when(!has_art, |el| el.border_dashed())
        .hover(move |s| s.border_color(c.primary))
        .on_drop(
            cx.listener(move |this, paths: &gpui_kit::ExternalPaths, w, cx| {
                if let Some(path) = paths.paths().iter().find(|p| crate::dialogs::is_picture(p)) {
                    this.finish_browse(
                        SideloadDialog::art_input_fn(target),
                        std::future::ready(Some(path.clone())),
                        w,
                        cx,
                    );
                    cx.stop_propagation();
                }
            }),
        )
}

/// Sibling of the action buttons, so a file or URL click never opens search.
fn artwork_hit_area(
    flash: Option<u64>,
    target: ArtUrlTarget,
    cx: &mut Context<SideloadDialog>,
) -> impl IntoElement + use<> {
    let (id, kind) = match target {
        ArtUrlTarget::Cover => ("preview-find-cover", ArtKind::Cover),
        ArtUrlTarget::Background => ("preview-find-background", ArtKind::Background),
        ArtUrlTarget::Icon => ("preview-find-icon", ArtKind::Icon),
    };
    let c = UiColors::of(cx);
    let (base_border, accent) = (cx.theme().input, cx.theme().ring);
    let area = div()
        .id(id)
        .occlude()
        .debug_selector(move || id.into())
        .absolute()
        .inset_0()
        .cursor_pointer()
        .group(id)
        .flex()
        .items_center()
        .justify_center()
        .when(matches!(kind, ArtKind::Background), |el| {
            el.items_start().justify_end().p_2().pl(rems(5.5))
        })
        .hover(move |el| el.bg(c.bg.opacity(0.26)))
        .child(
            h_flex()
                .gap_1()
                .rounded_full()
                .bg(c.bg.opacity(0.91))
                .text_color(c.fg)
                .items_center()
                .p_2()
                .opacity(0.)
                .group_hover(id, |el| el.opacity(1.))
                .child(Icon::new(IconName::Pencil).small())
                .when(matches!(kind, ArtKind::Background), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .min_w_0()
                            .truncate()
                            .child(t("library.sideload.preview.change_background")),
                    )
                }),
        )
        .on_click(cx.listener(move |this, _, w, cx| {
            this.s.art_url_editor = None;
            this.find_art(kind, w, cx);
        }));
    match flash {
        Some(seq) => area
            .with_animation(
                ElementId::NamedInteger(format!("{id}-flash").into(), seq),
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
        None => area.into_any_element(),
    }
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
        if self.picker.is_none() {
            let images = [&self.cover, &self.background, &self.icon].map(|input| text(input, cx));
            for (draft, value) in self.draft_images.iter().zip(&images) {
                set_input(draft, value.clone(), window, cx);
            }
            self.original_media = Some(super::MediaSnapshot {
                icon_preview: self.icon_preview.clone(),
                images,
                video: self.s.preview_video.clone(),
                audio: self.s.preview_audio.clone(),
            });
        }
        self.media_expanded = false;
        self.s.art_url_editor = None;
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
            let slot = match kind {
                ArtKind::Background => 1,
                ArtKind::Icon => 2,
                _ => 0,
            };
            p.selection = Some(self.draft_images[slot].clone());
            if let Some(src) = initial_source {
                p.set_source(src, cx);
            }
            p
        });
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.s._picker_subscription = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, picker, ev: &ArtPickerEvent, w, cx| {
                if let ArtPickerEvent::Picked(url) = ev {
                    let index = match kind {
                        ArtKind::Background => 1,
                        ArtKind::Icon => 2,
                        _ => 0,
                    };
                    if kind == ArtKind::Icon {
                        this.icon_preview = picker
                            .read(cx)
                            .thumbnail_for(url)
                            .map(|thumb| (url.clone(), thumb));
                    }
                    set_input(&this.draft_images[index], url.clone(), w, cx);
                    this.s.art_url_editor = None;
                } else {
                    this.finish_art(false, w, cx);
                }
                cx.notify();
            },
        ));
        self.picker = Some(picker);
        cx.notify();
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

    fn icon_thumb(&self, url: &str) -> Option<&str> {
        self.icon_preview
            .as_ref()
            .filter(|(original, _)| original == url)
            .map(|(_, thumb)| thumb.as_str())
    }

    fn preview_image(
        &self,
        url: &str,
        width: u32,
        icon: bool,
        cx: &mut Context<Self>,
    ) -> Option<Img> {
        art_img(url, width, icon, cx).or_else(|| {
            if !icon {
                return None;
            }
            art_img(self.icon_thumb(url)?, width, true, cx)
        })
    }

    pub(super) fn resolve_icon_fallback(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let url = text(&self.icon, cx);
        if let Some(thumb) = self.icon_thumb(&url)
            && matches!(
                art_image(&url, physical_width(rems(4.), w), true, cx),
                ArtImage::Missing
            )
            && matches!(
                art_image(thumb, physical_width(rems(4.), w), true, cx),
                ArtImage::Ready(_)
            )
        {
            set_input(&self.icon, thumb.to_owned(), w, cx);
            self.icon_preview = None;
        }
    }

    fn preview_platform(&self, cx: &Context<Self>) -> SharedString {
        if self.s.emulated {
            self.selected_rom_system(cx)
                .and_then(|id| irori_engines::systems::get(&id))
                .map(|s| SharedString::from(s.short.clone()))
                .unwrap_or_else(|| t("library.sideload.platform.emulator"))
        } else if self.s.flatpak_mode {
            t("library.sideload.platform.flatpak")
        } else {
            platform_label(self.platform)
        }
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
                .and_then(|u| self.preview_image(u, physical_width(rems(w), window), alpha, cx))
        };
        let cover_img = load(&cover_url, 16., false, cx);
        let bg_img = load(&bg_url, 16., false, cx);

        let title_text = text(&self.title, cx);
        let title_empty = title_text.is_empty();
        let display_title: SharedString = if title_empty {
            t("library.sideload.preview.untitled")
        } else {
            title_text.into()
        };
        let platform_badge = self.preview_platform(cx);
        let (c, border_strong, active_fg) =
            (UiColors::of(cx), hairline_strong(cx), active_accent(cx));
        let hero = art_frame(has_bg, c, border_strong, ArtUrlTarget::Background, cx)
            .h(rems(9.5))
            .when_some(bg_img, |v, img| {
                v.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(img.size_full().object_fit(ObjectFit::Cover)),
                )
            })
            .child(div().absolute().inset_0().bg(c.bg.opacity(0.58)))
            .child(artwork_hit_area(
                self.find_online_flash,
                ArtUrlTarget::Background,
                cx,
            ))
            .child(
                h_flex()
                    .absolute()
                    .left_2()
                    .right_2()
                    .bottom_2()
                    .items_end()
                    .gap_2()
                    .child(
                        div().w(rems(4.8)).flex_shrink_0().child(
                            art_frame(has_cover, c, border_strong, ArtUrlTarget::Cover, cx)
                                .h(rems(7.2))
                                .child(art_content(
                                    cover_img,
                                    t("library.sideload.preview.cover"),
                                    false,
                                    c,
                                ))
                                .child(artwork_hit_area(
                                    self.find_online_flash,
                                    ArtUrlTarget::Cover,
                                    cx,
                                )),
                        ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .line_clamp(2)
                                    .child(display_title),
                            )
                            .child(h_flex().child(Pill::tonal(platform_badge, PillTone::Primary))),
                    ),
            );
        let strip = h_flex().gap_1p5().children(
            [
                (
                    ArtUrlTarget::Cover,
                    &cover_url,
                    "library.sideload.preview.cover",
                ),
                (
                    ArtUrlTarget::Background,
                    &bg_url,
                    "library.sideload.preview.background",
                ),
                (
                    ArtUrlTarget::Icon,
                    &icon_url,
                    "library.sideload.preview.icon",
                ),
            ]
            .into_iter()
            .map(|(target, url, key)| {
                let img = load(url, 4., target == ArtUrlTarget::Icon, cx);
                let thumb = if let Some(img) = img {
                    img.size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                } else {
                    Icon::new(if url.is_some() {
                        IconName::Image
                    } else {
                        IconName::Plus
                    })
                    .small()
                    .into_any_element()
                };
                let kind = match target {
                    ArtUrlTarget::Cover => ArtKind::Cover,
                    ArtUrlTarget::Background => ArtKind::Background,
                    ArtUrlTarget::Icon => ArtKind::Icon,
                };
                div().flex_1().min_w_0().child(
                    art_frame(url.is_some(), c, border_strong, target, cx)
                        .id(key)
                        .cursor_pointer()
                        .p_1()
                        .gap_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .h(rems(2.4))
                                .w_full()
                                .flex()
                                .justify_center()
                                .items_center()
                                .child(thumb),
                        )
                        .child(div().max_w_full().truncate().text_xs().child(t(key)))
                        .when(target == ArtUrlTarget::Icon, |v| {
                            v.debug_selector(|| "preview-find-icon".into())
                        })
                        .on_click(cx.listener(move |this, _, w, cx| this.find_art(kind, w, cx))),
                )
            })
            .collect::<Vec<_>>(),
        );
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
            .child(hero)
            .child(
                Button::new("sideload-media")
                    .ghost()
                    .w_full()
                    .icon(IconName::Image)
                    .label(t("library.sideload.studio"))
                    .on_click(cx.listener(|d, _, w, cx| d.find_art(ArtKind::Cover, w, cx))),
            )
            .child(strip)
            .children(self.render_extra_art_line(cx))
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
                cx.listener(|d, _, w, cx| {
                    let session = d.picker.clone();
                    let fut = pick_media_file(MediaKind::Video, t("library.media.pick_video"), cx);
                    cx.spawn_in(w, async move |this, cx| {
                        if let Some(p) = fut.await {
                            this.update_in(cx, |this, _, cx| {
                                if session.is_none() || this.picker != session {
                                    return;
                                }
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
                    cx.listener(|d, _, w, cx| {
                        let session = d.picker.clone();
                        let fut =
                            pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    if session.is_none() || this.picker != session {
                                        return;
                                    }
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
                    Some(Box::new(cx.listener(|d, _, w, cx| {
                        let session = d.picker.clone();
                        let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    if session.is_none() || this.picker != session {
                                        return;
                                    }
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

mod studio;
