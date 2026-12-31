//! Hero Status Card, Profiles strip, and inline New Profile strip for
//! [`ModsQuickPanel`].

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;

use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services_mods::ModsView;
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, pill_div};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
};

use super::ModsQuickPanel;

pub(super) fn seg_opt(
    id: impl Into<String>,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> SegmentedOption {
    let id = id.into();
    SegmentedOption {
        id: ElementId::Name(id.clone().into()),
        debug_id: id,
        label,
        tooltip: None,
        selected,
        on_click: Box::new(on_click),
    }
}

impl ModsQuickPanel {
    fn hero_subtitle(
        &self,
        view: &ModsView,
        total: usize,
        deploy_label: &SharedString,
    ) -> SharedString {
        if let Some(busy_label) = &self.installing {
            return busy_label.clone();
        }
        if total == 0 {
            return if self.embedded {
                t("settings.mods_quick.empty_subtitle_embedded")
            } else {
                t_args(
                    "settings.mods_quick.empty_subtitle_desktop",
                    &[("method", deploy_label.as_ref())],
                )
            };
        }
        let mut parts: Vec<String> = vec![
            t_args(
                "settings.mods_quick.summary_method",
                &[("method", deploy_label.as_ref())],
            )
            .to_string(),
        ];
        if let Some(active) = view.list.active_profile.as_ref()
            && let Some(profile) = view.list.profiles.iter().find(|p| &p.id == active)
        {
            parts.insert(0, profile.name.clone());
        }
        if let Some(se) = &view.script_extender
            && se.in_use
        {
            parts.push(
                t_args("settings.mods_quick.summary_extender", &[("name", se.name)]).to_string(),
            );
        }
        if let Some(ul) = &view.unity_loader {
            let name = super::render_loader::unity_loader_name(ul.active);
            if !name.is_empty() {
                parts.push(name.to_string());
            }
        }
        if self.updates_checked {
            let upd_text = match self.updates.len() {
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
    }

    pub(super) fn render_hero_card(
        &self,
        view: &Arc<ModsView>,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let total = view.list.mods.len();
        let enabled_count = view.list.mods.iter().filter(|m| m.enabled).count();
        let conflict_files = view.conflicts.files.len();
        let deploy_label = t(irori_services_mods::mod_batch::deploy_method_key(
            view.list.method,
        ));

        let status_pill = if running && view.applied {
            Pill::tonal(
                t_args(
                    "settings.mods_quick.status_applied",
                    &[("enabled", &enabled_count.to_string())],
                ),
                PillTone::Success,
            )
        } else if total == 0 {
            Pill::neutral(t("settings.mods_quick.status_empty"))
        } else if enabled_count > 0 {
            Pill::tonal(
                t_args(
                    "settings.mods_quick.status_active",
                    &[
                        ("enabled", &enabled_count.to_string()),
                        ("total", &total.to_string()),
                    ],
                ),
                PillTone::Primary,
            )
        } else {
            Pill::neutral(t_args(
                "settings.mods_quick.status_all_off",
                &[("total", &total.to_string())],
            ))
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
            pill_div(label, PillTone::Warning, None, false, cx)
                .id("mq-hero-conflicts")
                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
        });

        let subtitle = self.hero_subtitle(view, total, &deploy_label);

        let id_store = self.id.clone();
        let show_vanilla = enabled_count > 0 && !running;
        let actions = (show_vanilla || !self.embedded).then(|| {
            h_flex()
                .flex_wrap()
                .min_w_0()
                .max_w_full()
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
                            .primary()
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
                            .outline()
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
                    .child(icon_halo(IconName::Puzzle, c.primary, rems(2.1), cx))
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
                            .child(div().text_xs().text_color(c.muted).child(subtitle)),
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
                .bg(c.warning.opacity(0.12))
                .border_t_1()
                .border_color(c.warning.opacity(0.32))
                .text_xs()
                .text_color(c.warning)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(t("settings.mods_quick.running_lock"))
        });

        group_panel(cx)
            .overflow_hidden()
            .child(top_row)
            .children(running_strip)
            .when(total == 0 && !self.embedded, |d| {
                d.child(
                    div()
                        .px_4()
                        .pb_3()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("settings.mods_quick.empty_drop_hint")),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_conflict_review(
        &self,
        view: &ModsView,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if view.conflicts.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let active = self.filter == super::ModFilter::Conflicts;
        Some(
            group_panel(cx)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .text_color(c.warning),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.mods_quick.filter_conflicts")),
                                )
                                .child(
                                    Button::new("mq-review")
                                        .small()
                                        .outline()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(if active {
                                            t_args(
                                                "settings.mods_quick.filter_all",
                                                &[("count", &view.list.mods.len().to_string())],
                                            )
                                        } else {
                                            t("settings.mods_quick.review")
                                        })
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.filter = if active {
                                                super::ModFilter::All
                                            } else {
                                                super::ModFilter::Conflicts
                                            };
                                            this.query.clear();
                                            if let Some(input) = &this.search_input {
                                                input.update(cx, |i, cx| i.set_value("", w, cx));
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("settings.mods_quick.conflicts_tip")),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_profile_card(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        group_panel(cx)
            .overflow_hidden()
            .child(self.render_profiles_strip(view, running, c, cx))
            .children(
                self.show_new_profile
                    .then(|| self.render_new_profile_strip(c, cx)),
            )
            .into_any_element()
    }

    fn profile_choices(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> (String, Option<String>, AnyElement) {
        if view.list.profiles.is_empty() {
            let label = t("settings.mods_quick.default_profile");
            let opt = seg_opt("mq-prof-default", label.clone(), true, |_, _, _| {});
            (
                label.to_string(),
                None,
                capsule_choice(std::iter::once(opt), running || self.mutating, cx),
            )
        } else {
            let active_prof = view
                .list
                .active_profile
                .as_deref()
                .and_then(|aid| view.list.profiles.iter().find(|p| p.id == aid))
                .or_else(|| view.list.profiles.first());
            let name = active_prof
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("settings.mods_quick.default_profile").to_string());
            let aid = active_prof.map(|p| p.id.clone());
            let options: Vec<_> = view
                .list
                .profiles
                .iter()
                .enumerate()
                .map(|(ix, prof)| {
                    let selected = aid.as_deref() == Some(prof.id.as_str());
                    let pid = prof.id.clone();
                    seg_opt(
                        format!("mq-prof-{ix}"),
                        prof.name.clone().into(),
                        selected,
                        cx.listener(move |this, _, w, cx| {
                            if !selected {
                                this.switch_profile(pid.clone(), w, cx);
                            }
                        }),
                    )
                })
                .collect();
            (
                name,
                aid,
                capsule_choice(options, running || self.mutating, cx),
            )
        }
    }

    fn render_profiles_strip(
        &self,
        view: &ModsView,
        running: bool,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (active_name, active_id, prof_control) = self.profile_choices(view, running, cx);
        let can_delete = view.list.profiles.len() > 1 && active_id.is_some();
        let settings = irori_ui::hooks::mod_hooks(cx)
            .open_configs
            .filter(|_| !self.embedded && irori_ui::hooks::has_mod_store(cx));
        let id = self.id.clone();
        let folder = view.folder.clone();

        let export = t_args(
            "settings.mods_quick.export_profile",
            &[("name", &active_name)],
        );
        v_flex()
            .w_full()
            .child(
                h_flex()
                    .p_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(icon_halo(IconName::Layers, c.primary, rems(1.8), cx))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.mods_quick.profiles_label")),
                            ),
                    )
                    .child(
                        Button::new("mq-prof-new")
                            .outline()
                            .small()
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
                v_flex()
                    .w_full()
                    .px_3()
                    .pb_3()
                    .gap_2()
                    .child(prof_control)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("mq-prof-export")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Copy)
                                    .tooltip(export.clone())
                                    .accessibility_label(export)
                                    .label(t("settings.mods_quick.export"))
                                    .disabled(self.mutating)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.export_profile_clipboard(w, cx)
                                    })),
                            )
                            .child(
                                Button::new("mq-prof-import")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::ClipboardPaste)
                                    .tooltip(t("settings.mods_quick.import_profile"))
                                    .disabled(self.mutating || running)
                                    .label(t("settings.mods_quick.import"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.import_profile_clipboard(w, cx)
                                    })),
                            )
                            .when_some(active_id.filter(|_| can_delete), |row, pid| {
                                row.child(
                                    Button::new("mq-prof-delete")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(Icon::new(IconName::Trash).text_color(c.danger))
                                        .disabled(self.mutating || running)
                                        .tooltip(t_args(
                                            "settings.mods_quick.delete_profile",
                                            &[("name", &active_name)],
                                        ))
                                        .accessibility_label(t(
                                            "settings.mods_quick.delete_profile_confirm",
                                        ))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.confirm_delete_profile(
                                                pid.clone(),
                                                active_name.clone(),
                                                w,
                                                cx,
                                            )
                                        })),
                                )
                            }),
                    ),
            )
            .when(!self.embedded, |d| {
                d.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .px_3()
                        .py_2()
                        .child(
                            Button::new("mq-open-folder")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::FolderOpen)
                                .tooltip(t("settings.mods_quick.open_folder"))
                                .label(t("settings.mods_quick.folder_short"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.open_mods_folder(folder.clone(), w, cx)
                                })),
                        )
                        .when_some(settings, |row, open| {
                            row.child(
                                Button::new("mq-config-files")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Settings)
                                    .label(t("manage.mod_store.tab.config"))
                                    .on_click(move |_, w, cx| open((id.clone(), None), w, cx)),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    fn render_new_profile_strip(&self, c: UiColors, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = &self.new_profile_input else {
            return div().into_any_element();
        };
        let cancel_tip = t("settings.common.cancel");
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_t_1()
            .border_color(c.hairline)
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
                    .on_click(cx.listener(|this, _, w, cx| this.create_profile_from_input(w, cx))),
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
