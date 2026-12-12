//! Styled confirmation modals (`Remove`, `Rollback`, `Trash`) and destructive
//! action handlers for the Wine & Proton manager.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::{AppSettings, Event, fs_guard};
use irori_runtime::manager::{self, Release};
use irori_services::prefixes::PrefixEntry;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use super::installed::shorten_home;
use super::{WineManagerView, release_is_default};
use crate::common::{PILL, notify_error, notify_success, notify_warning};
use crate::format;

pub(super) struct WineConfirmSpec {
    pub id_prefix: &'static str,
    pub icon: IconName,
    pub title: SharedString,
    pub description: SharedString,
    pub detail: Option<SharedString>,
    pub confirm_label: SharedString,
    pub danger: bool,
}

/// Shared confirmation modal matching Settings dialogs: semantic circular icon
/// halo, 1-sentence description, optional monospace detail box, and capsule
/// footer buttons.
pub(super) fn open_wine_confirm_dialog(
    spec: WineConfirmSpec,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_confirm = Rc::new(on_confirm);
    let width = window.rem_size() * 27.5;
    window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let tone = if spec.danger {
            theme.danger
        } else {
            theme.primary
        };
        let (fg, bg, muted_fg, radius, mono, hairline) = (
            theme.foreground,
            theme.background,
            theme.muted_foreground,
            theme.radius,
            theme.mono_font_family.clone(),
            hairline_color(cx),
        );
        let on_confirm = on_confirm.clone();
        let title_el = h_flex()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(rems(1.9))
                    .rounded_full()
                    .bg(tone.opacity(0.14))
                    .border_1()
                    .border_color(tone.opacity(0.35))
                    .child(Icon::new(spec.icon).small().text_color(tone)),
            )
            .child(spec.title.clone());
        let cancel_sel = format!("{}-cancel", spec.id_prefix);
        let confirm_sel = format!("{}-confirm", spec.id_prefix);
        let cancel_id = ElementId::Name(cancel_sel.clone().into());
        let confirm_id = ElementId::Name(confirm_sel.clone().into());
        let confirm_btn = Button::new(confirm_id)
            .debug_selector(move || confirm_sel.clone())
            .rounded(PILL)
            .icon(spec.icon)
            .label(spec.confirm_label.clone())
            .when(spec.danger, |b| b.danger())
            .when(!spec.danger, |b| b.primary())
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let cb = on_confirm.clone();
                window.defer(cx, move |window, cx| cb(window, cx));
            });
        dialog.title(title_el).w(width).child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_fg)
                        .child(spec.description.clone()),
                )
                .when_some(spec.detail.clone(), |col, detail| {
                    col.child(
                        div()
                            .w_full()
                            .px_2p5()
                            .py_1p5()
                            .rounded(radius)
                            .bg(bg)
                            .border_1()
                            .border_color(hairline)
                            .font_family(mono)
                            .text_xs()
                            .text_color(fg)
                            .truncate()
                            .child(detail),
                    )
                })
                .child(
                    DialogFooter::new()
                        .child(
                            Button::new(cancel_id)
                                .debug_selector(move || cancel_sel.clone())
                                .ghost()
                                .rounded(PILL)
                                .label(t("manage.wine.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(confirm_btn),
                )
                .into_any_element(),
        )
    });
}

/// Outcome of attempting to move an unused Wine prefix to the system Trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrashPrefixOutcome {
    Trashed,
    AlreadyGone,
    NowInUse,
    TrashUnavailable,
}

/// Verify `path` is still an unused prefix, validate it against `fs_guard`, and
/// move it via `trash_fn`. Never falls back to permanent deletion if `trash_fn`
/// returns `Ok(false)`.
pub(super) fn trash_unused_prefix_checked(
    path: &Path,
    current_prefixes: &[PrefixEntry],
    app: &AppSettings,
    trash_fn: impl FnOnce(&Path) -> Result<bool>,
) -> Result<TrashPrefixOutcome> {
    let Some(entry) = current_prefixes.iter().find(|e| e.path == path) else {
        return Ok(TrashPrefixOutcome::AlreadyGone);
    };
    if !entry.unused() {
        return Ok(TrashPrefixOutcome::NowInUse);
    }
    fs_guard::ensure_deletable(path, app)?;
    if trash_fn(path)? {
        Ok(TrashPrefixOutcome::Trashed)
    } else {
        Ok(TrashPrefixOutcome::TrashUnavailable)
    }
}

