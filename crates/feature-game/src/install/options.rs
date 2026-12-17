//! Collapsible "More options" card for [`InstallSheet`]: language, branch,
//! version/package pinning, branch unlock password, and Wine/Proton prefix.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Role, SharedString, Styled, div, point, px, rems,
};
use irori_core::{InstallInfo, Runner};
use irori_ui::i18n::t;

use super::InstallSheet;
use super::proton::ProtonDownload;
use crate::choice::ChoiceSelect;
use crate::hooks;
use crate::load::language_name;

/// Labeled dropdown field shared across Language, Branch, and Package rows.
fn labeled_select_field(
    label: SharedString,
    select: &Entity<ChoiceSelect>,
    disabled: bool,
    full_width: bool,
    cx: &App,
) -> AnyElement {
    let mut col = v_flex().gap_1p5();
    col = if full_width {
        col.w_full()
    } else {
        col.flex_1().min_w_0()
    };
    col.child(InstallSheet::field_label(label.clone(), cx))
        .child(Select::new(select).placeholder(label).disabled(disabled))
        .into_any_element()
}

impl InstallSheet {
    fn options_summary(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if let Some(info) = self.info.ready() {
            if info.languages.len() > 1
                && let Some(lang) = &self.language
            {
                parts.push(language_name(lang));
            }
            let has_branches = !info.branches.is_empty();
            let builds = info
                .builds
                .iter()
                .filter(|b| b.branch == self.branch)
                .count();
            if self.package_choice() {
                if let Some(name) = self.selected_build_name(info) {
                    parts.push(name);
                }
            } else if has_branches || builds > 0 {
                if let Some(branch) = &self.branch {
                    parts.push(branch.clone());
                } else if has_branches {
                    parts.push(t("game.install.branch_default").to_string());
                }
                if self.pin_build {
                    if let Some(name) = self.selected_build_name(info) {
                        parts.push(name);
                    }
                } else if builds > 0 && !has_branches {
                    parts.push(t("game.install.version_latest").to_string());
                }
            } else if self.is_modify()
                && matches!(
                    self.id.runner,
                    Runner::Legendary | Runner::Itch | Runner::GameJolt
                )
            {
                let label = if self.pin_build {
                    t("game.install.skip_updates")
                } else {
                    t("game.install.version_latest")
                };
                parts.push(label.to_string());
            }
        }
        if !self.is_modify()
            && self.uses_wine()
            && let Some(wine) = &self.wine
            && !wine.name.trim().is_empty()
        {
            parts.push(wine.name.clone());
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn selected_build_name(&self, info: &InstallInfo) -> Option<String> {
        let id = self.build.as_deref()?;
        info.builds
            .iter()
            .find(|b| b.build_id == id)
            .map(|b| b.version_name.clone())
    }

    pub(super) fn render_more_options(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let info = self.info.ready();
        let has_language = info.is_some_and(|i| i.languages.len() > 1);
        let has_branches = info.is_some_and(|i| !i.branches.is_empty());
        let builds = info.map_or(0, |i| {
            i.builds.iter().filter(|b| b.branch == self.branch).count()
        });
        let has_password =
            info.is_some() && hooks::has_branch_password(cx) && self.id.runner == Runner::Gog;
        let has_package = self.package_choice() && builds > 0;
        let has_version = !self.package_choice() && (has_branches || builds > 0 || has_password);
        let has_skip_updates = info.is_some()
            && !self.package_choice()
            && !has_version
            && self.is_modify()
            && matches!(
                self.id.runner,
                Runner::Legendary | Runner::Itch | Runner::GameJolt
            );
        let has_wine = !self.is_modify() && self.uses_wine();

        if !(has_language || has_package || has_version || has_skip_updates || has_wine) {
            return None;
        }

        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary.opacity(0.75);
        let summary = self.options_summary();
        let chevron = if self.options_expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };

        let ring = theme.ring;
        let header = h_flex()
            .id("more-options-toggle")
            .debug_selector(|| "more-options-toggle".into())
            .role(Role::Button)
            // Inside `Self::card` (which clips with `overflow_hidden`), draw an
            // inset focus ring so keyboard focus stays visible on every edge.
            .tab_index(0)
            .focus_visible(move |style| {
                style.shadow(vec![BoxShadow {
                    color: ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: true,
                }])
            })
            .cursor_pointer()
            .w_full()
            .px_3p5()
            .py_2p5()
            .items_center()
            .justify_between()
            .gap_3()
            .hover(move |s| s.bg(hover_bg))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                this.options_expanded = !this.options_expanded;
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.options_expanded = !this.options_expanded;
                cx.notify();
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Icon::new(IconName::SlidersHorizontal)
                            .small()
                            .text_color(muted),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("game.install.more_options")),
                    ),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .when_some(summary, |row, text| {
                        row.child(
                            Tag::secondary()
                                .xsmall()
                                .outline()
                                .max_w(rems(18.))
                                .child(div().min_w_0().truncate().child(text)),
                        )
                    })
                    .child(Icon::new(chevron).small().text_color(muted)),
            );

        let mut card = Self::card(cx).child(header);
        if self.options_expanded {
            let mut body = v_flex()
                .debug_selector(|| "more-options-body".into())
                .w_full()
                .px_3p5()
                .pt_3()
                .pb_3p5()
                .gap_3()
                .border_t_1()
                .border_color(border);

            // Language & Branch sit side-by-side when both are available.
            if has_language && has_version && has_branches {
                body = body.child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .items_start()
                        .child(labeled_select_field(
                            t("game.common.language"),
                            &self.language_select,
                            false,
                            false,
                            cx,
                        ))
                        .child(labeled_select_field(
                            t("game.install.branch"),
                            &self.branch_select,
                            false,
                            false,
                            cx,
                        )),
                );
            } else {
                if has_language {
                    body = body.child(labeled_select_field(
                        t("game.common.language"),
                        &self.language_select,
                        false,
                        true,
                        cx,
                    ));
                }
                if has_version && has_branches {
                    body = body.child(labeled_select_field(
                        t("game.install.branch"),
                        &self.branch_select,
                        false,
                        true,
                        cx,
                    ));
                }
            }

            if has_package {
                body = body.child(labeled_select_field(
                    t("game.install.package"),
                    &self.build_select,
                    builds < 2,
                    true,
                    cx,
                ));
            } else if has_version {
                if builds > 0 {
                    body = body
                        .child(
                            Checkbox::new("pin-build")
                                .label(t("game.install.pin"))
                                .checked(self.pin_build)
                                .on_change(cx.listener(|this, v: &bool, window, cx| {
                                    this.pin_build = *v;
                                    this.fetch_info(window, cx);
                                })),
                        )
                        .when(self.pin_build, |c| {
                            c.child(
                                Select::new(&self.build_select)
                                    .placeholder(t("game.common.version"))
                                    .disabled(builds < 2),
                            )
                        });
                }
                if has_password {
                    body = body.child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.password).mask_toggle()),
                            )
                            .child(
                                Button::new("apply-branch-password")
                                    .outline()
                                    .label(t("game.install.unlock"))
                                    .loading(self.password_busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_password(window, cx)
                                    })),
                            ),
                    );
                }
            } else if has_skip_updates {
                body = body.child(
                    Checkbox::new("skip-updates")
                        .label(t("game.install.skip_updates"))
                        .checked(self.pin_build)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.pin_build = *v;
                            cx.notify();
                        })),
                );
            }

            if has_wine {
                let has_above = has_language || has_package || has_version || has_skip_updates;
                let empty = self.wines.ready().is_some_and(|w| w.is_empty());
                let wine_block = v_flex()
                    .w_full()
                    .gap_2()
                    .when(has_above, |b| b.pt_3().border_t_1().border_color(border))
                    .child(Self::field_label(t("game.install.compatibility_tool"), cx))
                    .map(|col| {
                        if self.wines.is_loading() {
                            col.child(
                                h_flex()
                                    .gap_2()
                                    .text_sm()
                                    .child(Spinner::new().small())
                                    .child(t("game.install.looking_for_wine")),
                            )
                        } else if empty || matches!(self.proton, ProtonDownload::Running(_)) {
                            col.child(self.render_proton(cx))
                        } else {
                            col.child(
                                Select::new(&self.wine_select)
                                    .placeholder(t("game.install.wine_version")),
                            )
                        }
                    })
                    .child(Self::field_label(t("game.install.wine_folder"), cx))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(&self.prefix)))
                            .child(
                                Button::new("browse-prefix")
                                    .outline()
                                    .icon(IconName::FolderOpen)
                                    .label(t("game.common.browse"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_prefix(window, cx)
                                    })),
                            ),
                    );
                body = body.child(wine_block);
            }

            card = card.child(body);
        }

        Some(card.into_any_element())
    }
}
