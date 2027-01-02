//! Compact popover button for editing a category's `CategoryLook::music` inside
//! `CategoriesDialog`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ExternalPaths, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, Styled as _, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::media_picker::{
    MediaKind, MusicCapsuleSpec, first_music_drop, pick_media_file, pick_music_folder,
    remember_dir, render_music_capsule,
};
use super::muted_xs;

/// Shared music capsule with file picker, folder picker, clear button, and
/// drag-and-drop wiring (used by collection, smart, and category popovers).
pub(crate) fn music_capsule_with_pickers(
    spec: MusicCapsuleSpec<'_>,
    stop_audition_on_clear: bool,
    on_set: Rc<dyn Fn(Option<String>, &mut App)>,
    cx: &App,
) -> Stateful<Div> {
    let (s1, s2, s3, s4) = (
        Rc::clone(&on_set),
        Rc::clone(&on_set),
        Rc::clone(&on_set),
        on_set,
    );
    render_music_capsule(
        spec,
        move |_, _, cx| {
            let cb = Rc::clone(&s1);
            let fut = pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
            cx.spawn(async move |cx| {
                if let Some(p) = fut.await {
                    cx.update(|cx| {
                        remember_dir(MediaKind::Audio, &p, false, cx);
                        cb(Some(p.to_string_lossy().into_owned()), cx);
                    });
                }
            })
            .detach();
        },
        move |_, _, cx| {
            let cb = Rc::clone(&s2);
            let fut = pick_music_folder(t("library.media.pick_folder"), cx);
            cx.spawn(async move |cx| {
                if let Some(p) = fut.await {
                    cx.update(|cx| {
                        remember_dir(MediaKind::Audio, &p, true, cx);
                        cb(Some(p.to_string_lossy().into_owned()), cx);
                    });
                }
            })
            .detach();
        },
        move |_, _, cx| {
            if stop_audition_on_clear {
                irori_ui::ambient_media::stop_audition(cx);
            }
            s3(None, cx);
        },
        cx,
    )
    .on_drop(move |paths: &ExternalPaths, _, cx| {
        if let Some((path, is_dir)) = first_music_drop(paths.paths()) {
            remember_dir(MediaKind::Audio, &path, is_dir, cx);
            s4(Some(path.to_string_lossy().into_owned()), cx);
        }
    })
}

pub(crate) fn labeled_music_section(
    spec: MusicCapsuleSpec<'_>,
    on_set: Rc<dyn Fn(Option<String>, &mut App)>,
    cx: &App,
) -> Div {
    v_flex()
        .w_full()
        .gap_1()
        .child(muted_xs(t("library.media.collection_music"), cx))
        .child(music_capsule_with_pickers(spec, true, on_set, cx))
}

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
        let cat = cat_for_pop.clone();
        let c = UiColors::of(cx);
        div()
            .w(rems(20.))
            .p_2()
            .rounded_xl()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(c.hairline)
            .shadow_lg()
            .child(music_capsule_with_pickers(
                MusicCapsuleSpec {
                    id_prefix: "cat-pop-music",
                    path: cur.as_deref(),
                    track_count: None,
                    missing: false,
                },
                false,
                Rc::new(move |val, cx| set_category_music(cat.clone(), val, cx)),
                cx,
            ))
            .into_any_element()
    })
    .into_any_element()
}
