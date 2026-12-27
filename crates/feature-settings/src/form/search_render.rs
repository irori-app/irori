//! Clean, domain-grouped search results renderer for per-game and global
//! [`SettingsForm`] (`FormFilter::Query`).
//!
//! Collapses full-bleed studios (`Gamescope`, `FPS overlay`, `OptiScaler`,
//! `Clips`, `Saves`, `Artwork`, controller studios) into compact 1-line jump
//! rows instead of embedding 900 px panels inline, renders the unified
//! `Frame rate` card once, and keeps normal settings directly editable inline
//! with a 1-click jump to their home tab.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::registry::{FieldKind, FieldSection, FieldSpec, PanelKind};
use crate::widgets::neutral_pill_tag;

use super::render::{capsule_btn, divided_card};
use super::{JumpToField, SettingsForm};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchBucket {
    Compatibility,
    Launch,
    Performance,
    FpsOverlay,
    OptiScaler,
    Clips,
    Saves,
    Artwork,
}

impl SearchBucket {
    const ALL: [Self; 8] = [
        Self::Compatibility,
        Self::Launch,
        Self::Performance,
        Self::FpsOverlay,
        Self::OptiScaler,
        Self::Clips,
        Self::Saves,
        Self::Artwork,
    ];

    fn for_spec(spec: &FieldSpec) -> Self {
        match spec.section {
            FieldSection::Wine => Self::Compatibility,
            FieldSection::Launch => Self::Launch,
            FieldSection::Gpu => Self::Performance,
            FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
                Some("hud") => Self::FpsOverlay,
                Some("optiscaler") => Self::OptiScaler,
                Some("replay") => Self::Clips,
                _ => Self::Performance,
            },
            FieldSection::CloudSaves => Self::Saves,
            FieldSection::Artwork => Self::Artwork,
            _ => Self::Launch,
        }
    }

    fn meta(self) -> (&'static str, IconName, SharedString) {
        match self {
            Self::Compatibility => ("compat", IconName::Wine, t("settings.game.section.wine")),
            Self::Launch => (
                "launch",
                IconName::Rocket,
                t("settings.game.section.launch"),
            ),
            Self::Performance => (
                "perf",
                IconName::Monitor,
                if cfg!(windows) {
                    t("settings.game.section.display_gpu")
                } else {
                    t("settings.game.section.display_perf")
                },
            ),
            Self::FpsOverlay => (
                "hud",
                IconName::Activity,
                t("settings.page.performance_hud"),
            ),
            Self::OptiScaler => (
                "optiscaler",
                IconName::Scaling,
                t("settings.group.optiscaler"),
            ),
            Self::Clips => ("clips", IconName::Video, t("settings.game.section.clips")),
            Self::Saves => ("saves", IconName::Cloud, t("settings.game.section.saves")),
            Self::Artwork => (
                "artwork",
                IconName::Images,
                t("settings.game.section.artwork"),
            ),
        }
    }
}

struct BucketGroup {
    open_btn_id: String,
    icon: IconName,
    label: SharedString,
    items: Vec<&'static FieldSpec>,
}

fn is_studio_jump_panel(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::PerformanceHud
                | PanelKind::WebDebrid
                | PanelKind::Replay
                | PanelKind::Optiscaler
                | PanelKind::SaveBackups
                | PanelKind::Artwork
                | PanelKind::ButtonMap
                | PanelKind::GameRemaps
                | PanelKind::Controllers
                | PanelKind::ControllerTest
        )
    )
}

fn is_inline_game_search_panel(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::HowItStarts
                | PanelKind::LaunchPrograms
                | PanelKind::UserActions
                | PanelKind::LaunchPresets
                | PanelKind::SaveSync
                | PanelKind::SteamLaunchOptions
                | PanelKind::Umu
        )
    )
}

impl SettingsForm {
    /// Context-aware search filter for `FormFilter::Query`: suppresses raw
    /// legacy `iroriReplay.*` rows (owned by `ReplayPanel`) and hides
    /// hardware-blocked or runner/platform-inapplicable fields on per-game
    /// views while keeping dependent child toggles discoverable.
    pub(super) fn matches_search_query(&self, f: &FieldSpec, q: &str) -> bool {
        // Replay subkeys only exist in storage. Send matching searches to the
        // one editable panel rather than exposing duplicate, disconnected rows.
        let replay_match = f.path == "panel.replay"
            && crate::registry::FIELDS
                .iter()
                .any(|key| key.path.starts_with("iroriReplay.") && key.matches(q));
        if !replay_match && !f.matches(q) {
            return false;
        }
        if f.path.starts_with("iroriReplay.")
            && matches!(
                self.target,
                super::FormTarget::Game(_) | super::FormTarget::Defaults
            )
        {
            return false;
        }
        if f.path == "iroriScControllerProfile"
            && !self.sc_controller.available
            && !self.is_overridden(f)
        {
            return false;
        }
        if let super::FormTarget::Game(id) = &self.target
            && !self.is_overridden(f)
            && (self.hardware_blocked(f)
                || super::control_helpers::hidden_for_saves_context(
                    f,
                    id.runner.clone(),
                    self.supports_cloud_saves,
                    self.offers_save_backups,
                )
                || super::control_helpers::hidden_for_search_context(
                    f,
                    id.runner.clone(),
                    self.native,
                    &self.effective.wine_version,
                ))
        {
            return false;
        }
        true
    }

