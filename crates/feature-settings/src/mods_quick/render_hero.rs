//! Hero Status Card, Profiles strip, and inline New Profile strip for
//! [`ModsQuickPanel`].

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::{ModDeployMethod, ModsView};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
    neutral_pill_tag, plain_tooltip, semantic_pill_tag,
};

use super::ModsQuickPanel;

impl ModsQuickPanel {
    pub(super) fn render_hero_card(
        &self,
        view: &Arc<ModsView>,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, muted_fg, warning, success, info, secondary) = (
            theme.primary,
            theme.muted_foreground,
            theme.warning,
            theme.success,
            theme.info,
            theme.secondary,
        );
        let border = hairline_color(cx);
        let total = view.list.mods.len();
        let enabled_count = view.list.mods.iter().filter(|m| m.enabled).count();
        let conflict_files = view.conflicts.files.len();
        let deploy_label = if view.overlay_available && view.list.method == ModDeployMethod::Auto {
            t("settings.mods_quick.method_overlay")
        } else {
            t("settings.mods_quick.method_links")
        };

        let status_pill = if running && view.applied {
            semantic_pill_tag(
                t_args(
                    "settings.mods_quick.status_applied",
                    &[("enabled", &enabled_count.to_string())],
                ),
                success,
                cx,
            )
        } else if total == 0 {
            neutral_pill_tag(t("settings.mods_quick.status_empty"), cx)
        } else if enabled_count > 0 {
            semantic_pill_tag(
                t_args(
                    "settings.mods_quick.status_active",
                    &[
                        ("enabled", &enabled_count.to_string()),
                        ("total", &total.to_string()),
                    ],
                ),
                primary,
                cx,
            )
        } else {
            neutral_pill_tag(
                t_args(
                    "settings.mods_quick.status_all_off",
                    &[("total", &total.to_string())],
                ),
                cx,
            )
        };

        let conflict_pill = (conflict_files > 0).then(|| {
            let label = if conflict_files == 1 {
                t("settings.mods_quick.conflicts_one")
            } else {
                t_args(
                    "settings.mods_quick.conflicts_other",
                    &[("count", &conflict_files.to_string())],
                )
            };
            let tip = t("settings.mods_quick.conflicts_tip");
            h_flex()
                .id("mq-hero-conflicts")
                .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                .child(semantic_pill_tag(label, warning, cx))
        });

        let subtitle: SharedString = if let Some(busy_label) = &self.installing {
            busy_label.clone()
        } else if total == 0 {
            if self.embedded {
                t("settings.mods_quick.empty_subtitle_embedded")
            } else {
                t_args(
                    "settings.mods_quick.empty_subtitle_desktop",
                    &[("method", deploy_label.as_ref())],
                )
            }
        } else {
            let mut parts: Vec<String> = vec![
                t_args(
                    "settings.mods_quick.summary_method",
                    &[("method", deploy_label.as_ref())],
                )
                .to_string(),
            ];
            if let Some(se) = &view.script_extender
                && se.in_use
            {
                parts.push(
                    t_args("settings.mods_quick.summary_extender", &[("name", se.name)])
                        .to_string(),
                );
            }
            if self.updates_checked {
                let upd = self.updates.len();
                let upd_text = match upd {
                    0 => t("settings.mods_quick.summary_up_to_date"),
                    1 => t("settings.mods_quick.summary_updates_one"),
                    n => t_args(
                        "settings.mods_quick.summary_updates_other",
                        &[("count", &n.to_string())],
                    ),
                };
                parts.push(upd_text.to_string());
            }
            parts.join(" · ").into()
        };

