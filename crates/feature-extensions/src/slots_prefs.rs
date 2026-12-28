//! Tactile 6-slot `PackSlotsPrefs` visual selector, 4-color `ThemeSeed`
//! swatches, live theme/asset apply helpers, and safe pack uninstall dialogs
//! embedded in `Settings > Appearance` and Big Picture settings.

#[path = "slots_prefs_panel.rs"]
mod panel;

use irori_packs::composition::PackComposition;
use std::collections::BTreeMap;
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Rgba, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core::settings::PackSlotsPrefs;
use irori_packs::{InstalledPack, PreviewMode, ThemeSeed, parse_hex_rgba};
use irori_services::Backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant, ConfirmModalSpec, Pill, PillTone,
    SectionCard, heading_xs, muted_xs, open_confirm_modal, status_banner, title_sm,
    tonal_pill_surface,
};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::i18n::{language, t, t_args};
use irori_ui::style::visible_size;
use irori_ui::surface::{hairline_color, hairline_strong, icon_halo};
use irori_ui::toast::notify_error;

use crate::state::manager_state::{ManagerState, PackAssetFlags, PackSlotKind};

pub use panel::{PackPanelSurface, PackSlotsPanel, bp_packs_panel_view, packs_settings_panel_view};

/// 4-color `ThemeSeed` swatch palette ready for GPUI rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeedSwatchColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub foreground: Hsla,
    pub accent: Hsla,
}

/// Off-thread snapshot of installed packs and discovered folder assets.
#[derive(Debug, Clone)]
pub struct PacksSnapshot {
    pub packs: Vec<InstalledPack>,
    pub assets: BTreeMap<String, PackAssetFlags>,
    pub preview_mode: PreviewMode,
}

/// Callback invoked when the user assigns or clears a single pack slot.
pub type SlotChangeFn = Rc<dyn Fn(PackSlotKind, Option<String>, &mut Window, &mut App)>;
/// Callback invoked when the user resets all pack slots to default.
pub type ResetSlotsFn = Rc<dyn Fn(&mut Window, &mut App)>;
/// Callback invoked when a pack action (`Validate` or `Remove`) is clicked.
pub type PackActionFn = Rc<dyn Fn(InstalledPack, &mut Window, &mut App)>;
/// Callback invoked when the user confirms removing a pack (`(pack_id, pack_name)`).
pub type PackUninstallConfirmFn = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

fn parse_seed_hex(raw: &str) -> Option<Hsla> {
    let (r, g, b, a) = parse_hex_rgba(raw).ok()?;
    Some(
        Rgba {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: f32::from(a) / 255.0,
        }
        .into(),
    )
}

/// Convert a [`ThemeSeed`] into 4 GPUI `Hsla` swatch colors.
pub fn seed_swatch_colors(seed: &ThemeSeed) -> Option<SeedSwatchColors> {
    Some(SeedSwatchColors {
        background: parse_seed_hex(&seed.background)?,
        surface: parse_seed_hex(&seed.surface)?,
        foreground: parse_seed_hex(&seed.foreground)?,
        accent: parse_seed_hex(&seed.accent)?,
    })
}

/// Resolve a 4-color swatch for `pack`, falling back to active theme tokens.
pub fn pack_swatch_colors(pack: &InstalledPack, cx: &App) -> SeedSwatchColors {
    pack.manifest
        .seed
        .as_ref()
        .and_then(seed_swatch_colors)
        .unwrap_or_else(|| default_theme_swatch_colors(cx))
}

/// 4-color swatch representing Irori's currently active default theme.
pub fn default_theme_swatch_colors(cx: &App) -> SeedSwatchColors {
    let theme = cx.theme();
    SeedSwatchColors {
        background: theme.background,
        surface: theme.secondary,
        foreground: theme.foreground,
        accent: theme.primary,
    }
}

/// Localized label for one [`PackSlotKind`].
pub fn slot_label(slot: PackSlotKind) -> SharedString {
    match slot {
        PackSlotKind::Primary => t("settings.addons.slot.primary"),
        PackSlotKind::Desktop => t("settings.addons.slot.desktop"),
        PackSlotKind::BigPicture => t("settings.addons.slot.bigpicture"),
        PackSlotKind::Icon => t("settings.addons.slot.icon"),
        PackSlotKind::Glyph => t("settings.addons.slot.glyph"),
        PackSlotKind::Sound => t("settings.addons.slot.sound"),
    }
}

