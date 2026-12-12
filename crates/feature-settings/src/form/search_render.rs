//! Clean, domain-grouped search results renderer for per-game [`SettingsForm`]
//! (`FormFilter::Query` on `FormTarget::Game`).
//!
//! Maps legacy `FieldSection` buckets to modern Game Settings sidebar sections,
//! collapses full-bleed studios (`Gamescope`, `FPS overlay`, `OptiScaler`,
//! `Clips`, `Saves`, `Artwork`) into compact 1-line jump rows instead of
//! embedding 900 px panels inline, renders the unified `Frame rate` card once,
//! and keeps normal settings directly editable inline with a 1-click jump to
//! their home tab.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::surface::{hairline_color, icon_halo};

use crate::registry::{FieldKind, FieldSection, FieldSpec, PanelKind};
use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag};

use super::{JumpToField, SettingsForm};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchBucket {
    Compatibility,
    Launch,
    Performance,
    FpsOverlay,
    Upscaling,
    Clips,
    Saves,
    Artwork,
}

impl SearchBucket {
    fn for_spec(spec: &FieldSpec) -> Self {
        match spec.section {
            FieldSection::Wine => Self::Compatibility,
            FieldSection::Launch => Self::Launch,
            FieldSection::Gpu => Self::Performance,
            FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
                Some("hud") => Self::FpsOverlay,
                Some("optiscaler") => Self::Upscaling,
                Some("replay") => Self::Clips,
                _ => Self::Performance,
            },
            FieldSection::CloudSaves => Self::Saves,
            FieldSection::Artwork => Self::Artwork,
            _ => Self::Launch,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Compatibility => t("settings.game.section.wine"),
            Self::Launch => t("settings.game.section.launch"),
            Self::Performance => {
                if cfg!(windows) {
                    t("settings.game.section.display_gpu")
                } else {
                    t("settings.game.section.display_perf")
                }
            }
            Self::FpsOverlay => t("settings.page.performance_hud"),
            Self::Upscaling => t("settings.game.section.upscaling_fg"),
            Self::Clips => t("settings.game.section.clips"),
            Self::Saves => t("settings.game.section.saves"),
            Self::Artwork => t("settings.game.section.artwork"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Compatibility => IconName::Wine,
            Self::Launch => IconName::Rocket,
            Self::Performance => IconName::Monitor,
            Self::FpsOverlay => IconName::Activity,
            Self::Upscaling => IconName::Scaling,
            Self::Clips => IconName::Video,
            Self::Saves => IconName::Cloud,
            Self::Artwork => IconName::Images,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Compatibility => "compat",
            Self::Launch => "launch",
            Self::Performance => "perf",
            Self::FpsOverlay => "hud",
            Self::Upscaling => "upscaling",
            Self::Clips => "clips",
            Self::Saves => "saves",
            Self::Artwork => "artwork",
        }
    }

    const ALL: [Self; 8] = [
        Self::Compatibility,
        Self::Launch,
        Self::Performance,
        Self::FpsOverlay,
        Self::Upscaling,
        Self::Clips,
        Self::Saves,
        Self::Artwork,
    ];
}

