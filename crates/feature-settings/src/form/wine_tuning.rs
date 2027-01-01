//! Responsive compatibility cards for game overrides and global defaults.

mod layers;
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(super) use layers::library_setting;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleBtnVariant, label_with_tooltip};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend};

use crate::registry::FieldSpec;
use crate::widgets::{SegmentedOption, segmented_choice};

use super::render::{GroupLayout, capsule_btn, reset_icon_btn, viewport_rem};
use super::{FormTarget, PrefixAction, SettingsForm, wave_card::card};

/// Minimum viewport width (in rems) for the 2-column Compatibility layout
/// (aligned with Bento, Launch, and Clips so Steam Deck collapses cleanly to 1 col).
const WINE_TWO_COL_MIN_REM: f32 = 68.;

impl SettingsForm {
    fn wine_rows(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        crate::layout::compact::groups(fields)
            .map(|group| match group {
                [field] => self.render_field(field, true, window, cx),
                _ => self.compact_row(group, None, window, cx),
            })
            .collect()
    }
    /// Dedicated responsive Compatibility layout shared by `Game Settings` and
    /// `Settings -> Game defaults`: `Runner & prefix` on the left, consolidated
    /// `Runtime tuning` + collapsible `Advanced` disclosure on the right (or
    /// cleanly stacked on narrow viewports).
    pub(super) fn render_wine_layout(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !matches!(self.target, FormTarget::Game(_) | FormTarget::Defaults) || fields.is_empty() {
            return None;
        }
        let is_defaults = matches!(self.target, FormTarget::Defaults);
        let filtered_storage: Vec<&'static FieldSpec>;
        let active_fields: &[&'static FieldSpec] = if is_defaults {
            let default_wine = backend(cx).settings.app().game.wine_version.clone();
            filtered_storage = fields
                .iter()
                .copied()
                .filter(|f| !super::control_helpers::hidden_for_wine_kind(f, &default_wine))
                .collect();
            &filtered_storage
        } else {
            fields
        };
        let shared_active = is_defaults && !self.string_value("winePrefix").trim().is_empty();
        let compat: Vec<&'static FieldSpec> = active_fields
            .iter()
            .copied()
            .filter(|f| {
                f.group == "settings.group.compatibility_layer"
                    && !(is_defaults && !shared_active && f.path == "winePrefix")
            })
            .collect();
        let adv: Vec<&'static FieldSpec> = active_fields
            .iter()
            .copied()
            .filter(|f| {
                f.group == "settings.page.advanced"
                    && !matches!(f.path, "disableUMU" | "iroriUmuId" | "panel.umu")
            })
            .collect();

        let two_col = viewport_rem(window) >= WINE_TWO_COL_MIN_REM;
        let left = if is_defaults {
            self.render_defaults_compat_card(
                &compat,
                shared_active,
                two_col,
                first_tight,
                window,
                cx,
            )
        } else {
            (!compat.is_empty()).then(|| {
                let rows = compat
                    .iter()
                    .map(|spec| self.render_field(spec, true, window, cx))
                    .collect();
                card(
                    t("settings.page.wine_manager"),
                    IconName::Layers,
                    first_tight,
                    rows,
                    cx,
                )
            })
        };
        let left = left.map(|panel| {
            v_flex()
                .w_full()
                .min_w_0()
                .child(panel)
                .when(self.prefix_actions, |v| v.child(self.prefix_shortcuts(cx)))
        });
        let tuning =
            self.render_wine_tuning_card(active_fields, two_col && first_tight, window, cx);
        let runtimes: Vec<_> = active_fields
            .iter()
            .copied()
            .filter(|f| matches!(f.path, "eacRuntime" | "battlEyeRuntime"))
            .collect();
        let mut ac = self.wine_rows(&runtimes, window, cx);
        for spec in active_fields
            .iter()
            .filter(|f| matches!(f.path, "disableUMU" | "iroriUmuId" | "panel.umu"))
        {
            if spec.path == "panel.umu" {
                ac.push(
                    div()
                        .id("row-panel.umu")
                        .debug_selector(|| "row-panel.umu".into())
                        .w_full()
                        .px_4()
                        .py_3()
                        .children(self.panels.get(spec.path).cloned())
                        .into_any_element(),
                );
            } else {
                ac.push(self.render_field(spec, true, window, cx));
            }
        }
        let security = (!ac.is_empty()).then(|| {
            let paths = runtimes.iter().map(|f| f.path).collect();
            super::wave_card::card_with_action(
                if active_fields.iter().any(|f| f.path == "disableUMU") {
                    format!("{} · UMU", t("settings.group.anti_cheat")).into()
                } else {
                    t("settings.group.anti_cheat")
                },
                IconName::ShieldCheck,
                false,
                ac,
                self.group_reset("reset-wine-ac", paths, cx),
                cx,
            )
        });
        let adv_card = self.render_group_panel(
            &adv,
            GroupLayout {
                compact_rows,
                narrow_rail: two_col,
                side_by_side: false,
                first_tight: two_col && tuning.is_none() && first_tight,
            },
            window,
            cx,
        );

        if left.is_none() && tuning.is_none() && adv_card.is_none() && security.is_none() {
            return None;
        }
        if two_col
            && left.is_some()
            && (tuning.is_some() || adv_card.is_some() || security.is_some())
        {
            Some(
                h_flex()
                    .w_full()
                    .max_w(rems(84.))
                    .gap_5()
                    .items_start()
                    .child(v_flex().flex_1().min_w_0().children(left))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .children(tuning)
                            .children(security)
                            .children(adv_card),
                    ),
            )
        } else {
            Some(
                v_flex()
                    .w_full()
                    .max_w(rems(60.))
                    .children(left)
                    .children(tuning)
                    .children(security)
                    .children(adv_card),
            )
        }
    }

    fn render_defaults_compat_card(
        &self,
        compat: &[&'static FieldSpec],
        shared_active: bool,
        narrow_rail: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut rows: Vec<AnyElement> = Vec::with_capacity(compat.len() + 2);
        let mut inserted_mode = false;
        for &spec in compat {
            rows.push(self.render_field(spec, narrow_rail, window, cx));
            if spec.path == "wineVersion" && !inserted_mode {
                rows.push(self.render_prefix_mode_row(shared_active, cx));
                if !shared_active {
                    rows.push(self.render_default_prefix_dir_row(cx));
                }
                inserted_mode = true;
            }
        }
        if !inserted_mode {
            rows.push(self.render_prefix_mode_row(shared_active, cx));
            if !shared_active {
                rows.push(self.render_default_prefix_dir_row(cx));
            }
        }
        (!rows.is_empty()).then(|| {
            card(
                t("settings.page.wine_manager"),
                IconName::Layers,
                first_tight,
                rows,
                cx,
            )
        })
    }

    fn render_prefix_mode_row(&self, shared_active: bool, cx: &mut Context<Self>) -> AnyElement {
        let view_per_game = cx.entity().downgrade();
        let view_shared = cx.entity().downgrade();
        let control = segmented_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("defaults-prefix-mode-per-game".into()),
                    debug_id: "defaults-prefix-mode-per-game".into(),
                    label: t("settings.game_defaults.wine.mode_per_game"),
                    tooltip: None,
                    selected: !shared_active,
                    on_click: Box::new(move |_, window, cx| {
                        if let Err(e) = view_per_game.update(cx, |this, cx| {
                            this.switch_default_prefix_mode(false, window, cx);
                        }) {
                            tracing::debug!(
                                "settings form dropped before prefix mode switch: {e:#}"
                            );
                        }
                    }),
                },
                SegmentedOption {
                    id: ElementId::Name("defaults-prefix-mode-shared".into()),
                    debug_id: "defaults-prefix-mode-shared".into(),
                    label: t("settings.game_defaults.wine.mode_shared"),
                    tooltip: None,
                    selected: shared_active,
                    on_click: Box::new(move |_, window, cx| {
                        if let Err(e) = view_shared.update(cx, |this, cx| {
                            this.switch_default_prefix_mode(true, window, cx);
                        }) {
                            tracing::debug!(
                                "settings form dropped before prefix mode switch: {e:#}"
                            );
                        }
                    }),
                },
            ],
            false,
            cx,
        );

        v_flex()
            .id("row-defaults-prefix-mode")
            .debug_selector(|| "row-defaults-prefix-mode".into())
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .child(label_with_tooltip(
                t("settings.game_defaults.wine.prefix_mode"),
                Some((
                    SharedString::new_static("defaults-prefix-mode-tip"),
                    t("settings.game_defaults.wine.prefix_mode_tip"),
                )),
                cx,
            ))
            .child(control)
            .into_any_element()
    }

    pub(super) fn switch_default_prefix_mode(
        &mut self,
        shared: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.string_value("winePrefix").trim().to_owned();
        let next = if shared {
            if !current.is_empty() {
                return;
            }
            let target = self
                .last_shared_prefix
                .clone()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| {
                    irori_runtime::suggested_shared_prefix(&backend(cx).settings.app())
                        .to_string_lossy()
                        .into_owned()
                });
            Some(target)
        } else {
            if current.is_empty() {
                return;
            }
            self.last_shared_prefix = Some(current);
            None
        };
        let view = cx.entity().downgrade();
        irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
            next,
            Some(Box::new(move |_, window, cx| {
                if let Err(e) = view.update(cx, |this, cx| this.reload(window, cx)) {
                    tracing::debug!("settings form dropped before prefix reload: {e:#}");
                }
            })),
            window,
            cx,
        );
    }

    fn render_default_prefix_dir_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let prefixes_root = backend(cx)
            .settings
            .app()
            .wine_prefixes_root()
            .display()
            .to_string();
        let mut btn = capsule_btn(
            "defaults-open-prefix-dir",
            CapsuleBtnVariant::Outline,
            Size::Small,
            Some(IconName::FolderOpen),
            Some(t("settings.game_defaults.wine.change_folder")),
            Box::new(|_, _, cx| {
                irori_ui::navigate(Route::Settings("field:defaultWinePrefixDir".into()), cx);
            }),
        );
        btn.debug_id = Some(SharedString::new_static("defaults-open-prefix-dir"));

        h_flex()
            .id("row-defaultWinePrefixDir-shortcut")
            .debug_selector(|| "row-defaultWinePrefixDir-shortcut".into())
            .w_full()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(12.))
                    .gap_0p5()
                    .child(label_with_tooltip(
                        t("settings.field.default_wine_prefix_dir.label"),
                        Some((
                            SharedString::new_static("defaultWinePrefixDir-shortcut"),
                            t("settings.field.default_wine_prefix_dir.tip"),
                        )),
                        cx,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .font_family(mono_font)
                            .text_color(c.muted)
                            .child(prefixes_root),
                    ),
            )
            .child(btn)
            .into_any_element()
    }

    fn group_reset(
        &self,
        id: &str,
        paths: Vec<&'static str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        paths
            .iter()
            .filter_map(|p| crate::registry::find(p))
            .any(|spec| self.is_overridden(spec) || self.is_changed_from_default(spec))
            .then(|| self.wine_reset_button(id.to_owned(), paths, cx))
    }

    fn wine_reset_button(
        &self,
        id: String,
        paths: Vec<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        reset_icon_btn(
            ElementId::Name(id.into()),
            None,
            Box::new(cx.listener(move |this, _, window, cx| {
                for path in &paths {
                    if let Some(spec) = crate::registry::find(path)
                        && (this.is_overridden(spec) || this.is_changed_from_default(spec))
                    {
                        this.reset_field(path, window, cx);
                    }
                }
            })),
        )
    }
}

