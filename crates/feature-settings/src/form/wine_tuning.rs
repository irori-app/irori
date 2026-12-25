//! Dedicated responsive layout and unified `Runtime tuning` card for the
//! Compatibility (Wine & Proton) section in both Game Settings and Game
//! Defaults. Consolidates Synchronization (`Esync | Fsync | NTSync`) and
//! Anti-Cheat (`Easy Anti-Cheat | BattlEye`) into compact multi-toggle chip
//! rows alongside build-appropriate graphics/system translation controls, with
//! full per-row override badges and reset-to-default actions.

use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleBtnVariant, label_with_tooltip};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend};
use serde_json::Value;

use crate::registry::FieldSpec;
use crate::widgets::{
    SegmentedOption, capsule_input_shell, neutral_pill_tag, segmented_choice, semantic_pill_tag,
};

use super::render::{
    ChipSpec, GroupLayout, capsule_btn, reset_icon_btn, selectable_chip, titled_section,
    viewport_rem,
};
use super::{FormTarget, SettingsForm};

/// Minimum viewport width (in rems) for the 2-column Compatibility layout
/// (aligned with Bento, Launch, and Clips so Steam Deck collapses cleanly to 1 col).
const WINE_TWO_COL_MIN_REM: f32 = 76.;

impl SettingsForm {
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
            .filter(|f| f.group == "settings.page.advanced")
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
            self.render_group_panel(
                &compat,
                GroupLayout {
                    compact_rows,
                    narrow_rail: two_col,
                    side_by_side: false,
                    first_tight,
                },
                window,
                cx,
            )
        };
        let tuning =
            self.render_wine_tuning_card(active_fields, two_col && first_tight, window, cx);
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

        if left.is_none() && tuning.is_none() && adv_card.is_none() {
            return None;
        }
        if two_col && left.is_some() && (tuning.is_some() || adv_card.is_some()) {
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
        (!rows.is_empty())
            .then(|| titled_section(t("settings.group.compatibility_layer"), first_tight, rows))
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
        irori_ui::default_prefix_switch::request_default_prefix_switch(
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
                            .truncate()
                            .text_xs()
                            .font_family(mono_font)
                            .text_color(c.muted)
                            .child(prefixes_root),
                    ),
            )
            .child(btn)
            .into_any_element()
    }

    /// Render the consolidated Runtime tuning card for Compatibility settings.
    fn render_wine_tuning_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let has = |path: &str| fields.iter().any(|f| f.path == path);
        let sync_paths: Vec<&'static str> =
            ["enableEsync", "enableFsync", "iroriNtsync", "enableMsync"]
                .into_iter()
                .filter(|p| has(p))
                .collect();
        let ac_paths: Vec<&'static str> = ["eacRuntime", "battlEyeRuntime"]
            .into_iter()
            .filter(|p| has(p))
            .collect();
        let gfx_rows: [(&'static str, Option<&'static str>); 9] = [
            ("autoInstallDxvk", Some("iroriDxvkVersion")),
            ("autoInstallVkd3d", Some("iroriVkd3dVersion")),
            ("iroriUseDxmt", Some("iroriDxmtVersion")),
            ("autoInstallDxvkNvapi", None),
            ("iroriDescriptorHeap", None),
            ("iroriCncDdraw", None),
            ("preferSystemLibs", None),
            ("iroriRetinaMode", None),
            ("iroriMetalFxDlss", None),
        ];
        if sync_paths.is_empty() && ac_paths.is_empty() && !gfx_rows.iter().any(|(p, _)| has(p)) {
            return None;
        }

        let c = UiColors::of(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        if !sync_paths.is_empty() {
            rows.push(self.render_wine_chip_group(
                "wine-sync",
                t("settings.group.wine_sync"),
                sync_paths,
                |spec| spec.label_text(),
                cx,
            ));
        }
        if !ac_paths.is_empty() {
            rows.push(self.render_wine_chip_group(
                "wine-ac",
                t("settings.group.anti_cheat"),
                ac_paths,
                |spec| match spec.path {
                    "eacRuntime" => "Easy Anti-Cheat".into(),
                    "battlEyeRuntime" => "BattlEye".into(),
                    _ => spec.label_text(),
                },
                cx,
            ));
        }

        for (toggle_path, version_path) in gfx_rows {
            if !has(toggle_path) {
                continue;
            }
            let Some(spec) = crate::registry::find(toggle_path) else {
                continue;
            };
            let checked = self.bool_value(toggle_path);
            let tip = spec.tooltip_text();
            let disabled = self.disabled_reason(spec).is_some();
            let vspec = version_path.and_then(crate::registry::find);
            let overridden =
                self.is_overridden(spec) || vspec.is_some_and(|v| self.is_overridden(v));
            let changed_default = self.is_changed_from_default(spec)
                || vspec.is_some_and(|v| self.is_changed_from_default(v));
            let highlighted = self.highlighted_field == Some(toggle_path)
                || version_path.is_some_and(|vp| self.highlighted_field == Some(vp));

            let version_select = version_path.filter(|vp| has(vp) && checked).and_then(|vp| {
                let state = self.choices.get(vp)?;
                let vspec = crate::registry::find(vp)?;
                Some(
                    capsule_input_shell(cx).w(rems(8.5)).child(
                        Select::new(state)
                            .id(vp)
                            .appearance(false)
                            .accessibility_label(vspec.label_text()),
                    ),
                )
            });
            let reset_btn = (overridden || changed_default).then(|| {
                let mut paths = vec![toggle_path];
                if let Some(vp) = version_path {
                    paths.push(vp);
                }
                self.wine_reset_button(format!("reset-{toggle_path}"), paths, cx)
            });
            rows.push(
                h_flex()
                    .id(ElementId::Name(format!("row-{toggle_path}").into()))
                    .w_full()
                    .flex_wrap()
                    .px_4()
                    .py_3()
                    .gap_2p5()
                    .items_center()
                    .justify_between()
                    .when(highlighted, |d| d.bg(c.primary.opacity(0.14)))
                    .when(!highlighted && changed_default, |d| {
                        d.bg(c.warning.opacity(0.08))
                            .border_l_2()
                            .border_color(c.warning)
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(label_with_tooltip(
                                spec.label_text(),
                                (!tip.is_empty())
                                    .then(|| (SharedString::new_static(toggle_path), tip)),
                                cx,
                            ))
                            .children(spec.tag.map(|tag| neutral_pill_tag(tag.text(), cx)))
                            .when(overridden, |r| {
                                r.child(semantic_pill_tag(
                                    t("settings.field.overridden"),
                                    c.warning,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .children(reset_btn)
                            .children(version_select)
                            .child(
                                Switch::new(ElementId::Name(
                                    format!("wine-sw-{toggle_path}").into(),
                                ))
                                .checked(checked)
                                .disabled(disabled)
                                .on_click(cx.listener(
                                    move |this, val: &bool, window, cx| {
                                        this.write(toggle_path, Value::Bool(*val), window, cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        Some(titled_section(
            t("settings.wine.runtime_tuning"),
            first_tight,
            rows,
        ))
    }

    fn render_wine_chip_group(
        &self,
        id_prefix: &'static str,
        label: SharedString,
        paths: Vec<&'static str>,
        chip_label: impl Fn(&FieldSpec) -> SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mut overridden = false;
        let mut changed_default = false;
        let mut highlighted = false;
        for &path in &paths {
            highlighted |= self.highlighted_field == Some(path);
            if let Some(spec) = crate::registry::find(path) {
                overridden |= self.is_overridden(spec);
                changed_default |= self.is_changed_from_default(spec);
            }
        }
        let chips = h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(paths.iter().copied().filter_map(|path| {
                let spec = crate::registry::find(path)?;
                let active = self.bool_value(path);
                let tip = spec.tooltip_text();
                Some(selectable_chip(
                    ChipSpec {
                        id: format!("{id_prefix}-{path}").into(),
                        debug_id: None,
                        label: chip_label(spec),
                        tooltip: (!tip.is_empty()).then_some(tip),
                        active,
                        show_check: true,
                        accent_border: false,
                        wide_padding: false,
                    },
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.write(path, Value::Bool(!active), window, cx);
                    })),
                    cx,
                ))
            }));
        let reset_btn = (overridden || changed_default)
            .then(|| self.wine_reset_button(format!("reset-{id_prefix}"), paths, cx));
        h_flex()
            .w_full()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_2p5()
            .items_center()
            .justify_between()
            .when(highlighted, |d| d.bg(c.primary.opacity(0.14)))
            .when(!highlighted && changed_default, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(div().text_sm().font_medium().child(label))
                    .when(overridden, |r| {
                        r.child(semantic_pill_tag(
                            t("settings.field.overridden"),
                            c.warning,
                            cx,
                        ))
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1p5()
                    .children(reset_btn)
                    .child(chips),
            )
            .into_any_element()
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