/// Semantic icon for one [`PackSlotKind`].
pub fn slot_icon(slot: PackSlotKind) -> IconName {
    match slot {
        PackSlotKind::Primary => IconName::Sparkles,
        PackSlotKind::Desktop => IconName::Monitor,
        PackSlotKind::BigPicture => IconName::Tv,
        PackSlotKind::Icon => IconName::Palette,
        PackSlotKind::Glyph => IconName::Gamepad2,
        PackSlotKind::Sound => IconName::Volume2,
    }
}

/// Responsive column count for the 6-slot visual picker across narrow
/// (`960x600`), `16:10` Steam Deck (`1280x800`), `16:9`, `21:9`, and `32:9`.
pub fn slot_grid_columns(viewport_width_rems: f32) -> u16 {
    if viewport_width_rems < 46.0 {
        1
    } else if viewport_width_rems < 88.0 {
        2
    } else {
        3
    }
}

/// Responsive column count for installed pack cards.
pub fn pack_cards_columns(viewport_width_rems: f32) -> u16 {
    if viewport_width_rems < 46.0 {
        1
    } else if viewport_width_rems < 80.0 {
        2
    } else if viewport_width_rems < 112.0 {
        3
    } else {
        4
    }
}

/// Visible window width in `rem` (subtracting Linux CSD shadow via `visible_size`).
pub fn viewport_width_rems(window: &Window) -> f32 {
    let rem = f32::from(window.rem_size()).max(1.0);
    f32::from(visible_size(window).width) / rem
}

/// Render a 4-color `ThemeSeed` swatch pill (`rounded_full()` + `hairline()`).
pub fn render_seed_swatch(colors: SeedSwatchColors, dot_rem: f32, cx: &App) -> AnyElement {
    let border = hairline_strong(cx);
    let dot = |color: Hsla| {
        div()
            .size(rems(dot_rem))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(color)
            .flex_shrink_0()
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(cx.theme().background)
        .border_1()
        .border_color(hairline_color(cx))
        .child(dot(colors.background))
        .child(dot(colors.surface))
        .child(dot(colors.foreground))
        .child(dot(colors.accent))
        .into_any_element()
}

/// Load installed packs and their discovered asset capabilities off the UI thread.
pub fn load_packs_snapshot(cx: &App) -> irori_ui::BackendTask<Option<PacksSnapshot>> {
    let backend = irori_ui::backend(cx);
    let svc = backend.packs.clone();
    irori_ui::state::run_infallible(cx, async move {
        let res = backend
            .spawn_blocking(move || {
                let inventory = svc.inventory();
                let packs = inventory.entries().to_vec();
                let mut assets = BTreeMap::new();
                for pack in &packs {
                    let Some(discovered) = inventory.assets(&pack.manifest.id) else {
                        continue;
                    };
                    assets.insert(
                        pack.manifest.id.clone(),
                        PackAssetFlags::from_manifest_and_assets(&pack.manifest, discovered),
                    );
                }
                PacksSnapshot {
                    packs,
                    assets,
                    preview_mode: svc.preview_mode(),
                }
            })
            .await;
        match res {
            Ok(snap) => snap,
            Err(e) => {
                tracing::warn!("loading installed packs failed: {e}");
                PacksSnapshot {
                    packs: Vec::new(),
                    assets: BTreeMap::new(),
                    preview_mode: PreviewMode::None,
                }
            }
        }
    })
}

/// Remove an installed pack off the UI thread and scrub orphaned references.
pub fn uninstall_pack_async(
    pack_id: String,
    mut current_slots: PackSlotsPrefs,
    cx: &App,
) -> irori_ui::BackendTask<Result<PackSlotsPrefs>> {
    let backend = irori_ui::backend(cx);
    let svc = backend.packs.clone();
    irori_ui::run(cx, async move {
        backend
            .spawn_blocking(move || {
                svc.uninstall_cleaning_slots(&pack_id, Some(&mut current_slots))?;
                Ok(current_slots)
            })
            .await
            .map_err(|e| anyhow::anyhow!("pack uninstall task failed: {e}"))?
    })
}

/// Each GPUI application owns its own sequence. Even A -> B -> A cannot
/// resurrect the first A after a refresh or a second selection.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct SlotRequest(u64);
impl gpui_kit::Global for SlotRequest {}

impl SlotRequest {
    fn begin(cx: &mut App) -> Self {
        let next = Self(
            cx.try_global::<Self>()
                .copied()
                .unwrap_or_default()
                .0
                .wrapping_add(1),
        );
        cx.set_global(next);
        next
    }
    fn is_current(self, cx: &App) -> bool {
        cx.try_global::<Self>() == Some(&self)
    }
}

/// Persist the selection and load only the effective desktop and icon packs.
/// Catalog previews are temporary and own their sentinel until Keep or Discard.
pub fn apply_pack_slots_live(
    backend: &Backend,
    pack_apply: PackApplyCallbacks,
    next_slots: PackSlotsPrefs,
    window: &mut Window,
    cx: &mut App,
) {
    if backend.boot_guard.is_suppressed() {
        return;
    }
    let request = SlotRequest::begin(cx);
    if backend.settings.app().ui.pack_slots != next_slots {
        backend
            .settings
            .update_app(|s| s.ui.pack_slots = next_slots.clone());
    }
    let b = backend.clone();
    let svc = b.packs.clone();
    let selected = next_slots.clone();
    let task = irori_ui::run(cx, async move {
        b.spawn_blocking(move || {
            let revision = svc.inventory_revision();
            let view = PackComposition::active(&svc, &selected);
            (revision, irori_ui::pack_theme::load_desktop_assets(&view))
        })
        .await
        .map_err(Into::into)
    });
    let b = backend.clone();
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(err) = cx.update(|window, cx| {
                if !request.is_current(cx) || b.settings.app().ui.pack_slots != next_slots {
                    return;
                }
                let state = crate::trial_bar::current_trial_state(cx);
                if state.is_visible() || state.is_busy() || b.boot_guard.is_suppressed() {
                    return;
                }
                match result {
                    Ok((rev, _)) if b.packs.inventory_revision() != rev => {
                        apply_pack_slots_live(&b, pack_apply, next_slots, window, cx);
                    }
                    Ok((_, (desktop, icons))) => {
                        irori_ui::pack_theme::stage_active_pack(desktop, cx);
                        pack_apply.swap_icons(icons, cx);
                        pack_apply.invalidate_sounds();
                        irori_ui::theme::apply(&b.settings.app().ui, Some(window), cx);
                    }
                    Err(err) => {
                        notify_error(t("settings.addons.packs.apply_failed"), &err, window, cx)
                    }
                }
            }) {
                tracing::debug!("window closed before applying pack slots: {err:#}");
            }
        })
        .detach();
}