fn is_studio_jump_panel(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::PerformanceHud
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

impl SettingsForm {
    /// Context-aware search filter for `FormFilter::Query`: suppresses raw
    /// legacy `iroriReplay.*` rows (owned by `ReplayPanel`) and hides
    /// hardware-blocked or runner/platform-inapplicable fields on per-game
    /// views while keeping dependent child toggles discoverable.
    pub(super) fn matches_search_query(&self, f: &FieldSpec, q: &str) -> bool {
        if !f.matches(q) {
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
        if let super::FormTarget::Game(id) = &self.target
            && !self.is_overridden(f)
            && (self.hardware_blocked(f)
                || super::control_helpers::hidden_for_saves_context(
                    f,
                    id.runner,
                    self.supports_cloud_saves,
                    self.offers_save_backups,
                )
                || super::control_helpers::hidden_for_search_context(
                    f,
                    id.runner,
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
    ) -> gpui_kit::Div {
        let border = hairline_color(cx);
        let (muted_fg, primary) = {
            let th = cx.theme();
            (th.muted_foreground, th.primary)
        };
        let mut root = v_flex().w_full().gap_4();

        for bucket in SearchBucket::ALL {
            let items: Vec<&'static FieldSpec> = fields
                .iter()
                .copied()
                .filter(|f| SearchBucket::for_spec(f) == bucket)
                .collect();
            if items.is_empty() {
                continue;
            }
            let first_spec = items[0];
            let only_jump_rows = items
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
                            .child(icon_halo(bucket.icon(), primary, rems(1.4), cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child(bucket.label()),
                            ),
                    )
                    .when(!only_jump_rows, |hdr| {
                        hdr.child(
                            Button::new(ElementId::Name(
                                format!("search-open-bucket-{}", bucket.id()).into(),
                            ))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.search.open_section"))
                            .icon(IconName::ChevronRight)
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.emit(JumpToField(first_spec));
                                },
                            )),
                        )
                    }),
            );

            let mut card_rows: Vec<AnyElement> = Vec::new();
            let mut i = 0;
            while i < items.len() {
                let spec = items[i];
                if spec.group == "settings.group.frame_rate" {
                    if !card_rows.is_empty() {
                        section_col = section_col.child(Self::wrap_rows(card_rows, border, cx));
                        card_rows = Vec::new();
                    }
                    section_col = section_col.child(self.render_frame_rate_card(window, cx));
                    while i < items.len() && items[i].group == "settings.group.frame_rate" {
                        i += 1;
                    }
                    continue;
                }
                if spec.group == "settings.group.gamescope" {
                    let start = i;
                    while i < items.len() && items[i].group == "settings.group.gamescope" {
                        i += 1;
                    }
                    let matched = i - start;
                    card_rows.push(self.render_jump_row(
                        "gamescope-studio",
                        t("settings.group.gamescope"),
                        Some(format!("{matched}").into()),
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
                if matches!(
                    spec.kind,
                    FieldKind::Panel(
                        PanelKind::HowItStarts
                            | PanelKind::LaunchPrograms
                            | PanelKind::UserActions
                            | PanelKind::LaunchPresets
                            | PanelKind::SaveSync
                            | PanelKind::SteamLaunchOptions
                            | PanelKind::Umu
                    )
                ) {
                    let path = spec.path;
                    let el = div()
                        .id(ElementId::Name(format!("row-{path}").into()))
                        .debug_selector(move || format!("row-{path}"))
                        .w_full()
                        .px_4()
                        .py_3()
                        .children(self.panels.get(path).cloned())
                        .into_any_element();
                    card_rows.push(el);
                    i += 1;
                    continue;
                }
                card_rows.push(self.render_field(spec, false, window, cx));
                i += 1;
            }
            if !card_rows.is_empty() {
                section_col = section_col.child(Self::wrap_rows(card_rows, border, cx));
            }
            root = root.child(section_col);
        }

        root
    }

    /// Clean, section-grouped search results for Global Settings (`FormTarget::App`
    /// and `FormTarget::Defaults`): collapses full-bleed studio panels (Controller
    /// studios, Gamescope, Clips) into 1-line jump rows and adds a 1-click `Open`
    /// jump button per matched section.
    pub(super) fn render_global_search_results(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        use crate::view::SettingsSection;

        let border = hairline_color(cx);
        let (muted_fg, primary) = {
            let th = cx.theme();
            (th.muted_foreground, th.primary)
        };
        let mut root = v_flex().w_full().gap_4();

        // Preserve SettingsSection::ALL ordering across matching fields.
        let mut buckets: Vec<(SettingsSection, Vec<&'static FieldSpec>)> = Vec::new();
        for &spec in fields {
            let (section, _) = SettingsSection::home_for_spec(spec);
            if let Some((_, list)) = buckets.iter_mut().find(|(s, _)| *s == section) {
                list.push(spec);
            } else {
                buckets.push((section, vec![spec]));
            }
        }

        for (section, items) in buckets {
            if items.is_empty() {
                continue;
            }
            let first_spec = items[0];
            let only_jump_rows = items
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
                            .child(icon_halo(section.icon(), primary, rems(1.4), cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child(section.label()),
                            ),
                    )
                    .when(!only_jump_rows, |hdr| {
                        hdr.child(
                            Button::new(ElementId::Name(
                                format!("search-open-global-{}", section.id()).into(),
                            ))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.search.open_section"))
                            .icon(IconName::ChevronRight)
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.emit(JumpToField(first_spec));
                                },
                            )),
                        )
                    }),
            );

            let mut card_rows: Vec<AnyElement> = Vec::new();
            let mut i = 0;
            while i < items.len() {
                let spec = items[i];
                if spec.group == "settings.group.frame_rate" {
                    if !card_rows.is_empty() {
                        section_col = section_col.child(Self::wrap_rows(card_rows, border, cx));
                        card_rows = Vec::new();
                    }
                    section_col = section_col.child(self.render_frame_rate_card(window, cx));
                    while i < items.len() && items[i].group == "settings.group.frame_rate" {
                        i += 1;
                    }
                    continue;
                }
                if spec.group == "settings.group.gamescope" {
                    let start = i;
                    while i < items.len() && items[i].group == "settings.group.gamescope" {
                        i += 1;
                    }
                    let matched = i - start;
                    card_rows.push(self.render_jump_row(
                        "gamescope-studio",
                        t("settings.group.gamescope"),
                        Some(format!("{matched}").into()),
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
                card_rows.push(self.render_field(spec, false, window, cx));
                i += 1;
            }
            if !card_rows.is_empty() {
                section_col = section_col.child(Self::wrap_rows(card_rows, border, cx));
            }
            root = root.child(section_col);
        }

        root
    }

    fn wrap_rows(rows: Vec<AnyElement>, border: gpui_kit::Hsla, cx: &Context<Self>) -> AnyElement {
        let mut panel = group_panel(cx);
        for (ix, row) in rows.into_iter().enumerate() {
            panel = panel.child(
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(border))
                    .child(row),
            );
        }
        panel.into_any_element()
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
            .child(
                Button::new(ElementId::Name(
                    format!("search-jump-btn-{id_suffix}").into(),
                ))
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .label(t("settings.search.open_section"))
                .icon(IconName::ChevronRight)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(JumpToField(spec));
                })),
            )
            .into_any_element()
    }
}
