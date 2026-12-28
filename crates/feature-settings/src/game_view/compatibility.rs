//! Shared destination and navigation for the three compatibility pages.
use super::{GameSettingsView, tools::Tool};
use crate::widgets::{group_panel, muted};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
use irori_core::Runner;
use irori_services::games::PrefixComponents as _;
use irori_services_backups::{BackupsServiceExt as _, PrefixSnapshot};
use irori_ui::{UiColors, backend, i18n::t};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Destination {
    pub path: Option<PathBuf>,
    pub copies: Vec<PrefixSnapshot>,
    pub error: Option<String>,
    pub busy: bool,
    generation: u64,
    installed: Vec<String>,
    launcher: bool,
    tricks: bool,
}

pub(super) fn panel(
    icon: IconName,
    label: &'static str,
    cx: &Context<GameSettingsView>,
) -> gpui_kit::Div {
    let c = UiColors::of(cx);
    group_panel(cx).rounded_xl().child(
        h_flex()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(c.bg)
                    .child(Icon::new(icon).small()),
            )
            .child(div().font_semibold().child(t(label))),
    )
}

impl GameSettingsView {
    pub(super) fn refresh_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        self.destination.generation += 1;
        let generation = self.destination.generation;
        self.destination.path = None;
        self.destination.error = None;
        self.destination.copies.clear();
        let task = irori_ui::run(cx, async move {
            let path = b.component_prefix(&id)?;
            let steam = id.runner == Runner::Steam;
            let tricks = !steam || irori_runtime::protontricks::command().is_some();
            let launcher = !steam || irori_runtime::protontricks::launch_command().is_some();
            let copies = b.list_prefix_snapshots(&path).await;
            let installed = irori_runtime::tools::checked_winetricks_log(&path).await;
            Ok((path, copies, installed, tricks, launcher))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let d = &mut this.destination;
                if generation != d.generation {
                    return;
                }
                match result {
                    Err(e) => d.error = Some(format!("{e:#}")),
                    Ok((path, copies, installed, tricks, launcher)) => {
                        d.path = Some(path);
                        d.copies = copies;
                        d.tricks = tricks;
                        d.launcher = launcher;
                        d.installed.clear();
                        match installed {
                            Ok(items) => d.installed = items,
                            Err(e) => d.error = Some(format!("{e:#}")),
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn compat_link(
        &self,
        tab: &'static str,
        label: &'static str,
        icon: IconName,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(tab)
            .outline()
            .rounded_lg()
            .w_full()
            .icon(icon)
            .label(t(label))
            .on_click(cx.listener(move |this, _, w, cx| this.set_active_subtab(tab, w, cx)))
    }

    pub(super) fn destination_card(&self, tools: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let steam = self.id.runner == Runner::Steam;
        let d = &self.destination;
        let mut body = v_flex().gap_2().p_3();
        if let Some(path) = &d.path {
            body = body
                .child(div().text_sm().child(if steam {
                    format!("Steam · AppID {}", self.id.app_name)
                } else {
                    "Wine".to_owned()
                }))
                .child(muted(path.display().to_string(), cx).text_xs());
        }
        if let Some(error) = &d.error {
            body = body.child(muted(error.clone(), cx));
        }
        if d.path.is_none() {
            return panel(IconName::FolderOpen, "settings.tools.group.prefix", cx).child(
                body.child(
                    Button::new("detect-prefix")
                        .outline()
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, w, cx| this.refresh_destination(w, cx))),
                ),
            );
        }
        if steam && tools && (!d.tricks || !d.launcher) {
            body = body.child(muted(t("settings.compat.missing_tool"), cx));
        }
        let mut grid = h_flex().flex_wrap().gap_2();
        for (i, (tool, label, icon)) in [
            (
                None,
                t("settings.tools.open_prefix.label"),
                IconName::FolderOpen,
            ),
            (
                Some(Tool::RunExe),
                t("settings.tools.run_exe.label"),
                IconName::Play,
            ),
            (Some(Tool::Winecfg), "Winecfg".into(), IconName::Wrench),
            (Some(Tool::Regedit), "Regedit".into(), IconName::FileBraces),
            (
                Some(Tool::Winetricks),
                if steam {
                    t("settings.compat.open_protontricks")
                } else {
                    t("settings.tools.winetricks.action")
                },
                IconName::Package,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !tools && i > 0 && i < 4 {
                continue;
            }
            let disabled = match tool {
                None => false,
                Some(Tool::RunExe) => !d.launcher,
                _ => !d.tricks,
            } || (tool.is_some()
                && (!self.running.is_empty() || steam && self.proton.blocked()));
            grid = grid.child(
                Button::new(("compat-tool", i))
                    .flex_1()
                    .min_w(rems(12.))
                    .h(rems(2.5))
                    .outline()
                    .rounded_lg()
                    .icon(icon)
                    .label(label)
                    .tooltip(match tool {
                        None => t("settings.tools.open_prefix.help"),
                        Some(Tool::Winecfg) => format!(
                            "{} · {}",
                            t("settings.tools.winecfg.label"),
                            t("settings.tools.winecfg.help")
                        )
                        .into(),
                        Some(Tool::Regedit) => format!(
                            "{} · {}",
                            t("settings.tools.regedit.label"),
                            t("settings.tools.regedit.help")
                        )
                        .into(),
                        Some(Tool::RunExe) => t("settings.tools.run_exe.help"),
                        _ => t("settings.tools.winetricks.help"),
                    })
                    .disabled(disabled)
                    .loading(tool.is_some_and(|v| self.running.contains(&v)))
                    .on_click(cx.listener(move |this, _, w, cx| match tool {
                        None => this.open_prefix_folder(w, cx),
                        Some(tool) => this.run_tool(tool, w, cx),
                    })),
            );
        }
        panel(IconName::FolderOpen, "settings.tools.group.prefix", cx).child(body.child(grid))
    }

    pub(super) fn render_compatibility(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wide = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size())
            >= 79.;
        let steam = self.official_proton(cx);
        let blocked = steam && self.proton.blocked();
        if self.wine_tab != "compatibility" && blocked {
            return group_panel(cx)
                .p_4()
                .gap_3()
                .children(
                    self.proton
                        .awaiting_confirmation()
                        .then(|| t("settings.compat.pending")),
                )
                .child(self.render_proton(cx))
                .child(self.compat_link(
                    "compatibility",
                    "settings.compat.environment",
                    IconName::Layers,
                    cx,
                ))
                .into_any_element();
        }
        if self.wine_tab == "prefix-backups" {
            return self.prefix_copies(window, cx);
        }
        let mut left = v_flex().min_w_0().gap_3();
        let mut right = v_flex().min_w_0().gap_3();
        if self.wine_tab == "tools" {
            let profile = self
                .winetricks
                .update(cx, |panel, cx| panel.profile_card(cx));
            if wide {
                right = right.child(profile);
            } else {
                left = left.child(profile);
            }
            left = left.child(self.winetricks.clone());
            right = right.child(self.destination_card(false, cx));
            if !steam {
                right = right
                    .child(
                        Button::new("tool-CreatePrefix")
                            .debug_selector(|| "tool-CreatePrefix".into())
                            .outline()
                            .rounded_lg()
                            .icon(IconName::FolderPlus)
                            .label(t("settings.tools.create_prefix.action"))
                            .tooltip(t("settings.tools.create_prefix.help"))
                            .disabled(!self.running.is_empty())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.run_tool(Tool::CreatePrefix, w, cx)
                            })),
                    )
                    .children(self.dx_tools(cx));
            }
        } else {
            left = left
                .child(self.render_proton(cx))
                .child(self.destination_card(true, cx));
            let app = backend(cx).settings.app();
            let settings = backend(cx).settings.game(&self.id);
            let mut profile = irori_settings_schema::prefix_profiles::resolve_profile(
                &settings.prefix_profile,
                &app.prefix_profiles,
            );
            if profile.verbs.is_empty() {
                profile = irori_settings_schema::prefix_profiles::resolve_profile(
                    irori_settings_schema::prefix_profiles::PROFILE_GAMING_ID,
                    &app.prefix_profiles,
                );
            }
            let total = profile.verbs.len();
            let done = total
                - irori_settings_schema::prefix_profiles::missing_verbs(
                    &profile.verbs,
                    &self.destination.installed,
                )
                .len();
            let c = UiColors::of(cx);
            let mut progress = h_flex().gap_1();
            for i in 0..total.min(32) {
                progress = progress.child(div().flex_1().rounded_full().h_1().bg(
                    if i * total < done * total.min(32) {
                        c.success
                    } else {
                        c.hairline
                    },
                ));
            }
            right = right
                .child(
                    panel(IconName::Package, "settings.compat.components", cx).child(
                        v_flex()
                            .p_3()
                            .gap_3()
                            .child(profile.name)
                            .children(
                                (self.destination.path.is_some()
                                    && self.destination.error.is_none())
                                .then(|| {
                                    v_flex()
                                        .gap_2()
                                        .child(format!("{done} / {total}"))
                                        .child(progress)
                                }),
                            )
                            .child(
                                self.compat_link(
                                    "tools",
                                    "settings.compat.catalog",
                                    IconName::Package,
                                    cx,
                                )
                                .primary()
                                .disabled(blocked),
                            ),
                    ),
                )
                .child(
                    panel(IconName::RotateCcw, "settings.compat.backups", cx).child(
                        v_flex()
                            .p_3()
                            .gap_3()
                            .children(
                                (self.destination.copies.is_empty()
                                    && self.destination.path.is_some())
                                .then(|| muted(t("ui.prefix_backup.snap_empty"), cx)),
                            )
                            .children(self.destination.copies.first().map(|s| {
                                muted(
                                    format!(
                                        "{} · {}",
                                        self.destination.copies.len(),
                                        super::prefix_copies::date(&s.created)
                                    ),
                                    cx,
                                )
                            }))
                            .child(
                                self.compat_link(
                                    "prefix-backups",
                                    "settings.compat.manage",
                                    IconName::RotateCcw,
                                    cx,
                                )
                                .disabled(blocked),
                            ),
                    ),
                );
        }
        if wide {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(left.flex_1())
                .child(if self.wine_tab == "tools" {
                    right.w(rems(23.))
                } else {
                    right.flex_1()
                })
                .into_any_element()
        } else {
            v_flex().gap_3().child(left).child(right).into_any_element()
        }
    }
}