/// Open the safe pack uninstall confirmation modal explicitly stating that
/// games, `UserData`, and `GameSettings` are preserved.
pub fn open_pack_uninstall_dialog(
    pack_id: String,
    pack_name: String,
    on_confirm: PackUninstallConfirmFn,
    window: &mut Window,
    cx: &mut App,
) {
    let spec = ConfirmModalSpec::new(
        "addons-uninstall-pack",
        IconName::Trash,
        t_args(
            "settings.addons.uninstall.pack_title",
            &[("name", &pack_name)],
        ),
        t_args(
            "settings.addons.uninstall.pack_body",
            &[("name", &pack_name)],
        ),
        t("settings.addons.uninstall.cancel"),
        t("settings.addons.uninstall.confirm"),
    )
    .danger(true);

    open_confirm_modal(
        spec,
        Rc::new(move |window, cx| on_confirm(pack_id.clone(), pack_name.clone(), window, cx)),
        window,
        cx,
    );
}

/// Render `--safe-mode` and `--pack-dev` status banners for pack panels.
pub fn render_packs_banners(state: &ManagerState, cx: &App) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if state.safe_mode {
        out.push(status_banner(
            ElementId::Name(SharedString::new_static("addons-packs-safe-mode")),
            IconName::ShieldAlert,
            PillTone::Warning,
            t("settings.addons.packs.safe_mode_banner"),
            None,
            cx,
        ));
    }
    if let Some(dir) = state.effective_pack_dev_dir() {
        let path = dir.to_string_lossy().into_owned();
        out.push(status_banner(
            ElementId::Name(SharedString::new_static("addons-packs-dev-watch")),
            IconName::FlaskConical,
            PillTone::Info,
            t_args("settings.addons.packs.dev_banner", &[("path", &path)]),
            None,
            cx,
        ));
    }
    out
}

