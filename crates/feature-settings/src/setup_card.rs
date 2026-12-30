//! The game page's Setup card: what the game's own settings change from the
//! game defaults, by section ("Wine: Wine version, Esync") plus panel overrides
//! (HUD, Frame Generation, OptiScaler, vkBasalt, Emulator), each opening its
//! exact section or sub-tab, and the way to every setting and to the "Changed"
//! list. It reads the same registry and overrides as the settings page, so both
//! always agree on what changed.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::{GameId, Runner};
use irori_settings_schema::{GameSettings, GameSettingsOverrides};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate};

use crate::registry::{FIELDS, FieldKind, FieldSection, FieldSpec};
use crate::value::{effective_overrides, get_path};
use crate::widgets::muted;

/// Fields named in a section's line before "and N more".
const NAMED: usize = 3;

/// Panel-owned override keys that are rendered by dedicated panels rather than
/// individual registry rows on a game's settings page.
#[derive(Clone)]
struct PanelOverrideChip {
    label: SharedString,
    detail: SharedString,
    route: &'static str,
}

/// The game's changed settings by section, in the settings page's order:
/// fields a game can set whose override differs from the defaults. Panels,
/// actions, and `frame_generation` fields (handled as dedicated panel
/// overrides below to avoid double-counting `iroriLsfg`/`iroriSmoothMotion`)
/// are left out; so are fields that do nothing for a Steam game when `steam`.
#[cfg(test)]
pub fn changed_sections(
    defaults: &GameSettings,
    overrides: &GameSettingsOverrides,
    steam: bool,
    aurelia_launch: bool,
) -> Vec<(FieldSection, Vec<&'static FieldSpec>)> {
    if overrides.0.is_empty() {
        return Vec::new();
    }
    let changed = effective_overrides(defaults, overrides);
    changed_sections_with_keys(defaults, overrides, &changed, steam, aurelia_launch)
}

fn changed_sections_with_keys(
    defaults: &GameSettings,
    overrides: &GameSettingsOverrides,
    changed: &[String],
    steam: bool,
    aurelia_launch: bool,
) -> Vec<(FieldSection, Vec<&'static FieldSpec>)> {
    if changed.is_empty() {
        return Vec::new();
    }
    let defaults_json = serde_json::to_value(defaults).unwrap_or_default();
    let effective = serde_json::to_value(overrides.apply(defaults)).unwrap_or_default();
    let mut out: Vec<(FieldSection, Vec<&'static FieldSpec>)> = Vec::new();
    for spec in FIELDS.iter().filter(|f| {
        f.applies_to_game(true)
            && !matches!(f.kind, FieldKind::Panel(_) | FieldKind::Action(_))
            && f.group != "settings.group.frame_generation"
            && (!steam || f.applies_to_steam_for(aurelia_launch))
            && changed.iter().any(|k| k == f.override_key())
            && get_path(&defaults_json, f.path) != get_path(&effective, f.path)
    }) {
        match out.iter_mut().find(|(s, _)| *s == spec.section) {
            Some((_, fields)) => fields.push(spec),
            None => out.push((spec.section, vec![spec])),
        }
    }
    out
}

/// Dedicated panel and emulator overrides active on this game, counted once
/// each without duplicating registry rows.
fn changed_panel_overrides(changed: &[String], steam: bool) -> Vec<PanelOverrideChip> {
    if changed.is_empty() {
        return Vec::new();
    }
    const ENTRIES: &[(&str, bool, &str, bool, &str)] = &[
        (
            "iroriGameHud",
            true,
            "hud",
            true,
            "settings.page.performance_hud",
        ),
        ("iroriOptiscaler", true, "optiscaler", false, "OptiScaler"),
        (
            "iroriLsfg",
            true,
            "frame-gen",
            true,
            "settings.framegen.title",
        ),
        ("iroriAfmf", true, "frame-gen", false, "AFMF"),
        (
            "iroriSmoothMotion",
            true,
            "frame-gen",
            false,
            "Smooth Motion",
        ),
        ("iroriVkBasalt", true, "vkbasalt", false, "vkBasalt"),
        (
            "iroriEngine",
            false,
            "changed",
            true,
            "settings.game.changed.emulator",
        ),
        (
            "iroriEngineVersion",
            false,
            "changed",
            true,
            "settings.game.changed.emulator_version",
        ),
        (
            "iroriEngineOptions",
            false,
            "changed",
            true,
            "settings.game.changed.emulator_options",
        ),
        (
            "iroriEngineOwnSettings",
            false,
            "changed",
            true,
            "settings.game.changed.emulator_own_settings",
        ),
        (
            "iroriExoUseNativeScript",
            false,
            "changed",
            true,
            "settings.game.changed.exo_native_script",
        ),
    ];
    ENTRIES
        .iter()
        .filter(|&&(key, steam_ok, ..)| (!steam || steam_ok) && changed.iter().any(|k| k == key))
        .map(|&(_, _, route, is_key, text)| {
            let label = if is_key {
                t(text)
            } else {
                SharedString::new_static(text)
            };
            PanelOverrideChip {
                detail: label.clone(),
                label,
                route,
            }
        })
        .collect()
}

/// The game settings section (route id) a field section opens.
pub fn section_route(section: FieldSection) -> &'static str {
    match section {
        FieldSection::Wine => "wine",
        FieldSection::Performance => "performance",
        FieldSection::Gpu => "gpu",
        FieldSection::Launch => "launch",
        FieldSection::CloudSaves => "saves",
        FieldSection::Artwork => "art",
        _ => "",
    }
}

