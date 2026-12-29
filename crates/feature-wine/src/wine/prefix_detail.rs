//! Detail page for a single managed or discovered Wine/Proton prefix
//! (`Route::WinePrefix(PathBuf)`): responsive header, Games & Tools, Settings
//! (3-layer prefix overrides), Tools, Linked folders, and Backups.

mod backups_section;
mod games_section;
mod links_section;
mod settings_section;
mod tools_section;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window,
    div, rems,
};
use irori_core::WineInstallation;
use irori_core::util::format_bytes;
use irori_services_prefixes::{DeletePrefixOutcome, PrefixDetail, PrefixServiceExt as _};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use super::clone_prefix_modal::open_clone_prefix_modal;
use super::installed::shorten_home;
use super::modals::{WineConfirmSpec, open_wine_confirm_dialog};
use super::ui::{PillTone, circle_halo, danger_ghost_button, muted_xs, pill, pill_btn};
use crate::common::{notify_error, notify_success, notify_warning};

const TWO_COL_MIN_REM: f32 = 66.0;
const MAX_CONTENT_REM: f32 = 76.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BuildChoice {
    pub value: SharedString,
    pub title: SharedString,
}

impl SelectItem for BuildChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// Full management workspace for one Wine/Proton prefix (`Route::WinePrefix`).
pub struct PrefixDetailView {
    focus: FocusHandle,
    pub(super) path: PathBuf,
    pub(super) detail: Option<PrefixDetail>,
    pub(super) loading: bool,
    pub(super) error: Option<SharedString>,
    pub(super) renaming: bool,
    pub(super) rename_input: Entity<InputState>,
    pub(super) wine_select: Entity<SelectState<Vec<BuildChoice>>>,
    pub(super) wines: Vec<WineInstallation>,
    pub(super) env_key_input: Entity<InputState>,
    pub(super) env_val_input: Entity<InputState>,
    pub(super) dll_name_input: Entity<InputState>,
    pub(super) dll_mode_input: Entity<InputState>,
    pub(super) link_rel_input: Entity<InputState>,
    pub(super) link_target_input: Entity<InputState>,
    pub(super) adding_link: bool,
    pub(super) tool_busy: Option<SharedString>,
    load_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Focusable for PrefixDetailView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PrefixDetailView {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let focus = cx.focus_handle();
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let wine_select =
            cx.new(|cx| SelectState::new(Vec::<BuildChoice>::new(), None, window, cx));
        let env_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.env_key_placeholder"))
        });
        let env_val_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.env_val_placeholder"))
        });
        let dll_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.dll_name_placeholder"))
        });
        let dll_mode_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.dll_mode_placeholder"))
        });
        let link_rel_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.link_rel_placeholder"))
        });
        let link_target_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.prefixes.detail.link_target_placeholder"))
        });

        let m = models(cx).clone();
        let subs = vec![
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
            cx.observe_in(&m.library, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
            cx.subscribe_in(&rename_input, window, |this, _, e, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.commit_rename(window, cx);
                }
            }),
            cx.subscribe_in(
                &wine_select,
                window,
                |this, _, e: &SelectEvent<Vec<BuildChoice>>, window, cx| {
                    let SelectEvent::Confirm(val) = e;
                    this.select_prefix_wine(val.as_deref(), window, cx);
                },
            ),
        ];

        let mut this = Self {
            focus,
            path,
            detail: None,
            loading: true,
            error: None,
            renaming: false,
            rename_input,
            wine_select,
            wines: Vec::new(),
            env_key_input,
            env_val_input,
            dll_name_input,
            dll_mode_input,
            link_rel_input,
            link_target_input,
            adding_link: false,
            tool_busy: None,
            load_task: None,
            _subs: subs,
        };
        this.load_builds(window, cx);
        this.reload(window, cx);
        this
    }

    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let path = self.path.clone();
        let task = irori_ui::run(cx, async move { b.prefix_detail(&path).await });
        self.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match res {
                    Ok(detail) => {
                        this.error = None;
                        this.sync_wine_select_value(&detail, window, cx);
                        this.detail = Some(detail);
                    }
                    Err(e) => {
                        this.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("prefix detail closed before load finished: {e:#}");
            }
        }));
    }

    fn load_builds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = models(cx).settings.read(cx).app.clone();
        let default_name = app.game.wine_version.name.clone();
        let task = irori_ui::run(cx, async move {
            Ok(irori_runtime::wine_installations_with_sources(&app).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let default_lbl = if default_name.is_empty() {
                    t("ui.wine.default")
                } else {
                    t_args("ui.wine.default_named", &[("name", &default_name)])
                };
                let mut items = vec![BuildChoice {
                    value: SharedString::default(),
                    title: default_lbl,
                }];
                let mut wines = Vec::with_capacity(found.len());
                for (w, src) in found {
                    items.push(BuildChoice {
                        value: w.bin.clone().into(),
                        title: irori_ui::wine_choice::build_label(&w, src),
                    });
                    wines.push(w);
                }
                this.wines = wines;
                this.wine_select.update(cx, |sel, cx| {
                    sel.set_items(items, window, cx);
                });
                if let Some(detail) = this.detail.clone() {
                    this.sync_wine_select_value(&detail, window, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("prefix detail closed before wine builds loaded: {e:#}");
            }
        })
        .detach();
    }

    fn sync_wine_select_value(
        &self,
        detail: &PrefixDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pinned_bin = detail
            .prefix_overrides
            .0
            .get("wineVersion")
            .and_then(|v| v.get("bin"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let idx = if pinned_bin.is_empty() {
            0
        } else {
            self.wines
                .iter()
                .position(|w| w.bin == pinned_bin)
                .map_or(0, |i| i + 1)
        };
        self.wine_select.update(cx, |sel, cx| {
            sel.set_selected_index(Some(IndexPath::default().row(idx)), window, cx);
        });
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(detail) = &self.detail {
            let name = detail.name.clone();
            self.rename_input.update(cx, |s, cx| {
                s.set_value(name, window, cx);
                s.focus(window, cx);
            });
            self.renaming = true;
            cx.notify();
        }
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.renaming {
            self.renaming = false;
            cx.notify();
        }
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.rename_input.read(cx).value().trim().to_string();
        if next.is_empty() {
            self.renaming = false;
            cx.notify();
            return;
        }
        let b = backend(cx);
        match b.rename_prefix(&self.path, &next) {
            Ok(rec) => {
                self.renaming = false;
                notify_success(
                    t_args(
                        "manage.wine.prefixes.detail.renamed",
                        &[("name", &rec.name)],
                    ),
                    window,
                    cx,
                );
                self.reload(window, cx);
            }
            Err(e) => notify_error(
                t("manage.wine.prefixes.detail.rename_failed"),
                &e,
                window,
                cx,
            ),
        }
    }

    fn confirm_delete(&self, detail: &PrefixDetail, window: &mut Window, cx: &mut Context<Self>) {
        let linked: Vec<String> = detail.games.iter().map(|(_, t)| t.clone()).collect();
        let description = if linked.is_empty() {
            t("manage.wine.prefixes.trash_confirm.description")
        } else {
            t_args(
                "manage.wine.prefixes.detail.delete_linked_warning",
                &[("games", &linked.join(", "))],
            )
        };
        let spec = WineConfirmSpec {
            id_prefix: "prefix-detail-delete",
            icon: IconName::Trash,
            title: t_args(
                "manage.wine.prefixes.trash_confirm.title",
                &[("name", &detail.name)],
            ),
            description,
            detail: Some(shorten_home(&detail.path.display().to_string()).into()),
            confirm_label: t("manage.wine.prefixes.trash_confirm.ok"),
            danger: true,
        };
        let path = detail.path.clone();
        let name = detail.name.clone();
        let has_games = !linked.is_empty();
        open_wine_confirm_dialog(
            spec,
            move |window, cx| {
                let b = backend(cx);
                let p = path.clone();
                let n = name.clone();
                let task = irori_ui::run(
                    cx,
                    async move { b.delete_prefix(&p, true, has_games).await },
                );
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        if let Err(e) = cx.update(|window, cx| match res {
                            Ok(DeletePrefixOutcome::Trashed | DeletePrefixOutcome::Deleted) => {
                                notify_success(
                                    t_args("manage.wine.prefixes.trashed", &[("name", &n)]),
                                    window,
                                    cx,
                                );
                                navigate(Route::WineManager, cx);
                            }
                            Ok(DeletePrefixOutcome::AlreadyGone) => {
                                navigate(Route::WineManager, cx)
                            }
                            Ok(DeletePrefixOutcome::TrashUnavailable) => notify_warning(
                                t_args("manage.wine.prefixes.trash_unavailable", &[("name", &n)]),
                                window,
                                cx,
                            ),
                            Ok(DeletePrefixOutcome::RefusedLinkedGames(_)) => notify_warning(
                                t_args("manage.wine.prefixes.trash_now_in_use", &[("name", &n)]),
                                window,
                                cx,
                            ),
                            Err(e) => notify_error(
                                t_args("manage.wine.prefixes.trash_failed", &[("name", &n)]),
                                &e,
                                window,
                                cx,
                            ),
                        }) {
                            tracing::debug!("window closed after delete prefix: {e:#}");
                        }
                    })
                    .detach();
            },
            window,
            cx,
        );
    }

    fn render_header(&self, detail: &PrefixDetail, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let full_path = detail.path.display().to_string();
        let open_path = detail.path.clone();
        let clone_path = detail.path.clone();
        let clone_name = detail.name.clone();
        let del_detail = detail.clone();

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .px_6()
            .py_4()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("prefix-detail-back")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::ArrowLeft)
                            .tooltip(t("manage.wine.prefixes.detail.back"))
                            .on_click(|_, _, cx| navigate(Route::WineManager, cx)),
                    )
                    .child(circle_halo(
                        IconName::Folder,
                        Some(PillTone::Primary),
                        rems(2.2),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(if self.renaming {
                                h_flex()
                                    .debug_selector(|| "prefix-rename-inline".into())
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(rems(18.))
                                            .px_2p5()
                                            .rounded_full()
                                            .bg(c.secondary.opacity(0.6))
                                            .border_1()
                                            .border_color(c.hairline)
                                            .child(
                                                Input::new(&self.rename_input).appearance(false),
                                            ),
                                    )
                                    .child(
                                        pill_btn(
                                            "prefix-rename-save",
                                            t("manage.wine.prefixes.detail.save"),
                                        )
                                        .primary()
                                        .on_click(
                                            cx.listener(|this, _, w, cx| {
                                                this.commit_rename(w, cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        pill_btn("prefix-rename-cancel", t("manage.wine.cancel"))
                                            .ghost()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_rename(cx);
                                            })),
                                    )
                                    .into_any_element()
                            } else {
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_semibold()
                                            .truncate()
                                            .child(detail.name.clone()),
                                    )
                                    .when_some(detail.arch.clone(), |r, arch| {
                                        r.child(pill(arch.into(), PillTone::Neutral, false, cx))
                                    })
                                    .child(pill(
                                        format_bytes(detail.disk_bytes).into(),
                                        PillTone::Info,
                                        false,
                                        cx,
                                    ))
                                    .when(detail.is_default, |r| {
                                        r.child(pill(
                                            t("manage.wine.prefixes.default"),
                                            PillTone::Primary,
                                            false,
                                            cx,
                                        ))
                                    })
                                    .when(detail.wineserver_running, |r| {
                                        r.child(pill(
                                            t("manage.wine.prefixes.detail.running"),
                                            PillTone::Success,
                                            true,
                                            cx,
                                        ))
                                    })
                                    .into_any_element()
                            })
                            .child(muted_xs(shorten_home(&full_path), cx).font_family(mono)),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .flex_wrap()
                    .child(
                        pill_btn(
                            "prefix-detail-rename",
                            t("manage.wine.prefixes.detail.rename"),
                        )
                        .ghost()
                        .icon(IconName::Pencil)
                        .on_click(cx.listener(|this, _, w, cx| this.start_rename(w, cx))),
                    )
                    .child(
                        pill_btn("prefix-detail-open", t("manage.wine.prefixes.open_folder"))
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .on_click(move |_, _, cx| cx.open_with_system(&open_path)),
                    )
                    .when(!cfg!(windows), |row| {
                        row.child(
                            pill_btn(
                                "prefix-detail-clone",
                                t("manage.wine.prefixes.clone.action"),
                            )
                            .outline()
                            .icon(IconName::Copy)
                            .on_click(move |_, w, cx| {
                                open_clone_prefix_modal(
                                    clone_path.clone(),
                                    clone_name.clone(),
                                    w,
                                    cx,
                                );
                            }),
                        )
                    })
                    .when(!detail.is_launcher, |row| {
                        row.child(
                            danger_ghost_button("prefix-detail-delete", cx)
                                .icon(IconName::Trash)
                                .label(t("manage.wine.prefixes.trash"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.confirm_delete(&del_detail, w, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for PrefixDetailView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus, window, cx);
        let c = UiColors::of(cx);
        let vis = visible_size(window);
        let two_col = vis.width / window.rem_size() >= TWO_COL_MIN_REM;

        let content: gpui_kit::AnyElement = if self.loading && self.detail.is_none() {
            h_flex()
                .w_full()
                .p_8()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(c.muted)
                .child(Spinner::new().small())
                .child(t("manage.wine.prefixes.loading"))
                .into_any_element()
        } else if let Some(detail) = self.detail.clone() {
            let left_col = v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .child(self.render_games_section(&detail, cx))
                .child(self.render_settings_section(&detail, cx));
            let right_col = v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .child(self.render_tools_section(&detail, cx))
                .child(self.render_links_section(&detail, cx))
                .child(self.render_backups_section(&detail, cx));

            use irori_ui::pack_theme::{scene, scenes::Dashboard};
            let plan = Dashboard::resolve(
                scene::desktop("desktop.wine-prefix", cx),
                scene::facts(window),
                scene::safety(window, cx),
                false,
                1.,
            );
            let accent = cx.theme().primary;
            let games = scene::animate(
                left_col.into_any_element(),
                "prefix-games",
                plan.summary,
                accent,
                true,
            );
            let tools = scene::animate(
                right_col.into_any_element(),
                "prefix-tools",
                plan.rows,
                accent,
                true,
            );
            let grid = irori_ui::components::panels::panel_pair(
                plan.rows_first,
                plan.gap,
                plan.split.unwrap_or(two_col),
                games,
                tools,
            )
            .max_w(rems(if plan.split.unwrap_or(two_col) {
                MAX_CONTENT_REM
            } else {
                52.
            }))
            .mx_auto();
            v_flex()
                .w_full()
                .flex_1()
                .min_h_0()
                .child(self.render_header(&detail, cx))
                .child(
                    div()
                        .id("prefix-detail-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .p_6()
                        .child(grid),
                )
                .into_any_element()
        } else {
            v_flex()
                .p_6()
                .gap_3()
                .child(
                    div().text_sm().text_color(c.danger).child(
                        self.error
                            .clone()
                            .unwrap_or_else(|| t("manage.wine.prefixes.detail.not_found")),
                    ),
                )
                .child(
                    pill_btn(
                        "prefix-detail-err-back",
                        t("manage.wine.prefixes.detail.back"),
                    )
                    .outline()
                    .on_click(|_, _, cx| navigate(Route::WineManager, cx)),
                )
                .into_any_element()
        };

        v_flex()
            .id("prefix-detail-view")
            .track_focus(&self.focus)
            .when(self.renaming, |el| {
                el.capture_key_down(cx.listener(|this, ev: &gpui_kit::KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        this.cancel_rename(cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .size_full()
            .min_h_0()
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn test_backend() -> irori_services::Backend {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            irori_core::Paths::init(irori_core::Paths::under(&root));
            root
        });
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
    }

    #[gpui_kit::test]
    fn dll_mode_starts_empty_and_escape_cancels_inline_rename(cx: &mut gpui_kit::TestAppContext) {
        cx.executor().allow_parking();
        let backend = test_backend();
        let dir = tempfile::tempdir().expect("prefix dir");
        let prefix_path = dir.path().join("blood-west");
        std::fs::create_dir_all(prefix_path.join("drive_c")).expect("drive_c");
        std::fs::write(
            prefix_path.join("system.reg"),
            "WINE REGISTRY Version 2\n#arch=win64\n",
        )
        .expect("system.reg");
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            crate::i18n::register();
        });
        let (handle, view) = cx.update(|cx| {
            let opts = gpui_kit::WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                    gpui_kit::Bounds::centered(
                        None,
                        gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(600.)),
                        cx,
                    ),
                )),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, move |w, cx| {
                cx.new(|cx| PrefixDetailView::new(prefix_path, w, cx))
            })
            .expect("open prefix detail window")
        });
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        for _ in 0..200 {
            vcx.run_until_parked();
            vcx.update(|w, cx| {
                w.activate_window();
                w.refresh();
                let _ = w.draw(cx);
            });
            if vcx.read(|cx| view.read(cx).detail.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(vcx.read(|cx| view.read(cx).detail.is_some()));

        vcx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert_eq!(
                    v.dll_mode_input.read(cx).value().as_str(),
                    "",
                    "DLL mode input must use placeholder instead of prefilled literal n,b"
                );
                v.start_rename(w, cx);
            });
            w.refresh();
            let _ = w.draw(cx);
        });
        assert!(vcx.read(|cx| view.read(cx).renaming));

        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(
            !vcx.read(|cx| view.read(cx).renaming),
            "Escape must cancel inline prefix rename"
        );
    }
}