    pub(super) fn render_game_search_results(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let groups = SearchBucket::ALL.into_iter().filter_map(|bucket| {
            let items: Vec<&'static FieldSpec> = fields
                .iter()
                .copied()
                .filter(|f| SearchBucket::for_spec(f) == bucket)
                .collect();
            if items.is_empty() {
                return None;
            }
            let (id, icon, label) = bucket.meta();
            Some(BucketGroup {
                open_btn_id: format!("search-open-bucket-{id}"),
                icon,
                label,
                items,
            })
        });
        self.render_search_buckets(groups, true, window, cx)
    }

    pub(super) fn render_global_search_results(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        use crate::view::SettingsSection;

        let mut buckets: Vec<(SettingsSection, Vec<&'static FieldSpec>)> = Vec::new();
        for &spec in fields {
            let (section, _) = SettingsSection::home_for_spec(spec);
            if let Some((_, list)) = buckets.iter_mut().find(|(s, _)| *s == section) {
                list.push(spec);
            } else {
                buckets.push((section, vec![spec]));
            }
        }
        let groups = buckets
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(section, items)| BucketGroup {
                open_btn_id: format!("search-open-global-{}", section.id()),
                icon: section.icon(),
                label: if items
                    .iter()
                    .all(|f| crate::layout::subtab_of(f) == Some("downloads"))
                {
                    t("settings.group.downloads")
                } else {
                    section.label()
                },
                items,
            });
        self.render_search_buckets(groups, false, window, cx)
    }

    fn render_search_buckets(
        &self,
        groups: impl IntoIterator<Item = BucketGroup>,
        inline_game_panels: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let mut root = v_flex().w_full().gap_4();

        for group in groups {
            let first_spec = group.items[0];
            let only_jump_rows = group
                .items
                .iter()
                .all(|s| s.group == "settings.group.gamescope" || is_studio_jump_panel(s.kind));
            let mut section_col = v_flex().w_full().gap_2().child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(icon_halo(group.icon, c.primary, rems(1.4), cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted)
                                    .child(group.label),
                            ),
                    )
                    .when(!only_jump_rows, |hdr| {
                        hdr.child(capsule_btn(
                            ElementId::Name(group.open_btn_id.into()),
                            CapsuleBtnVariant::Ghost,
                            Size::XSmall,
                            Some(IconName::ChevronRight),
                            Some(t("settings.search.open_section")),
                            Box::new(cx.listener(move |_, _, _, cx| {
                                cx.emit(JumpToField(first_spec));
                            })),
                        ))
                    }),
            );

            let mut card_rows: Vec<AnyElement> = Vec::new();
            let mut i = 0;
            while i < group.items.len() {
                let spec = group.items[i];
                if spec.group == "settings.group.frame_rate" {
                    if !card_rows.is_empty() {
                        section_col =
                            section_col.child(divided_card(std::mem::take(&mut card_rows), cx));
                    }
                    section_col = section_col.child(self.render_frame_rate_card(window, cx));
                    while i < group.items.len()
                        && group.items[i].group == "settings.group.frame_rate"
                    {
                        i += 1;
                    }
                    continue;
                }
                if spec.group == "settings.group.gamescope" {
                    let start = i;
                    while i < group.items.len()
                        && group.items[i].group == "settings.group.gamescope"
                    {
                        i += 1;
                    }
                    card_rows.push(self.render_jump_row(
                        "gamescope-studio",
                        t("settings.group.gamescope"),
                        Some(format!("{}", i - start).into()),
                        spec,
                        cx,
                    ));
                    continue;
                }
                if is_studio_jump_panel(spec.kind) {
                    card_rows.push(self.render_jump_row(
                        spec.path,
                        spec.label_text(),
                        None,
                        spec,
                        cx,
                    ));
                    i += 1;
                    continue;
                }
                if inline_game_panels && is_inline_game_search_panel(spec.kind) {
                    let path = spec.path;
                    card_rows.push(
                        div()
                            .id(ElementId::Name(format!("row-{path}").into()))
                            .debug_selector(move || format!("row-{path}"))
                            .w_full()
                            .px_4()
                            .py_3()
                            .children(self.panels.get(path).cloned())
                            .into_any_element(),
                    );
                    i += 1;
                    continue;
                }
                card_rows.push(self.render_field(spec, false, window, cx));
                i += 1;
            }
            if !card_rows.is_empty() {
                section_col = section_col.child(divided_card(card_rows, cx));
            }
            root = root.child(section_col);
        }

        root
    }

    fn render_jump_row(
        &self,
        id_suffix: &'static str,
        label: SharedString,
        badge: Option<SharedString>,
        spec: &'static FieldSpec,
        cx: &Context<Self>,
    ) -> AnyElement {
        h_flex()
            .id(ElementId::Name(format!("search-jump-{id_suffix}").into()))
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().font_medium().truncate().child(label))
                    .when_some(badge, |row, text| row.child(neutral_pill_tag(text, cx))),
            )
            .child(capsule_btn(
                ElementId::Name(format!("search-jump-btn-{id_suffix}").into()),
                CapsuleBtnVariant::Outline,
                Size::XSmall,
                Some(IconName::ChevronRight),
                Some(t("settings.search.open_section")),
                Box::new(cx.listener(move |_, _, _, cx| cx.emit(JumpToField(spec)))),
            ))
            .into_any_element()
    }
}
