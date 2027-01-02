//! Only carry forward phases observed for this transfer. Some stores verify
//! existing files before downloading and others verify the new files afterwards.
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    App, ElementId, Hsla, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _,
    Window, div, rems,
};
use irori_core::{GameStatus, InstallProgress, StatusKind};
use irori_services::{WebDownload, WebDownloadKind, WebDownloadState as Web};
use irori_ui::{
    i18n::t,
    style::{ICON_CONTRAST, legible},
    theme::UiColors,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Prepare,
    Metadata,
    Resolve,
    Cache,
    Download,
    Verify,
    Dependencies,
    Extract,
    Install,
    Finish,
    Done,
}

impl Phase {
    pub(super) fn store(status: Option<&GameStatus>, progress: Option<InstallProgress>) -> Self {
        let context = status.and_then(|s| s.context.as_deref()).map(str::trim);
        match context {
            Some("Verifying files" | "Verifying installed files") => Self::Verify,
            Some(
                "Extracting"
                | "Unpacking"
                | "Extracting ROM archive"
                | "Unpacking classic MPQ archives",
            ) => Self::Extract,
            Some(
                "Running installer"
                | "Installing"
                | "Running the installer"
                | "Running post-install script"
                | "Setting up the game",
            ) => Self::Install,
            Some(
                "Downloading DXVK"
                | "Downloading DXVK-NVAPI"
                | "Downloading VKD3D-Proton"
                | "Downloading the Easy Anti-Cheat runtime"
                | "Downloading the BattlEye runtime"
                | "Downloading the umu-launcher"
                | "Installing Epic dependencies"
                | "Installing dependencies (Amazon)"
                | "Downloading GOG redistributables",
            ) => Self::Dependencies,
            _ if status.is_some_and(|s| s.kind == StatusKind::Redist) => Self::Dependencies,
            Some("Finalizing" | "Finishing") => Self::Finish,
            Some(
                "Preparing" | "Checking release" | "Queued" | "Fetching file list"
                | "Preparing the game",
            ) => Self::Prepare,
            _ if status.is_some_and(|s| s.kind == StatusKind::Extracting) => Self::Extract,
            _ if progress.is_some_and(|p| p.preparing.is_some()) => Self::Prepare,
            Some("Downloading" | "Updating") => Self::Download,
            _ if progress.is_none() => Self::Prepare,
            _ => Self::Download,
        }
    }

    fn label(self) -> (IconName, SharedString) {
        match self {
            Self::Prepare => (IconName::Clock, t("manage.downloads.stage.prepare")),
            Self::Metadata => (IconName::Globe, t("manage.downloads.stage.metadata")),
            Self::Resolve => (IconName::Globe, t("manage.downloads.web.pill.resolving")),
            Self::Cache => (
                IconName::CloudDownload,
                t("manage.downloads.web.pill.caching"),
            ),
            Self::Download => (
                IconName::Download,
                t("manage.downloads.summary.downloading"),
            ),
            Self::Dependencies => (
                IconName::PackageOpen,
                t("manage.downloads.stage.dependencies"),
            ),
            Self::Verify => (IconName::Shield, t("ui.status.repairing")),
            Self::Extract => (IconName::PackageOpen, t("ui.status.extracting")),
            Self::Install => (IconName::PackageOpen, t("ui.status.installing")),
            Self::Finish => (IconName::PackageOpen, t("manage.downloads.stage.finish")),
            Self::Done => (IconName::Flag, t("manage.downloads.local.status.done")),
        }
    }
}

#[derive(IntoElement)]
pub(super) struct Stages {
    pub key: String,
    pub first: Phase,
    pub phase: Phase,
    pub paused: bool,
    pub ink: Hsla,
    pub surfaces: [Hsla; 2],
}

impl Stages {
    pub(super) fn web(item: &WebDownload, paused: bool, ink: Hsla, surfaces: [Hsla; 2]) -> Self {
        let first = if item.transport.is_debrid() {
            Phase::Resolve
        } else if item.kind == WebDownloadKind::Magnet || item.state == Web::FetchingMetadata {
            Phase::Metadata
        } else {
            Phase::Prepare
        };
        let phase = match item.state {
            Web::CloudResolving => Phase::Resolve,
            Web::CloudCaching => Phase::Cache,
            Web::FetchingMetadata => Phase::Metadata,
            Web::Extracting => Phase::Extract,
            Web::Installing => Phase::Install,
            Web::Queued => first,
            _ if paused && item.bytes_done == 0 => first,
            _ => Phase::Download,
        };
        Self {
            key: format!("web-{}", item.id.as_str()),
            first,
            phase,
            paused,
            ink,
            surfaces,
        }
    }
}