/// Route id for a group of changed fields in `section`, splitting Replay and
/// Gamescope fields to their exact routes.
fn fields_route(section: FieldSection, fields: &[&FieldSpec]) -> &'static str {
    if section == FieldSection::Performance && !fields.is_empty() {
        if fields.iter().all(|f| f.group == "settings.group.gamescope") {
            return "gamescope";
        }
        if fields.iter().all(|f| f.path.starts_with("iroriReplay.")) {
            return "replay";
        }
    }
    section_route(section)
}

/// "Wine version, Esync and 2 more" for one section's line.
fn named(fields: &[&FieldSpec]) -> SharedString {
    let labels: Vec<String> = fields
        .iter()
        .take(NAMED)
        .map(|f| t(f.label).to_string())
        .collect();
    let list = labels.join(&t("settings.setup.separator"));
    match fields.len().saturating_sub(NAMED) {
        0 => list.into(),
        more => t_args(
            "settings.setup.and_more",
            &[("list", &list), ("count", &more.to_string())],
        ),
    }
}

/// The Setup card of one game.
pub struct SetupCard {
    id: GameId,
    sections: Vec<(FieldSection, Vec<&'static FieldSpec>)>,
    panels: Vec<PanelOverrideChip>,
    _subscriptions: Vec<Subscription>,
}

impl SetupCard {
    pub fn new(id: GameId, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let (sections, panels) = Self::compute(&id, cx);
        Self {
            id,
            sections,
            panels,
            _subscriptions: vec![cx.observe(&settings, |this, _, cx| {
                let (sections, panels) = Self::compute(&this.id, cx);
                this.sections = sections;
                this.panels = panels;
                cx.notify();
            })],
        }
    }

    fn compute(
        id: &GameId,
        cx: &App,
    ) -> (
        Vec<(FieldSection, Vec<&'static FieldSpec>)>,
        Vec<PanelOverrideChip>,
    ) {
        let b = backend(cx);
        let overrides = b.settings.overrides(id);
        if overrides.0.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let app = b.settings.app();
        let defaults = app.game.clone();
        let is_steam = id.runner == Runner::Steam;
        let aurelia_launch = app.steam_use_aurelia && app.steam_aurelia_launch;
        let changed = effective_overrides(&defaults, &overrides);
        let sections =
            changed_sections_with_keys(&defaults, &overrides, &changed, is_steam, aurelia_launch);
        let panels = changed_panel_overrides(&changed, is_steam);
        (sections, panels)
    }
}

/// The Setup card of `id`, for the game page (through
/// `irori_ui::hooks::game_setup`).
pub fn setup_card(id: GameId, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| SetupCard::new(id, cx)).into()
}

impl Render for SetupCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count: usize =
            self.sections.iter().map(|(_, f)| f.len()).sum::<usize>() + self.panels.len();
        let th = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted_fg = th.muted_foreground;
        let chip_btn =
            |elem_id: String, label: SharedString, tip: SharedString, route: &'static str| {
                let id = self.id.clone();
                Button::new(ElementId::Name(elem_id.into()))
                    .xsmall()
                    .outline()
                    .rounded_full()
                    .label(label)
                    .tooltip(tip)
                    .on_click(move |_, _, cx| {
                        navigate(Route::GameSettings(id.clone(), route.into()), cx)
                    })
            };
        let section_chips = self
            .sections
            .iter()
            .enumerate()
            .map(|(ix, (section, fields))| {
                let label: SharedString = if fields.len() == 1 {
                    t(fields[0].label)
                } else {
                    format!("{} ({})", section.label(), fields.len()).into()
                };
                chip_btn(
                    format!("setup-section-{ix}"),
                    label,
                    named(fields),
                    fields_route(*section, fields),
                )
            });
        let panel_chips = self.panels.iter().enumerate().map(|(ix, chip)| {
            chip_btn(
                format!("setup-panel-{ix}"),
                chip.label.clone(),
                chip.detail.clone(),
                chip.route,
            )
        });
        let all = {
            let id = self.id.clone();
            Button::new("setup-all")
                .outline()
                .small()
                .rounded_full()
                .flex_1()
                .icon(IconName::Settings2)
                .label(t("settings.setup.all"))
                .on_click(move |_, _, cx| navigate(Route::GameSettings(id.clone(), "".into()), cx))
        };
        let saves = {
            let id = self.id.clone();
            Button::new("setup-open-saves")
                .outline()
                .small()
                .rounded_full()
                .flex_1()
                .icon(IconName::FolderOpen)
                .label(t("settings.setup.saves"))
                .tooltip(t("settings.field.saves_path.label"))
                .on_click(move |_, window, cx| {
                    irori_ui::save_backups_menu::open_save_folder(&id, window, cx);
                })
        };
        let review = (count > 0).then(|| {
            let id = self.id.clone();
            Button::new("setup-changed")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::RotateCcw)
                .label(t("settings.setup.review"))
                .on_click(move |_, _, cx| {
                    navigate(Route::GameSettings(id.clone(), "changed".into()), cx)
                })
        });
        let header = if count == 0 {
            muted(t("settings.setup.defaults"), cx)
                .text_xs()
                .truncate()
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().font_semibold().text_color(muted_fg).child(
                            if count == 1 {
                                t("settings.setup.changed_one")
                            } else {
                                t_args(
                                    "settings.setup.changed_other",
                                    &[("count", &count.to_string())],
                                )
                            },
                        ))
                        .children(review),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_1p5()
                        .children(section_chips)
                        .children(panel_chips),
                )
                .into_any_element()
        };
        v_flex()
            .w_full()
            .pt_3()
            .gap_2p5()
            .border_t_1()
            .border_color(hairline)
            .child(header)
            .child(h_flex().w_full().gap_2().child(all).child(saves))
    }
}

#[cfg(test)]
mod tests;