fn render_slot_card(
    slot: PackSlotKind,
    state: &ManagerState,
    disabled: bool,
    on_change: SlotChangeFn,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let lang = language();
    let explicit = slot.explicit(&state.slots);
    let effective = slot.effective(&state.slots);
    let inherited = slot.is_inherited(&state.slots);
    let effective_pack = effective.and_then(|id| state.pack_by_id(id)).filter(|p| {
        state
            .pack_assets
            .get(&p.manifest.id)
            .is_none_or(|flags| flags.supports_slot(slot))
    });
    let inherited = inherited && effective_pack.is_some();
    let swatch = effective_pack
        .map(|p| pack_swatch_colors(p, cx))
        .unwrap_or_else(|| default_theme_swatch_colors(cx));

    let status_text = match (effective_pack, inherited) {
        (Some(pack), true) => t_args(
            "settings.addons.slots.inherited_pack",
            &[("name", pack.manifest.localized_name(&lang))],
        ),
        (Some(pack), false) => t_args(
            "settings.addons.slots.active_pack",
            &[("name", pack.manifest.localized_name(&lang))],
        ),
        (None, _) if explicit.is_some() && !slot.uses_builtin(&state.slots) => t_args(
            "settings.addons.slots.unavailable",
            &[("name", explicit.unwrap_or_default())],
        ),
        (None, _) => t("settings.addons.slots.default_active"),
    };

    let candidates = state.eligible_packs_for_slot(slot);
    let mut chips: Vec<AnyElement> = Vec::with_capacity(candidates.len() + 2);
    let mut choice = |key: &'static str, id: &str, value: Option<&'static str>| {
        let cb = Rc::clone(&on_change);
        let selector = SharedString::from(format!("slot-{}-{id}", slot.id_str()));
        chips.push(
            tonal_pill_surface(
                ElementId::Name(selector.clone()),
                explicit == value,
                theme.primary,
                cx,
            )
            .debug_selector(move || selector.to_string())
            .min_h(rems(2.0))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.on_click(move |_, window, cx| cb(slot, value.map(String::from), window, cx))
            })
            .child(t(key))
            .into_any_element(),
        );
    };
    if slot != PackSlotKind::Primary {
        choice("settings.addons.slots.inherit_option", "inherit", None);
    }
    let builtin = (slot != PackSlotKind::Primary).then_some(PackSlotsPrefs::BUILTIN);
    let label = if slot == PackSlotKind::Primary {
        "settings.addons.slots.default_option"
    } else {
        "settings.addons.slots.default_active"
    };
    choice(label, "default", builtin);

    for pack in &candidates {
        let pack_id = pack.manifest.id.clone();
        let pack_label = SharedString::from(pack.manifest.localized_name(&lang).to_string());
        let chip_id = ElementId::Name(format!("slot-{}-{pack_id}", slot.id_str()).into());
        let cb_pack = Rc::clone(&on_change);
        chips.push(
            tonal_pill_surface(
                chip_id,
                explicit == Some(pack_id.as_str()),
                theme.primary,
                cx,
            )
            .min_h(rems(2.0))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.on_click(move |_, window, cx| cb_pack(slot, Some(pack_id.clone()), window, cx))
            })
            .when(pack.manifest.seed.is_some(), |el| {
                el.child(render_seed_swatch(pack_swatch_colors(pack, cx), 0.45, cx))
            })
            .child(div().min_w_0().truncate().child(pack_label))
            .into_any_element(),
        );
    }

    let accent = if effective.is_some() {
        theme.primary
    } else {
        theme.muted_foreground
    };

    v_flex()
        .id(ElementId::Name(
            format!("pack-slot-card-{}", slot.id_str()).into(),
        ))
        .debug_selector(move || format!("pack-slot-card-{}", slot.id_str()))
        .w_full()
        .min_w_0()
        .gap_2p5()
        .p_3()
        .rounded(theme.radius_lg)
        .bg(theme.secondary.opacity(0.42))
        .border_1()
        .border_color(if explicit.is_some() {
            theme.primary.opacity(0.45)
        } else {
            hairline_color(cx)
        })
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(icon_halo(slot_icon(slot), accent, rems(1.7), cx))
                        .child(title_sm(slot_label(slot)).min_w_0())
                        .when(inherited, |row| {
                            row.child(Pill::tonal(
                                t("settings.addons.slots.inherited"),
                                PillTone::Info,
                            ))
                        }),
                )
                .when(
                    effective_pack.is_some_and(|p| p.manifest.seed.is_some()),
                    |el| el.child(render_seed_swatch(swatch, 0.55, cx)),
                ),
        )
        .child(muted_xs(status_text, cx).min_w_0().truncate())
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(chips),
        )
        .when(candidates.is_empty(), |col| {
            col.child(muted_xs(t("settings.addons.slots.no_compatible_packs"), cx))
        })
        .into_any_element()
}