impl SettingsForm {
    fn prefix_shortcuts(&self, cx: &mut Context<Self>) -> Div {
        use PrefixAction as A;
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        let mut rows = Vec::new();
        let mut grid = v_flex().w_full().gap_2().p_3();
        let shortcuts = [
            (
                A::Folder,
                IconName::FolderOpen,
                t("settings.tools.open_prefix.label"),
            ),
            (
                A::Create,
                IconName::FolderPlus,
                t("settings.tools.create_prefix.action"),
            ),
            (A::Winecfg, IconName::Wrench, "Winecfg".into()),
            (A::Regedit, IconName::FileBraces, "Regedit".into()),
            (A::Run, IconName::Play, t("settings.tools.run_exe.label")),
            (A::Winetricks, IconName::Package, "Winetricks".into()),
            (A::Manage, IconName::Layers, t("settings.compat.components")),
            (
                A::Backups,
                IconName::RotateCcw,
                t("settings.compat.backups"),
            ),
            (
                A::Shaders,
                IconName::Activity,
                t("settings.game.section.shaders_hdr"),
            ),
        ];
        for (i, pair) in shortcuts.chunks(2).enumerate() {
            let mut line = h_flex().gap_2().w_full().flex_wrap();
            for (j, (action, icon, label)) in pair.iter().cloned().enumerate() {
                if matches!(action, A::Shaders) && !self.prefix_shaders {
                    continue;
                }
                line = line.child(
                    Button::new(("prefix-shortcut", i * 2 + j))
                        .when(matches!(action, A::Backups), |button| {
                            button.debug_selector(|| "prefix-backups-shortcut".into())
                        })
                        .outline()
                        .flex_1()
                        .min_w(rems(12.))
                        .h(rems(2.55))
                        .rounded_lg()
                        .justify_start()
                        .icon(icon)
                        .label(label)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(action))),
                );
            }
            grid = grid.child(line);
        }
        rows.push(grid.into_any_element());
        let expanded = self.maintenance_open;
        rows.push(
            v_flex()
                .p_2()
                .gap_2()
                .child(
                    Button::new("prefix-advanced")
                        .debug_selector(|| "prefix-advanced".into())
                        .ghost()
                        .w_full()
                        .justify_start()
                        .icon(if expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .label(t("settings.compat.maintenance"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.maintenance_open = !this.maintenance_open;
                            cx.notify();
                        })),
                )
                .when(expanded, |v| {
                    v.child(
                        Button::new("prefix-stop")
                            .debug_selector(|| "prefix-stop".into())
                            .outline()
                            .icon(IconName::CircleStop)
                            .label(t("settings.tools.kill_prefix.action"))
                            .tooltip(t("settings.tools.kill_prefix.help"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(A::Stop))),
                    )
                })
                .into_any_element(),
        );
        card(
            t("settings.game.section.tools"),
            IconName::FolderOpen,
            false,
            rows,
            cx,
        )
    }
}