fn release_detail(release: &Release) -> Option<SharedString> {
    let size = if release.disksize > 0 {
        format::size(release.disksize)
    } else {
        format::size(release.downsize)
    };
    let path = release
        .install_dir
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(shorten_home);
    let text = [size, path]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    (!text.is_empty()).then(|| text.into())
}

impl WineManagerView {
    pub(super) fn confirm_remove(
        &mut self,
        release: Release,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_bin = models(cx)
            .settings
            .read(cx)
            .app
            .game
            .wine_version
            .bin
            .clone();
        let is_default = release_is_default(&release, &default_bin);
        let description = if is_default {
            t("manage.wine.remove_confirm.default_description")
        } else {
            t("manage.wine.remove_confirm.description")
        };
        let spec = WineConfirmSpec {
            id_prefix: "wine-remove",
            icon: IconName::Trash,
            title: t_args(
                "manage.wine.remove_confirm.title",
                &[("version", &release.version)],
            ),
            description,
            detail: release_detail(&release),
            confirm_label: t("manage.wine.remove_confirm.ok"),
            danger: true,
        };
        let view = cx.entity().downgrade();
        open_wine_confirm_dialog(
            spec,
            move |window, cx| {
                let release = release.clone();
                let _ = view.update(cx, |this, cx| this.remove(release, window, cx));
            },
            window,
            cx,
        );
    }