/// Render the full 6-slot visual [`PackSlotsPrefs`] selector card.
pub fn render_slots_section(
    state: &ManagerState,
    viewport_rem: f32,
    disabled: bool,
    on_change: SlotChangeFn,
    on_reset_all: ResetSlotsFn,
    cx: &App,
) -> AnyElement {
    let cols = slot_grid_columns(viewport_rem);
    let cards: Vec<AnyElement> = PackSlotKind::ALL
        .into_iter()
        .map(|slot| render_slot_card(slot, state, disabled, Rc::clone(&on_change), cx))
        .collect();

    let reset_btn = state.has_any_slot_assigned().then(|| {
        CapsuleBtn::outline(
            "addons-slots-reset-all",
            t("settings.addons.slots.reset_all"),
        )
        .btn_icon(IconName::RotateCcw)
        .debug("addons-slots-reset-all")
        .off(disabled)
        .on_press(move |_, window, cx| on_reset_all(window, cx))
        .into_any_element()
    });

    SectionCard::new()
        .id(ElementId::Name(SharedString::new_static(
            "addons-pack-slots-card",
        )))
        .debug_selector(SharedString::new_static("addons-pack-slots-card"))
        .title(t("settings.addons.slots.title"))
        .first(true)
        .padded(true)
        .opt_header_trailing(reset_btn)
        .row(
            div()
                .w_full()
                .grid()
                .grid_cols(cols)
                .gap_3()
                .children(cards)
                .into_any_element(),
        )
        .into_any_element()
}

fn render_pack_card(
    pack: &InstalledPack,
    lang: &str,
    on_validate: PackActionFn,
    on_remove: PackActionFn,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (owned_val, owned_rm) = (pack.clone(), pack.clone());
    let name = SharedString::from(pack.manifest.localized_name(lang).to_string());
    let desc = pack.manifest.localized_description(lang);
    let val_id = ElementId::Name(format!("pack-validate-{}", pack.manifest.id).into());
    let rm_id = ElementId::Name(format!("pack-remove-{}", pack.manifest.id).into());

    v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded(theme.radius_lg)
        .bg(theme.secondary.opacity(0.4))
        .border_1()
        .border_color(hairline_color(cx))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(title_sm(name).min_w_0())
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Pill::neutral(SharedString::from(format!(
                                        "v{}",
                                        pack.manifest.version
                                    )))
                                    .mono(),
                                )
                                .when(!pack.manifest.author.is_empty(), |row| {
                                    row.child(
                                        muted_xs(pack.manifest.author.clone(), cx)
                                            .min_w_0()
                                            .truncate(),
                                    )
                                }),
                        ),
                )
                .child(render_seed_swatch(pack_swatch_colors(pack, cx), 0.55, cx)),
        )
        .when(!desc.is_empty(), |col| {
            col.child(muted_xs(desc.to_string(), cx).min_w_0().truncate())
        })
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    heading_xs(pack.manifest.id.clone(), cx)
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .child(
                            CapsuleBtn::new(val_id, CapsuleBtnVariant::Outline)
                                .xs()
                                .btn_icon(IconName::Stethoscope)
                                .tip_a11y(t("settings.addons.packs.validate"))
                                .on_press(move |_, w, cx| on_validate(owned_val.clone(), w, cx)),
                        )
                        .child(
                            CapsuleBtn::new(rm_id, CapsuleBtnVariant::Ghost)
                                .xs()
                                .btn_icon(IconName::Trash)
                                .tip_a11y(t("settings.addons.packs.remove"))
                                .on_press(move |_, w, cx| on_remove(owned_rm.clone(), w, cx)),
                        ),
                ),
        )
        .into_any_element()
}

/// Render a card grid of installed packs with 4-color swatches, Validate, and Remove CTAs.
pub fn render_installed_packs_grid(
    packs: &[&InstalledPack],
    viewport_rem: f32,
    on_validate: PackActionFn,
    on_remove: PackActionFn,
    cx: &App,
) -> AnyElement {
    if packs.is_empty() {
        return div()
            .w_full()
            .px_4()
            .py_3()
            .child(muted_xs(t("settings.addons.packs.empty"), cx))
            .into_any_element();
    }
    let lang = language();
    let cols = pack_cards_columns(viewport_rem);
    let cards: Vec<AnyElement> = packs
        .iter()
        .map(|p| render_pack_card(p, &lang, Rc::clone(&on_validate), Rc::clone(&on_remove), cx))
        .collect();
    div()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap_3()
        .children(cards)
        .into_any_element()
}

#[cfg(test)]
#[path = "slots_prefs_tests.rs"]
mod tests;