        let id_store = self.id.clone();
        let show_vanilla = enabled_count > 0 && !running;
        let has_actions = show_vanilla || !self.embedded;
        let actions = has_actions.then(|| {
            h_flex()
                .flex_wrap()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .when(show_vanilla, |row| {
                    row.child(
                        Button::new("mq-play-vanilla")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Play)
                            .tooltip(t("settings.mods_quick.play_vanilla_tip"))
                            .label(t("settings.mods_quick.play_vanilla"))
                            .on_click(cx.listener(|this, _, w, cx| this.launch_vanilla(w, cx))),
                    )
                })
                .when(!self.embedded, |row| {
                    row.child(
                        Button::new("mq-install-file")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FileArchive)
                            .loading(self.installing.is_some())
                            .disabled(running || self.installing.is_some())
                            .label(t("settings.mods_quick.install_from_file"))
                            .on_click(cx.listener(|this, _, w, cx| this.install_from_file(w, cx))),
                    )
                    .child(
                        Button::new("mq-browse-store")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Store)
                            .label(t("settings.mods_quick.browse_store"))
                            .on_click(move |_, w, cx| {
                                irori_ui::hooks::open_mod_store(id_store.clone(), w, cx);
                            }),
                    )
                })
        });

        let top_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .px_4()
            .py_3p5()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(15.))
                    .items_start()
                    .gap_3()
                    .child(icon_halo(IconName::Puzzle, primary, rems(2.1), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.mods_quick.title")),
                                    )
                                    .child(status_pill)
                                    .children(conflict_pill),
                            )
                            .child(div().text_xs().text_color(muted_fg).child(subtitle)),
                    ),
            )
            .children(actions);

        let running_strip = running.then(|| {
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_4()
                .py_2()
                .bg(warning.opacity(0.12))
                .border_t_1()
                .border_color(warning.opacity(0.32))
                .text_xs()
                .text_color(warning)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(t("settings.mods_quick.running_lock"))
        });

        let show_profiles = total > 0 || view.list.profiles.len() > 1 || self.show_new_profile;

        let empty_footer = (total == 0 && !show_profiles && !self.embedded).then(|| {
            let folder = view.folder.clone();
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2p5()
                .bg(secondary.opacity(0.32))
                .border_t_1()
                .border_color(border)
                .child(
                    div()
                        .flex_1()
                        .min_w(rems(12.))
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.mods_quick.empty_drop_hint")),
                )
                .child(
                    Button::new("mq-open-folder-empty")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::FolderOpen)
                        .label(t("settings.mods_quick.open_folder"))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.open_mods_folder(folder.clone(), w, cx);
                        })),
                )
        });

        let profiles_strip =
            show_profiles.then(|| self.render_profiles_strip(view, running, info, success, cx));
        let new_profile_strip = self
            .show_new_profile
            .then(|| self.render_new_profile_strip(cx));

        group_panel(cx)
            .overflow_hidden()
            .child(top_row)
            .children(running_strip)
            .children(empty_footer)
            .children(profiles_strip)
            .children(new_profile_strip)
            .into_any_element()
    }

    fn render_profiles_strip(
        &self,
        view: &ModsView,
        running: bool,
        info: gpui_kit::Hsla,
        success: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted_fg = theme.muted_foreground;
        let danger = theme.danger;

        let active_name: String;
        let active_id: Option<String>;
        let prof_control: AnyElement = if view.list.profiles.is_empty() {
            active_name = t("settings.mods_quick.default_profile").to_string();
            active_id = None;
            let opt = SegmentedOption {
                id: ElementId::Name("mq-prof-default".into()),
                debug_id: "mq-prof-default".into(),
                label: t("settings.mods_quick.default_profile"),
                tooltip: None,
                selected: true,
                on_click: Box::new(|_, _, _| {}),
            };
            capsule_choice(std::iter::once(opt), running || self.mutating, cx)
        } else {
            let active_prof = view
                .list
                .active_profile
                .as_deref()
                .and_then(|aid| view.list.profiles.iter().find(|p| p.id == aid))
                .or_else(|| view.list.profiles.first());
            active_name = active_prof
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("settings.mods_quick.default_profile").to_string());
            active_id = active_prof.map(|p| p.id.clone());

            let options = view.list.profiles.iter().enumerate().map(|(ix, prof)| {
                let selected = active_id.as_deref() == Some(prof.id.as_str());
                let pid = prof.id.clone();
                let id = format!("mq-prof-{ix}");
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: SharedString::from(prof.name.clone()),
                    tooltip: None,
                    selected,
                    on_click: Box::new(cx.listener(move |this, _, w, cx| {
                        if !selected {
                            this.switch_profile(pid.clone(), w, cx);
                        }
                    })),
                }
            });
            capsule_choice(options, running || self.mutating, cx)
        };

        let can_delete = view.list.profiles.len() > 1 && active_id.is_some();
        let weak_export = cx.entity().downgrade();
        let weak_import = cx.entity().downgrade();
        let weak_delete = cx.entity().downgrade();
        let active_name_export = active_name.clone();
        let active_name_delete = active_name;
        let folder = view.folder.clone();

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(theme.secondary.opacity(0.32))
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.mods_quick.profiles_label")),
                    )
                    .child(prof_control)
                    .child(
                        Button::new("mq-prof-new")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Plus)
                            .disabled(running || self.mutating)
                            .label(t("settings.mods_quick.new_profile"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_new_profile = !this.show_new_profile;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .when(!self.embedded, |row| {
                        row.child(
                            Button::new("mq-open-folder")
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::FolderOpen)
                                .tooltip(t("settings.mods_quick.open_folder"))
                                .label(t("settings.mods_quick.folder_short"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.open_mods_folder(folder.clone(), w, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("mq-prof-more")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Ellipsis)
                            .tooltip(t("settings.mods_quick.profile_actions"))
                            .accessibility_label(t("settings.mods_quick.profile_actions"))
                            .dropdown_menu(move |menu, _, _| {
                                let w_exp = weak_export.clone();
                                let w_imp = weak_import.clone();
                                let w_del = weak_delete.clone();
                                let exp_label = t_args(
                                    "settings.mods_quick.export_profile",
                                    &[("name", active_name_export.as_str())],
                                );
                                let del_label = t_args(
                                    "settings.mods_quick.delete_profile",
                                    &[("name", active_name_delete.as_str())],
                                );
                                let del_id = active_id.clone();
                                let del_name = active_name_delete.clone();
                                let menu = menu
                                    .item(
                                        PopupMenuItem::new(exp_label)
                                            .icon(Icon::new(IconName::Copy).text_color(info))
                                            .on_click(move |_, w, cx| {
                                                let _ = w_exp.update(cx, |this, cx| {
                                                    this.export_profile_clipboard(w, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(t("settings.mods_quick.import_profile"))
                                            .icon(
                                                Icon::new(IconName::ClipboardPaste)
                                                    .text_color(success),
                                            )
                                            .disabled(running)
                                            .on_click(move |_, w, cx| {
                                                let _ = w_imp.update(cx, |this, cx| {
                                                    this.import_profile_clipboard(w, cx);
                                                });
                                            }),
                                    );
                                if can_delete && let Some(pid) = del_id {
                                    menu.separator().item(
                                        PopupMenuItem::new(del_label)
                                            .icon(Icon::new(IconName::Trash).text_color(danger))
                                            .disabled(running)
                                            .on_click(move |_, w, cx| {
                                                let pid = pid.clone();
                                                let pname = del_name.clone();
                                                let _ = w_del.update(cx, |this, cx| {
                                                    this.confirm_delete_profile(pid, pname, w, cx);
                                                });
                                            }),
                                    )
                                } else {
                                    menu
                                }
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_new_profile_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = &self.new_profile_input else {
            return div().into_any_element();
        };
        let border = hairline_color(cx);
        let cancel_tip = t("settings.common.cancel");
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_t_1()
            .border_color(border)
            .child(
                capsule_input_shell(cx).w(rems(16.)).child(
                    Input::new(input)
                        .id("mq-new-profile-input")
                        .small()
                        .appearance(false)
                        .aria_label(t("settings.mods_quick.profile_name_placeholder")),
                ),
            )
            .child(
                Button::new("mq-prof-create-ok")
                    .primary()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Check)
                    .disabled(self.mutating)
                    .label(t("settings.mods_quick.profile_create"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.create_profile_from_input(w, cx);
                    })),
            )
            .child(
                Button::new("mq-prof-create-cancel")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::X)
                    .tooltip(cancel_tip.clone())
                    .accessibility_label(cancel_tip)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_new_profile = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
