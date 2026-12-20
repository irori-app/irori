//! Compact popover button for editing a category's `CategoryLook::music` inside
//! `CategoriesDialog`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ExternalPaths, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::media_picker::{
    MediaKind, MusicCapsuleSpec, first_music_drop, pick_media_file, pick_music_folder,
    remember_dir, render_music_capsule,
};

fn set_category_music(cat: irori_services::CategoryRef, val: Option<String>, cx: &App) {
    let mut look = models(cx).library.read(cx).user.category_look(&cat);
    look.music = val;
    let (b, w) = (backend(cx), backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        if let Err(err) = b
            .spawn_blocking(move || w.userdata.set_category_look(&cat, look))
            .await
        {
            tracing::warn!(%err, "failed to save category music");
        }
    })
    .detach();
}

/// Compact popover button for editing a category's `CategoryLook::music` inside `CategoriesDialog`.
pub(crate) fn category_music_button(
    row_key: &str,
    category: irori_services::CategoryRef,
    cx: &App,
) -> AnyElement {
    let has_music = models(cx)
        .library
        .read(cx)
        .user
        .category_look(&category)
        .music
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let cat_for_pop = category.clone();
    gpui_kit::component::popover::Popover::new(SharedString::from(format!(
        "category-music-popover-{row_key}"
    )))
    .appearance(false)
    .anchor(gpui_kit::Anchor::BottomRight)
    .trigger(
        Button::new(SharedString::from(format!("cat-music-btn-{row_key}")))
            .ghost()
            .small()
            .rounded_full()
            .icon(IconName::Music)
            .tooltip(t("library.media.collection_music"))
            .when(has_music, |b| b.primary()),
    )
    .content(move |_, _, cx| {
        let cur = models(cx)
            .library
            .read(cx)
            .user
            .category_look(&cat_for_pop)
            .music;
        let (c1, c2, c3, c4) = (
            cat_for_pop.clone(),
            cat_for_pop.clone(),
            cat_for_pop.clone(),
            cat_for_pop.clone(),
        );
        let c = UiColors::of(cx);
        div()
            .w(rems(20.))
            .p_2()
            .rounded_xl()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(c.hairline)
            .shadow_lg()
            .child(
                render_music_capsule(
                    MusicCapsuleSpec {
                        id_prefix: "cat-pop-music",
                        path: cur.as_deref(),
                        track_count: None,
                        missing: false,
                    },
                    move |_, _, cx| {
                        let cat = c1.clone();
                        let fut =
                            pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                        cx.spawn(async move |cx| {
                            if let Some(p) = fut.await {
                                cx.update(|cx| {
                                    remember_dir(MediaKind::Audio, &p, false, cx);
                                    set_category_music(
                                        cat,
                                        Some(p.to_string_lossy().into_owned()),
                                        cx,
                                    );
                                });
                            }
                        })
                        .detach();
                    },
                    move |_, _, cx| {
                        let cat = c2.clone();
                        let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                        cx.spawn(async move |cx| {
                            if let Some(p) = fut.await {
                                cx.update(|cx| {
                                    remember_dir(MediaKind::Audio, &p, true, cx);
                                    set_category_music(
                                        cat,
                                        Some(p.to_string_lossy().into_owned()),
                                        cx,
                                    );
                                });
                            }
                        })
                        .detach();
                    },
                    move |_, _, cx| set_category_music(c3.clone(), None, cx),
                    cx,
                )
                .on_drop(move |paths: &ExternalPaths, _, cx| {
                    if let Some((path, is_dir)) = first_music_drop(paths.paths()) {
                        remember_dir(MediaKind::Audio, &path, is_dir, cx);
                        set_category_music(
                            c4.clone(),
                            Some(path.to_string_lossy().into_owned()),
                            cx,
                        );
                    }
                }),
            )
            .into_any_element()
    })
    .into_any_element()
}
