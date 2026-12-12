//! Dedicated responsive layout and unified `Runtime tuning` card for the
//! Compatibility (Wine & Proton) section in both Game Settings and Game
//! Defaults. Consolidates Synchronization (`Esync | Fsync | NTSync`) and
//! Anti-Cheat (`Easy Anti-Cheat | BattlEye`) into compact multi-toggle chip
//! rows alongside build-appropriate graphics/system translation controls, with
//! full per-row override badges and reset-to-default actions.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};
use irori_ui::{Route, backend};
use serde_json::Value;

use crate::registry::FieldSpec;
use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, group_header, group_panel, label_with_tooltip,
    neutral_pill_tag, semantic_pill_tag,
};

use super::render::GroupLayout;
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
        let hide_global_prefix = is_defaults && self.string_value("winePrefix").is_empty();
        let compat: Vec<&'static FieldSpec> = active_fields
            .iter()
            .copied()
            .filter(|f| {
                f.group == "settings.group.compatibility_layer"
                    && !(hide_global_prefix && f.path == "winePrefix")
            })
            .collect();
        let adv: Vec<&'static FieldSpec> = active_fields
            .iter()
            .copied()
            .filter(|f| f.group == "settings.page.advanced")
            .collect();

        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_col = viewport_rem >= WINE_TWO_COL_MIN_REM;

        let left = if hide_global_prefix {
            self.render_defaults_compat_card(&compat, two_col, first_tight, window, cx)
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

    /// Render the `Compatibility layer` card in `Settings -> Game defaults`
    /// when `winePrefix` is unset: keeps the dangerous shared-prefix input out
    /// of sight and links directly to `defaultWinePrefixDir` in System settings.
    fn render_defaults_compat_card(
        &self,
        compat: &[&'static FieldSpec],
        narrow_rail: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let border = hairline_color(cx);
        let mut rows: Vec<AnyElement> = Vec::with_capacity(compat.len() + 1);
        let mut inserted_shortcut = false;

        for &spec in compat {
            rows.push(self.render_field(spec, narrow_rail, window, cx));
            if spec.path == "wineVersion" && !inserted_shortcut {
                rows.push(self.render_default_prefix_dir_row(cx));
                inserted_shortcut = true;
            }
        }
        if !inserted_shortcut {
            rows.push(self.render_default_prefix_dir_row(cx));
        }
        if rows.is_empty() {
            return None;
        }
        let card = rows
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |card, (ix, el)| {
                card.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(
                    t("settings.group.compatibility_layer"),
                    None,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }

    fn render_default_prefix_dir_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted_fg = theme.muted_foreground;
        let mono_font = theme.mono_font_family.clone();
        let prefixes_root = backend(cx)
            .settings
            .app()
            .wine_prefixes_root()
            .display()
            .to_string();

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
                        muted_fg,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(mono_font)
                            .text_color(muted_fg)
                            .child(prefixes_root),
                    ),
            )
            .child(
                Button::new("defaults-open-prefix-dir")
                    .debug_selector(|| "defaults-open-prefix-dir".into())
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .label(t("settings.game_defaults.wine.change_folder"))
                    .on_click(|_, _, cx| {
                        irori_ui::navigate(
                            Route::Settings("field:defaultWinePrefixDir".into()),
                            cx,
                        );
                    }),
            )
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
        let gfx_rows: [(&'static str, Option<&'static str>); 8] = [
            ("autoInstallDxvk", Some("iroriDxvkVersion")),
            ("autoInstallVkd3d", Some("iroriVkd3dVersion")),
            ("iroriUseDxmt", Some("iroriDxmtVersion")),
            ("autoInstallDxvkNvapi", None),
            ("iroriDescriptorHeap", None),
            ("preferSystemLibs", None),
            ("iroriRetinaMode", None),
            ("iroriMetalFxDlss", None),
        ];
        let gfx_present = gfx_rows.iter().any(|(p, _)| has(p));

        if sync_paths.is_empty() && ac_paths.is_empty() && !gfx_present {
            return None;
        }

        let theme = cx.theme();
        let border = hairline_color(cx);
        let (muted_fg, warning, primary) = (theme.muted_foreground, theme.warning, theme.primary);
        let mut card = group_panel(cx);
        let mut row_ix = 0usize;
        let mut push_row = |card: Div, content: AnyElement| {
            let ix = row_ix;
            row_ix += 1;
            card.child(
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(border))
                    .child(content),
            )
        };

        // Row 1: Synchronization multi-toggle chips (`Esync | Fsync | NTSync`).
        if !sync_paths.is_empty() {
            let group_changed = self.wine_group_override_state(&sync_paths);
            let reset_paths: Vec<&'static str> = sync_paths.clone();
            let chips = h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(sync_paths.into_iter().filter_map(|path| {
                    let spec = crate::registry::find(path)?;
                    let active = self.bool_value(path);
                    let tip = spec.tooltip_text();
                    Some(self.wine_multi_chip(
                        format!("wine-sync-{path}"),
                        spec.label_text(),
                        (!tip.is_empty()).then_some(tip),
                        active,
                        move |this, window, cx| {
                            this.write(path, Value::Bool(!active), window, cx);
                        },
                        cx,
                    ))
                }));
            card = push_row(
                card,
                self.wine_chip_row(
                    "wine-sync",
                    t("settings.group.wine_sync"),
                    chips,
                    group_changed,
                    reset_paths,
                    warning,
                    primary,
                    cx,
                )
                .into_any_element(),
            );
        }

        // Row 2: Anti-Cheat multi-toggle chips (`Easy Anti-Cheat | BattlEye`).
        if !ac_paths.is_empty() {
            let group_changed = self.wine_group_override_state(&ac_paths);
            let reset_paths: Vec<&'static str> = ac_paths.clone();
            let chips = h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(ac_paths.into_iter().filter_map(|path| {
                    let spec = crate::registry::find(path)?;
                    let active = self.bool_value(path);
                    let tip = spec.tooltip_text();
                    let short: SharedString = match path {
                        "eacRuntime" => "Easy Anti-Cheat".into(),
                        "battlEyeRuntime" => "BattlEye".into(),
                        _ => spec.label_text(),
                    };
                    Some(self.wine_multi_chip(
                        format!("wine-ac-{path}"),
                        short,
                        (!tip.is_empty()).then_some(tip),
                        active,
                        move |this, window, cx| {
                            this.write(path, Value::Bool(!active), window, cx);
                        },
                        cx,
                    ))
                }));
            card = push_row(
                card,
                self.wine_chip_row(
                    "wine-ac",
                    t("settings.group.anti_cheat"),
                    chips,
                    group_changed,
                    reset_paths,
                    warning,
                    primary,
                    cx,
                )
                .into_any_element(),
            );
        }

        // Row 3+: Graphics & system translation (Wine: inline DXVK & VKD3D
        // version + switch, preferSystemLibs; Proton: DXVK-NVAPI + DX12
        // descriptor heap).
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
            let tag_el = spec.tag.map(|tag| neutral_pill_tag(tag.text(), cx));
            let overridden_pill =
                overridden.then(|| semantic_pill_tag(t("settings.field.overridden"), warning, cx));
            let reset_btn = (overridden || changed_default).then(|| {
                let mut paths = vec![toggle_path];
                if let Some(vp) = version_path {
                    paths.push(vp);
                }
                self.wine_reset_button(format!("reset-{toggle_path}"), paths, cx)
            });
            let switch = Switch::new(ElementId::Name(format!("wine-sw-{toggle_path}").into()))
                .checked(checked)
                .disabled(disabled)
                .on_click(cx.listener(move |this, val: &bool, window, cx| {
                    this.write(toggle_path, Value::Bool(*val), window, cx);
                }));

            card = push_row(
                card,
                h_flex()
                    .id(ElementId::Name(format!("row-{toggle_path}").into()))
                    .w_full()
                    .flex_wrap()
                    .px_4()
                    .py_3()
                    .gap_2p5()
                    .items_center()
                    .justify_between()
                    .when(highlighted, |d| d.bg(primary.opacity(0.14)))
                    .when(!highlighted && changed_default, |d| {
                        d.bg(warning.opacity(0.08))
                            .border_l_2()
                            .border_color(warning)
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
                                muted_fg,
                            ))
                            .children(tag_el)
                            .children(overridden_pill),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .children(reset_btn)
                            .children(version_select)
                            .child(switch),
                    )
                    .into_any_element(),
            );
        }

        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(
                    t("settings.wine.runtime_tuning"),
                    None,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }

    fn wine_group_override_state(&self, paths: &[&'static str]) -> (bool, bool, bool) {
        let mut overridden = false;
        let mut changed_default = false;
        let mut highlighted = false;
        for path in paths {
            if self.highlighted_field == Some(*path) {
                highlighted = true;
            }
            if let Some(spec) = crate::registry::find(path) {
                if self.is_overridden(spec) {
                    overridden = true;
                }
                if self.is_changed_from_default(spec) {
                    changed_default = true;
                }
            }
        }
        (overridden, changed_default, highlighted)
    }

    #[allow(clippy::too_many_arguments)]
    fn wine_chip_row(
        &self,
        id_prefix: &'static str,
        label: SharedString,
        chips: Div,
        state: (bool, bool, bool),
        reset_paths: Vec<&'static str>,
        warning: gpui_kit::Hsla,
        primary: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let (overridden, changed_default, highlighted) = state;
        let overridden_pill =
            overridden.then(|| semantic_pill_tag(t("settings.field.overridden"), warning, cx));
        let reset_btn = (overridden || changed_default)
            .then(|| self.wine_reset_button(format!("reset-{id_prefix}"), reset_paths, cx));
        h_flex()
            .w_full()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_2p5()
            .items_center()
            .justify_between()
            .when(highlighted, |d| d.bg(primary.opacity(0.14)))
            .when(!highlighted && changed_default, |d| {
                d.bg(warning.opacity(0.08))
                    .border_l_2()
                    .border_color(warning)
            })
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(div().text_sm().font_medium().child(label))
                    .children(overridden_pill),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1p5()
                    .children(reset_btn)
                    .child(chips),
            )
    }

    fn wine_reset_button(
        &self,
        id: String,
        paths: Vec<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new(ElementId::Name(id.into()))
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .tooltip(t("settings.field.use_default"))
            .on_click(cx.listener(move |this, _, window, cx| {
                for path in &paths {
                    if let Some(spec) = crate::registry::find(path)
                        && (this.is_overridden(spec) || this.is_changed_from_default(spec))
                    {
                        this.reset_field(path, window, cx);
                    }
                }
            }))
            .into_any_element()
    }

    fn wine_multi_chip(
        &self,
        id: String,
        label: SharedString,
        tooltip: Option<SharedString>,
        active: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let theme = cx.theme();
        let primary = theme.primary;
        let border = hairline_strong(cx);
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let hover = hover_wash(cx);
        h_flex()
            .id(ElementId::Name(id.into()))
            .items_center()
            .gap_1()
            .px_2p5()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .whitespace_nowrap()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .when_some(tooltip, |d, tip| {
                d.tooltip(move |window, cx| crate::widgets::plain_tooltip(tip.clone(), window, cx))
            })
            .when(active, |d| {
                d.bg(primary.opacity(0.18))
                    .border_color(primary)
                    .text_color(active_fg)
                    .font_semibold()
                    .child(Icon::new(IconName::Check).size(rems(0.72)))
            })
            .when(!active, |d| {
                d.bg(theme.background.opacity(0.45))
                    .border_color(border)
                    .text_color(theme.muted_foreground)
                    .hover(move |s| s.bg(hover).text_color(theme.foreground))
            })
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(label)
    }
}
