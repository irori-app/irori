//! Grid drawer section visibility controls (`iroriUi.drawerHiddenSections`):
//! - [`DrawerSectionsPanel`]: compact `Match Game Page` | `Custom` inline panel
//!   in `Settings -> Appearance -> Game page` (zero extra chips while synced).
//! - [`open_drawer_sections_dialog`]: in-drawer customization modal with live
//!   chips and 1-click `Sync with Game Page`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window,
};
use irori_settings_schema::settings::{DrawerSection, UiPrefs, toggled_drawer_sections};
use irori_ui::components::{
    CapsuleBtn, CapsuleTab, CapsuleTabs, DetailChipItem, ModalShellSpec, detail_row_chip_group,
    label_with_tooltip, muted_xs, open_modal_shell,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

fn drawer_section_label(section: DrawerSection) -> SharedString {
    match section {
        DrawerSection::CompatBadges => t("ui.drawer_sections.compat_badges"),
        DrawerSection::Score => t("ui.drawer_sections.score"),
        DrawerSection::Rating => t("ui.drawer_sections.rating"),
        DrawerSection::Stats => t("ui.drawer_sections.stats"),
        DrawerSection::Achievements => t("ui.drawer_sections.achievements"),
        DrawerSection::HowLongToBeat => "HowLongToBeat".into(),
        DrawerSection::Notes => t("ui.drawer_sections.notes"),
        DrawerSection::Screenshots => t("ui.drawer_sections.screenshots"),
        DrawerSection::Overview => t("ui.drawer_sections.overview"),
        DrawerSection::News => t("ui.drawer_sections.news"),
        DrawerSection::Related => t("ui.drawer_sections.related"),
        DrawerSection::Links => t("ui.drawer_sections.links"),
    }
}

fn persist_drawer_sections(next: Option<Vec<String>>, cx: &mut App) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        let saver = b.clone();
        if let Err(e) = b
            .spawn_blocking(move || {
                saver
                    .settings
                    .update_app(|s| s.ui.drawer_hidden_sections = next);
            })
            .await
        {
            tracing::warn!("saving drawer section visibility failed: {e:#}");
        }
    })
    .detach();
}

fn effective_custom_base(ui: &UiPrefs) -> Vec<String> {
    ui.drawer_hidden_sections
        .clone()
        .unwrap_or_else(|| DrawerSection::snapshot_hidden(ui, &ui.hidden_detail_rows))
}

/// Inline Settings panel for `panel.drawer-sections` inside `Appearance -> Game page`.
/// Keeps the 12 section chips collapsed while synced (`None`) so default users
/// experience zero extra checkbox clutter.
pub struct DrawerSectionsPanel {
    _sub: Subscription,
}

impl DrawerSectionsPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for DrawerSectionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = models(cx).settings.read(cx).app.ui.clone();
        let is_custom = ui.drawer_hidden_sections.is_some();

        let mode_tabs = CapsuleTabs::new("drawer-sections-mode")
            .selected_index(usize::from(is_custom))
            .children([
                CapsuleTab::new(t("ui.drawer_sections.match_game_page"))
                    .debug_selector("drawer-sections-mode-sync"),
                CapsuleTab::new(t("ui.drawer_sections.custom"))
                    .debug_selector("drawer-sections-mode-custom"),
            ])
            .on_click(move |ix: &usize, _, cx| {
                if *ix == 0 {
                    persist_drawer_sections(None, cx);
                } else {
                    let current = models(cx).settings.read(cx).app.ui.clone();
                    if current.drawer_hidden_sections.is_none() {
                        let snap =
                            DrawerSection::snapshot_hidden(&current, &current.hidden_detail_rows);
                        persist_drawer_sections(Some(snap), cx);
                    }
                }
            });

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(label_with_tooltip(
                t("settings.field.panel_drawer_sections.label"),
                Some((
                    SharedString::new_static("panel.drawer-sections"),
                    t("settings.field.panel_drawer_sections.tip"),
                )),
                cx,
            ))
            .child(mode_tabs);

        let custom_body = ui.drawer_hidden_sections.as_ref().map(|hidden| {
            let items = DrawerSection::ALL
                .into_iter()
                .map(|section| {
                    let on = section.shown_in(hidden);
                    let current = hidden.clone();
                    DetailChipItem {
                        id: SharedString::from(format!("settings-drawer-section-{}", section.id())),
                        label: drawer_section_label(section),
                        active: on,
                        on_click: Box::new(move |_, _, cx| {
                            let next = toggled_drawer_sections(&current, section, !on);
                            persist_drawer_sections(Some(next), cx);
                        }),
                    }
                })
                .collect();

            v_flex()
                .w_full()
                .gap_2p5()
                .child(detail_row_chip_group(None, items, cx))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .flex_wrap()
                        .child(muted_xs(t("ui.drawer_sections.custom_hint"), cx))
                        .child(
                            gpui_kit::div()
                                .debug_selector(|| "settings-drawer-sections-sync".into())
                                .child(CapsuleBtn {
                                    icon: Some(IconName::RotateCcw),
                                    on_click: Some(Box::new(|_, _, cx| {
                                        persist_drawer_sections(None, cx);
                                    })),
                                    ..CapsuleBtn::ghost(
                                        "settings-drawer-sections-sync",
                                        t("ui.drawer_sections.sync_action"),
                                    )
                                }),
                        ),
                )
        });

        v_flex()
            .id("panel-drawer-sections")
            .debug_selector(|| "panel-drawer-sections".into())
            .w_full()
            .gap_3()
            .child(header)
            .children(custom_body)
    }
}

