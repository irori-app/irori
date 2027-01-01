//! Group search results by destination and select inline or full-page controls.
use crate::{FieldKind, FieldSection, FieldSpec, PanelKind};
use gpui_kit::{SharedString, assets::IconName};
use irori_ui::i18n::t;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchBucket {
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
    pub const ALL: [Self; 8] = [
        Self::Compatibility,
        Self::Launch,
        Self::Performance,
        Self::FpsOverlay,
        Self::OptiScaler,
        Self::Clips,
        Self::Saves,
        Self::Artwork,
    ];

    pub fn for_spec(spec: &FieldSpec) -> Self {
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

    pub fn meta(self) -> (&'static str, IconName, SharedString) {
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

pub fn is_studio_jump_panel(kind: FieldKind) -> bool {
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

pub fn is_inline_game_search_panel(kind: FieldKind) -> bool {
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

use crate::{english, sections::SettingsSection};
const STORES_KEYWORDS: &str = "lojas contas entrar vincular conectar desconectar desvincular stores accounts login sign in logout disconnect unlink auto-detect startup store epic gog amazon zoom itch xbox steam friends turn off region market country microsoft store launchers deals comet galaxy presence online status eos overlay egl sync import heroic lutris bottles faugus playnite auto-sync";
const CONFIG_FOLDER_KEYWORDS: &str =
    "settings folder config directory open json state irori appdata";
const HIGHLIGHT_CHANGED_KEYWORDS: &str =
    "highlight changed settings modified non-default default defaults diff reset kde";

fn matches_folded(q: &str, text: &str) -> bool {
    let hay = irori_services_userdata::search::fold(text);
    q.split(' ').all(|tok| hay.contains(tok))
}

pub fn section_matches_query(s: SettingsSection, q: &str) -> bool {
    if s == SettingsSection::Advanced {
        return false;
    }
    let extra = if s == SettingsSection::Media {
        format!(
            " {} {} {} capas imagens musica previews",
            t("settings.media.display"),
            t("settings.nav.metadata"),
            t("settings.media.playback")
        )
    } else if s == SettingsSection::Logs {
        format!(
            " {} {}",
            t("settings.logs.write_diagnostic"),
            t("settings.logs.logs_folder")
        )
    } else {
        String::new()
    };
    matches_folded(
        q,
        &format!(
            "{} {} {}{}",
            s.label(),
            s.english_label(),
            s.search_keywords(),
            extra
        ),
    )
}

pub fn general_matches(q: &str) -> Vec<crate::layout::SubTab> {
    crate::layout::GENERAL_TABS
        .iter()
        .copied()
        .filter(|tab| {
            tab.id != "app"
                && !q.is_empty()
                && matches_folded(
                    q,
                    &format!("{} {} {}", t(tab.label_key), english(tab.label_key), tab.id),
                )
        })
        .collect()
}
fn match_action(q: &str, key: &str, tip_key: Option<&str>, kw: &str) -> bool {
    let tip = tip_key.map(t).unwrap_or_default();
    matches_folded(q, &format!("{} {} {} {kw}", t(key), english(key), tip))
}

pub fn match_specials(q: &str) -> (bool, bool, bool) {
    if q.is_empty() {
        return (false, false, false);
    }
    (
        match_action(
            q,
            "settings.nav.highlight_changed",
            Some("settings.nav.highlight_changed_tip"),
            HIGHLIGHT_CHANGED_KEYWORDS,
        ),
        match_action(q, "settings.page.stores", None, STORES_KEYWORDS),
        match_action(
            q,
            "settings.nav.settings_folder",
            None,
            CONFIG_FOLDER_KEYWORDS,
        ),
    )
}