    fn remove(&mut self, release: Release, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let version = release.version.clone();
        let task = irori_ui::run(cx, async move {
            manager::remove(&release).await?;
            b.bus.emit(Event::WineVersionsChanged);
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => notify_success(
                        t_args("manage.wine.removed", &[("version", &version)]),
                        window,
                        cx,
                    ),
                    Err(e) => notify_error(
                        t_args("manage.wine.remove_failed", &[("version", &version)]),
                        &e,
                        window,
                        cx,
                    ),
                }
                this.reload_after_change(window, cx);
            });
        })
        .detach();
    }

    /// Ask, then restore the build replaced by the last in-place update of `version`.
    pub(super) fn confirm_rollback(
        &self,
        version: String,
        install_dir: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = install_dir
            .as_deref()
            .filter(|d| !d.is_empty())
            .map(shorten_home)
            .map(SharedString::from);
        let spec = WineConfirmSpec {
            id_prefix: "wine-rollback",
            icon: IconName::Undo2,
            title: t_args("manage.updates.go_back_title", &[("name", &version)]),
            description: t_args("manage.updates.go_back_description", &[("name", &version)]),
            detail,
            confirm_label: t("manage.updates.go_back"),
            danger: true,
        };
        let view = cx.entity().downgrade();
        open_wine_confirm_dialog(
            spec,
            move |window, cx| {
                let (b, name) = (backend(cx), version.clone());
                let task = irori_ui::run(cx, async move { b.roll_back_build(&name).await });
                let name = version.clone();
                let view = view.clone();
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = cx.update(|window, cx| match result {
                            Ok(()) => {
                                notify_success(
                                    t_args("manage.updates.went_back", &[("name", &name)]),
                                    window,
                                    cx,
                                );
                                let _ = view
                                    .update(cx, |this, cx| this.reload_after_change(window, cx));
                            }
                            Err(e) => notify_error(
                                t_args("manage.updates.go_back_failed", &[("name", &name)]),
                                &e,
                                window,
                                cx,
                            ),
                        });
                    })
                    .detach();
            },
            window,
            cx,
        );
    }

    /// Ask, then safely move an unused prefix to the system Trash.
    pub(super) fn confirm_trash_prefix(
        &self,
        name: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display_path = shorten_home(&path.display().to_string());
        let spec = WineConfirmSpec {
            id_prefix: "wine-prefix-trash",
            icon: IconName::Trash,
            title: t_args(
                "manage.wine.prefixes.trash_confirm.title",
                &[("name", &name)],
            ),
            description: t("manage.wine.prefixes.trash_confirm.description"),
            detail: Some(display_path.into()),
            confirm_label: t("manage.wine.prefixes.trash_confirm.ok"),
            danger: true,
        };
        let view = cx.entity().downgrade();
        open_wine_confirm_dialog(
            spec,
            move |window, cx| {
                let (name, path) = (name.clone(), path.clone());
                let _ = view.update(cx, |this, cx| this.trash_prefix(name, path, window, cx));
            },
            window,
            cx,
        );
    }

    fn trash_prefix(
        &mut self,
        name: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let target = path.clone();
        let task = irori_ui::run(cx, async move {
            let current = b.wine_prefixes().await;
            let app = b.settings.app();
            irori_core::task::spawn_blocking(move || {
                trash_unused_prefix_checked(&target, &current, &app, irori_services::trash::trash)
            })
            .await?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(TrashPrefixOutcome::Trashed) => notify_success(
                        t_args("manage.wine.prefixes.trashed", &[("name", &name)]),
                        window,
                        cx,
                    ),
                    Ok(TrashPrefixOutcome::AlreadyGone) => {}
                    Ok(TrashPrefixOutcome::NowInUse) => notify_warning(
                        t_args("manage.wine.prefixes.trash_now_in_use", &[("name", &name)]),
                        window,
                        cx,
                    ),
                    Ok(TrashPrefixOutcome::TrashUnavailable) => notify_warning(
                        t_args("manage.wine.prefixes.trash_unavailable", &[("name", &name)]),
                        window,
                        cx,
                    ),
                    Err(e) => notify_error(
                        t_args("manage.wine.prefixes.trash_failed", &[("name", &name)]),
                        &e,
                        window,
                        cx,
                    ),
                }
                this.load_prefixes(window, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{GameId, Runner};

    fn unused_entry(path: PathBuf) -> PrefixEntry {
        PrefixEntry {
            path,
            games: Vec::new(),
            former: Vec::new(),
            is_default: false,
            is_launcher: false,
        }
    }

    #[test]
    fn trash_guard_rejects_prefix_that_became_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let pfx = dir.path().join("irori-test/prefixes/game-a");
        std::fs::create_dir_all(&pfx).unwrap();
        let mut entry = unused_entry(pfx.clone());
        entry
            .games
            .push((GameId::new(Runner::Gog, "1"), "Hades".into()));
        let mut called = false;
        let outcome = trash_unused_prefix_checked(&pfx, &[entry], &AppSettings::default(), |_| {
            called = true;
            Ok(true)
        })
        .unwrap();
        assert_eq!(outcome, TrashPrefixOutcome::NowInUse);
        assert!(!called);
    }

    #[test]
    fn trash_guard_rejects_protected_paths_before_calling_trash() {
        let protected = PathBuf::from("/");
        let entry = unused_entry(protected.clone());
        let mut called = false;
        let err =
            trash_unused_prefix_checked(&protected, &[entry], &AppSettings::default(), |_| {
                called = true;
                Ok(true)
            });
        assert!(err.is_err());
        assert!(!called);
    }

    #[test]
    fn trash_guard_reports_unavailable_without_deleting_on_ok_false() {
        let dir = tempfile::tempdir().unwrap();
        let pfx = dir.path().join("deep/prefixes/old-test");
        std::fs::create_dir_all(&pfx).unwrap();
        let entry = unused_entry(pfx.clone());
        let outcome =
            trash_unused_prefix_checked(&pfx, &[entry], &AppSettings::default(), |_| Ok(false))
                .unwrap();
        assert_eq!(outcome, TrashPrefixOutcome::TrashUnavailable);
        assert!(
            pfx.exists(),
            "prefix must stay untouched when trash returns Ok(false)"
        );
    }

    #[test]
    fn trash_guard_returns_already_gone_when_missing_from_fresh_scan() {
        let pfx = PathBuf::from("/tmp/nonexistent/prefixes/gone");
        let outcome = trash_unused_prefix_checked(&pfx, &[], &AppSettings::default(), |_| {
            panic!("trash must not run when prefix disappeared")
        })
        .unwrap();
        assert_eq!(outcome, TrashPrefixOutcome::AlreadyGone);
    }

    #[test]
    fn trash_guard_trashes_unused_deletable_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let pfx = dir.path().join("deep/prefixes/old-unused");
        std::fs::create_dir_all(&pfx).unwrap();
        let entry = unused_entry(pfx.clone());
        let mut trashed_path = None;
        let outcome = trash_unused_prefix_checked(&pfx, &[entry], &AppSettings::default(), |p| {
            trashed_path = Some(p.to_path_buf());
            Ok(true)
        })
        .unwrap();
        assert_eq!(outcome, TrashPrefixOutcome::Trashed);
        assert_eq!(trashed_path.as_deref(), Some(pfx.as_path()));
    }
}