/// Open the in-drawer modal to customize Grid drawer sections or re-sync with
/// Game Page preferences in one click.
pub fn open_drawer_sections_dialog(window: &mut Window, cx: &mut App) {
    let dialog = cx.new(DrawerSectionsDialog::new);
    open_modal_shell(
        ModalShellSpec::new(t("ui.drawer_sections.title"), 29.0),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

struct DrawerSectionsDialog {
    _sub: Subscription,
}

impl DrawerSectionsDialog {
    fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }

    fn persist(&self, next: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let saver = b.clone();
            b.spawn_blocking(move || {
                saver
                    .settings
                    .update_app(|s| s.ui.drawer_hidden_sections = next);
            })
            .await
            .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await
                && let Err(err) = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.details.rows_failed")),
                        cx,
                    )
                })
            {
                tracing::debug!("push drawer-sections error notification failed: {err:#}");
            }
        })
        .detach();
    }
}

impl Render for DrawerSectionsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let ui = models(cx).settings.read(cx).app.ui.clone();
        let is_custom = ui.drawer_hidden_sections.is_some();

        let items = DrawerSection::ALL
            .into_iter()
            .map(|section| {
                let on = ui.drawer_section_shown(section, &ui.hidden_detail_rows);
                DetailChipItem {
                    id: SharedString::from(format!("drawer-section-{}", section.id())),
                    label: drawer_section_label(section),
                    active: on,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        let current = models(cx).settings.read(cx).app.ui.clone();
                        let base = effective_custom_base(&current);
                        let next = toggled_drawer_sections(&base, section, !on);
                        this.persist(Some(next), window, cx);
                    })),
                }
            })
            .collect();

        v_flex()
            .gap_4()
            .child(muted_xs(
                t(if is_custom {
                    "ui.drawer_sections.custom_hint"
                } else {
                    "ui.drawer_sections.synced_hint"
                }),
                cx,
            ))
            .child(detail_row_chip_group(None, items, cx))
            .child(
                h_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .children(is_custom.then(|| {
                                gpui_kit::div()
                                    .debug_selector(|| "drawer-sections-sync".into())
                                    .child(CapsuleBtn {
                                        icon: Some(IconName::RotateCcw),
                                        on_click: Some(Box::new(cx.listener(
                                            |this, _, window, cx| this.persist(None, window, cx),
                                        ))),
                                        ..CapsuleBtn::ghost(
                                            "drawer-sections-sync",
                                            t("ui.drawer_sections.sync_action"),
                                        )
                                    })
                            }))
                            .child(CapsuleBtn {
                                icon: Some(IconName::Settings2),
                                on_click: Some(Box::new(|_, window, cx| {
                                    window.close_dialog(cx);
                                    navigate(Route::Settings("appearance".into()), cx);
                                })),
                                ..CapsuleBtn::ghost(
                                    "drawer-sections-open-defaults",
                                    t("game.details.edit_defaults"),
                                )
                            }),
                    )
                    .child(CapsuleBtn {
                        on_click: Some(Box::new(|_, window, cx| window.close_dialog(cx))),
                        ..CapsuleBtn::primary("drawer-sections-done", t("game.details.done"))
                    }),
            )
    }
}
