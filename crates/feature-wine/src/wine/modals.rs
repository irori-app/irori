//! Styled confirmation modals (`Remove`, `Rollback`, `Trash`) and destructive
//! action handlers for the Wine & Proton manager.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::Event;
use irori_core_io::fs_guard;
use irori_runtime::manager::{self, Release};
use irori_services::prefixes::PrefixEntry;
use irori_settings_schema::AppSettings;
use irori_ui::components::{ModalShellSpec, PillTone, modal_footer, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::installed::shorten_home;
use super::{WineManagerView, release_is_default};
use crate::common::{notify_error, notify_success, notify_warning};
use crate::format;

pub(crate) struct WineConfirmSpec {
    pub id_prefix: &'static str,
    pub icon: IconName,
    pub title: SharedString,
    pub description: SharedString,
    pub detail: Option<SharedString>,
    pub confirm_label: SharedString,
    pub danger: bool,
}

/// Shared confirmation modal: semantic icon halo, description, optional monospace detail box,
/// and capsule footer buttons invoking `on_confirm` via `window.defer`.
pub(crate) fn open_wine_confirm_dialog(
    spec: WineConfirmSpec,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_confirm = Rc::new(on_confirm);
    let tone = if spec.danger {
        PillTone::Danger
    } else {
        PillTone::Primary
    };
    let shell_spec = ModalShellSpec {
        icon: Some((spec.icon, tone)),
        ..ModalShellSpec::new(spec.title, 27.5)
    };
    let (description, detail, id_prefix, icon, confirm_label, danger) = (
        spec.description,
        spec.detail,
        spec.id_prefix,
        spec.icon,
        spec.confirm_label,
        spec.danger,
    );
    open_modal_shell(
        shell_spec,
        Rc::new(move |_, cx| {
            let c = UiColors::of(cx);
            let (radius, mono) = (cx.theme().radius, cx.theme().mono_font_family.clone());
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(description.clone()),
                )
                .when_some(detail.clone(), |col, detail| {
                    col.child(
                        div()
                            .w_full()
                            .px_2p5()
                            .py_1p5()
                            .rounded(radius)
                            .bg(c.bg)
                            .border_1()
                            .border_color(c.hairline)
                            .font_family(mono)
                            .text_xs()
                            .text_color(c.fg)
                            .truncate()
                            .child(detail),
                    )
                })
                .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let cancel_sel: SharedString = format!("{id_prefix}-cancel").into();
            let confirm_sel: SharedString = format!("{id_prefix}-confirm").into();
            let cb = Rc::clone(&on_confirm);
            let cancel_btn = Button::new(ElementId::Name(cancel_sel.clone()))
                .debug_selector(move || cancel_sel.to_string())
                .ghost()
                .rounded_full()
                .label(t("manage.wine.cancel"))
                .on_click(|_, window, cx| window.close_dialog(cx));
            let confirm_btn = Button::new(ElementId::Name(confirm_sel.clone()))
                .debug_selector(move || confirm_sel.to_string())
                .rounded_full()
                .icon(icon)
                .label(confirm_label.clone())
                .map(|b| if danger { b.danger() } else { b.primary() })
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let cb = Rc::clone(&cb);
                    window.defer(cx, move |window, cx| cb(window, cx));
                });
            modal_footer(
                None,
                vec![
                    cancel_btn.into_any_element(),
                    confirm_btn.into_any_element(),
                ],
                cx,
            )
        })),
        window,
        cx,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrashPrefixOutcome {
    Trashed,
    AlreadyGone,
    NowInUse,
    TrashUnavailable,
}

/// Verify `path` is still an unused prefix, validate it against `fs_guard`, and
/// move it via `trash_fn`. Never falls back to permanent deletion on `Ok(false)`.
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
    Ok(if trash_fn(path)? {
        TrashPrefixOutcome::Trashed
    } else {
        TrashPrefixOutcome::TrashUnavailable
    })
}

fn release_detail(release: &Release) -> Option<SharedString> {
    let size = format::size(if release.disksize > 0 {
        release.disksize
    } else {
        release.downsize
    });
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
        let description = if release_is_default(&release, &default_bin) {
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

    fn finish_build_op(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        ok_msg: SharedString,
        err_msg: SharedString,
        reload_on_err: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let ok = result.is_ok();
                match result {
                    Ok(()) => notify_success(ok_msg, window, cx),
                    Err(e) => notify_error(err_msg, &e, window, cx),
                }
                if ok || reload_on_err {
                    this.reload_after_change(window, cx);
                }
            });
        })
        .detach();
    }

    fn remove(&mut self, release: Release, window: &mut Window, cx: &mut Context<Self>) {
        let (b, version) = (backend(cx), release.version.clone());
        let task = irori_ui::run(cx, async move {
            manager::remove(&release).await?;
            b.bus.emit(Event::WineVersionsChanged);
            Ok(())
        });
        self.finish_build_op(
            task,
            t_args("manage.wine.removed", &[("version", &version)]),
            t_args("manage.wine.remove_failed", &[("version", &version)]),
            true,
            window,
            cx,
        );
    }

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
            .map(|d| SharedString::from(shorten_home(d)));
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
                let name = version.clone();
                let _ = view.update(cx, |this, cx| {
                    let (b, target) = (backend(cx), name.clone());
                    let task = irori_ui::run(cx, async move { b.roll_back_build(&target).await });
                    this.finish_build_op(
                        task,
                        t_args("manage.updates.went_back", &[("name", &name)]),
                        t_args("manage.updates.go_back_failed", &[("name", &name)]),
                        false,
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    pub(super) fn confirm_trash_prefix(
        &self,
        name: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = WineConfirmSpec {
            id_prefix: "wine-prefix-trash",
            icon: IconName::Trash,
            title: t_args(
                "manage.wine.prefixes.trash_confirm.title",
                &[("name", &name)],
            ),
            description: t("manage.wine.prefixes.trash_confirm.description"),
            detail: Some(shorten_home(&path.display().to_string()).into()),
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
        let task = irori_ui::run(cx, async move {
            let (current, app) = (b.wine_prefixes().await, b.settings.app());
            irori_core::task::spawn_blocking(move || {
                trash_unused_prefix_checked(&path, &current, &app, irori_services::trash::trash)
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