#[derive(Default)]
struct Trail(Vec<Phase>);
impl Trail {
    fn advance(&mut self, first: Phase, phase: Phase, paused: bool) {
        if paused && !self.0.is_empty() {
            return;
        }
        if phase == first {
            self.0.clear();
        }
        if self.0.is_empty() {
            self.0.push(first);
        }
        if matches!(phase, Phase::Extract | Phase::Install | Phase::Finish)
            && !self.0.contains(&Phase::Download)
        {
            self.0.push(Phase::Download);
        }
        if self.0.last() != Some(&phase) {
            self.0.retain(|p| *p != phase);
            self.0.push(phase);
        }
    }
}
impl RenderOnce for Stages {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trail = window.use_keyed_state::<Trail>(
            ElementId::Name(format!("stages-{}", self.key).into()),
            cx,
            |_, _| Trail::default(),
        );
        trail.update(cx, |t, _| t.advance(self.first, self.phase, self.paused));
        let observed = &trail.read(cx).0;
        let current = observed.len().saturating_sub(1);
        let phases = observed
            .iter()
            .copied()
            .chain((!observed.contains(&Phase::Download)).then_some(Phase::Download))
            .chain([Phase::Done]);
        let Self {
            ink,
            surfaces,
            paused,
            ..
        } = self;
        let c = UiColors::of(cx);
        let accent = legible(
            if paused { c.warning } else { c.primary },
            &surfaces,
            ICON_CONTRAST,
            cx,
        );
        let success = legible(c.success, &surfaces, ICON_CONTRAST, cx);
        let mut row = h_flex().items_center().gap_2().flex_wrap().w_full();
        for (i, phase) in phases.enumerate() {
            let (icon, label) = phase.label();
            if i > 0 {
                let mut link = h_flex().items_center().gap_1().flex_shrink_0();
                for opacity in [0.32, 0.54, 0.8] {
                    link = link.child(div().rounded_full().size(rems(0.16)).bg(if i <= current {
                        success.opacity(opacity)
                    } else {
                        ink.opacity(opacity * 0.52)
                    }));
                }
                row = row.child(link);
            }
            let mut step = h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_xs()
                .font_medium();
            let (symbol, tone, label) = if i == current {
                step = step
                    .rounded_full()
                    .pl_2()
                    .pr_3()
                    .py_1()
                    .border_1()
                    .border_color(accent.opacity(0.38))
                    .bg(accent.opacity(0.13))
                    .font_semibold()
                    .text_color(ink);
                if paused {
                    (
                        IconName::Pause,
                        accent,
                        t("manage.downloads.summary.paused"),
                    )
                } else {
                    (icon, accent, label)
                }
            } else if i < current {
                step = step.text_color(ink.opacity(0.84));
                (IconName::CircleCheck, success, label)
            } else {
                step = step.text_color(ink.opacity(0.72));
                (icon, ink.opacity(0.64), label)
            };
            let badge = h_flex()
                .size(rems(1.25))
                .justify_center()
                .items_center()
                .flex_shrink_0()
                .rounded_full()
                .bg(tone.opacity(if i == current { 0.19 } else { 0.1 }))
                .child(Icon::new(symbol).small().text_color(tone));
            row = row.child(
                step.child(badge)
                    .child(div().min_w_0().truncate().child(label)),
            );
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase::*, *};
    use irori_core::{GameId, Runner};

    #[test]
    fn verify_can_precede_or_follow_transfer() {
        let mut status = GameStatus::new(GameId::new(Runner::Gog, "test"), StatusKind::Installing);
        assert_eq!(Phase::store(Some(&status), None), Prepare);
        status.context = Some("Verifying files".into());
        assert_eq!(Phase::store(Some(&status), None), Verify);
        for ordered in [[Verify, Download], [Download, Verify]] {
            let mut trail = Trail::default();
            for phase in ordered {
                trail.advance(Prepare, phase, false);
                trail.advance(Prepare, phase, false);
            }
            trail.advance(Prepare, Install, false);
            assert_eq!(
                trail.0,
                [vec![Prepare], ordered.to_vec(), vec![Install]].concat()
            );
            trail.advance(Prepare, Prepare, true);
            assert_eq!(trail.0.last(), Some(&Install));
            trail.advance(Prepare, Prepare, false);
            assert_eq!(trail.0, [Prepare]);
        }
    }

    #[test]
    fn runtime_downloads_keep_the_completed_game_transfer_in_place() {
        let mut trail = Trail::default();
        let mut status = GameStatus::new(GameId::new(Runner::Gog, "game"), StatusKind::Installing);
        for step in [
            "Downloading",
            "Unpacking",
            "Downloading DXVK",
            "Downloading the BattlEye runtime",
        ] {
            status.context = Some(step.into());
            trail.advance(Prepare, Phase::store(Some(&status), None), false);
        }
        assert_eq!(trail.0, [Prepare, Download, Extract, Dependencies]);
    }

    #[test]
    fn link_stages_follow_events_without_inventing_a_verification() {
        let color = Hsla::default();
        for (kind, first) in [
            (WebDownloadKind::Magnet, Metadata),
            (WebDownloadKind::TorrentFile, Prepare),
            (WebDownloadKind::DirectUrl, Prepare),
        ] {
            let mut item = WebDownload {
                kind,
                state: Web::Running,
                ..Default::default()
            };
            let mut trail = Trail::default();
            for (state, expected) in [
                (Web::Running, Download),
                (Web::Extracting, Extract),
                (Web::Installing, Install),
            ] {
                item.state = state;
                let stages = Stages::web(&item, false, color, [color; 2]);
                assert_eq!((stages.first, stages.phase), (first, expected));
                trail.advance(stages.first, stages.phase, false);
            }
            assert_eq!(trail.0, [first, Download, Extract, Install]);
        }
    }
}
