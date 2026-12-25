//! Off-thread log source discovery and severity badge helpers for [`super::LogsHubView`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::assets::IconName;
use gpui_kit::{Hsla, SharedString};
use irori_core::{GameId, Paths};
use irori_ui::game_log::{LogSeveritySummary, rotated_log_path, summarize_log_file};
use irori_ui::i18n::{t, t_args};

/// Maximum recent game log files listed in the sidebar rail.
const MAX_RECENT_GAME_LOGS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SourceKind {
    AppCurrent,
    AppPrevious,
    Crash,
    Game(Option<GameId>),
}

#[derive(Debug, Clone)]
pub(super) struct LogSource {
    pub(super) id: SharedString,
    pub(super) kind: SourceKind,
    pub(super) title: SharedString,
    pub(super) subtitle: Option<SharedString>,
    pub(super) path: PathBuf,
    pub(super) upload_name: Option<SharedString>,
    pub(super) summary: LogSeveritySummary,
}

impl LogSource {
    pub(super) fn app_current() -> Self {
        let path = Paths::get().launcher_log_file();
        Self {
            id: "app-current".into(),
            kind: SourceKind::AppCurrent,
            title: t("settings.logs.source.app_current"),
            subtitle: None,
            path,
            upload_name: Some("Irori log".into()),
            summary: LogSeveritySummary::default(),
        }
    }

    pub(super) fn game_id(&self) -> Option<GameId> {
        match &self.kind {
            SourceKind::Game(id) => id.clone(),
            _ => None,
        }
    }

    pub(super) fn icon(&self) -> IconName {
        match self.kind {
            SourceKind::AppCurrent | SourceKind::AppPrevious => IconName::Terminal,
            SourceKind::Crash => IconName::TriangleAlert,
            SourceKind::Game(_) => IconName::Gamepad2,
        }
    }
}

pub(super) fn severity_badge(
    summary: &LogSeveritySummary,
    danger_bg: Hsla,
    danger_fg: Hsla,
    warning_bg: Hsla,
    warning_fg: Hsla,
) -> Option<(SharedString, Hsla, Hsla)> {
    if summary.errors > 0 {
        Some((
            t_args(
                "settings.logs.badge_err",
                &[("count", &summary.errors.to_string())],
            ),
            danger_bg,
            danger_fg,
        ))
    } else if summary.warnings > 0 {
        Some((
            t_args(
                "settings.logs.badge_warn",
                &[("count", &summary.warnings.to_string())],
            ),
            warning_bg,
            warning_fg,
        ))
    } else {
        None
    }
}

pub(super) async fn scan_sources(
    logs_dir: &Path,
    app_log: &Path,
    game_map: &HashMap<PathBuf, (GameId, SharedString, bool)>,
    app_current_label: SharedString,
    app_prev_label: SharedString,
    install_sub: SharedString,
) -> Vec<LogSource> {
    let mut out = vec![LogSource {
        id: "app-current".into(),
        kind: SourceKind::AppCurrent,
        title: app_current_label,
        subtitle: None,
        path: app_log.to_path_buf(),
        upload_name: Some("Irori log".into()),
        summary: summarize_log_file(app_log).await,
    }];

    let old_log = rotated_log_path(app_log);
    if tokio::fs::metadata(&old_log)
        .await
        .is_ok_and(|m| m.is_file())
    {
        out.push(LogSource {
            id: "app-previous".into(),
            kind: SourceKind::AppPrevious,
            title: app_prev_label,
            subtitle: None,
            summary: summarize_log_file(&old_log).await,
            path: old_log,
            upload_name: Some("Irori previous log".into()),
        });
    }

    let crash_dir = logs_dir.to_path_buf();
    let reports =
        irori_core::task::spawn_blocking(move || irori_core::crash::list_reports(&crash_dir))
            .await
            .unwrap_or_default();
    for (ix, report) in reports.into_iter().enumerate() {
        let when = crate::crash_report::format_crash_timestamp(report.timestamp)
            .unwrap_or_else(|| "-".into());
        let title = report
            .summary
            .message
            .as_deref()
            .filter(|m| !m.trim().is_empty() && *m != "(no message)")
            .or(report.summary.location.as_deref())
            .unwrap_or("Crash report");
        let upload_name = crate::crash_report::crash_upload_name(&report.path);
        out.push(LogSource {
            id: format!("crash-{ix}").into(),
            kind: SourceKind::Crash,
            title: SharedString::from(title.to_string()),
            subtitle: Some(SharedString::from(when)),
            summary: summarize_log_file(&report.path).await,
            path: report.path,
            upload_name: Some(upload_name.into()),
        });
    }

    let games_dir = logs_dir.join("games");
    if let Ok(mut entries) = tokio::fs::read_dir(&games_dir).await {
        let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("log") {
                continue;
            }
            let mtime = entry.metadata().await.ok().and_then(|m| m.modified().ok());
            files.push((mtime.unwrap_or(SystemTime::UNIX_EPOCH), p));
        }
        irori_core::util::sort_by_key(&mut files, |b| std::cmp::Reverse(b.0));
        for (ix, (_, path)) in files.into_iter().take(MAX_RECENT_GAME_LOGS).enumerate() {
            let (id, title, is_install) = if let Some((id, title, is_install)) = game_map.get(&path)
            {
                (Some(id.clone()), title.clone(), *is_install)
            } else {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("game");
                let is_install = stem.ends_with(".install");
                let clean = stem.strip_suffix(".install").unwrap_or(stem).to_string();
                (None, SharedString::from(clean), is_install)
            };
            let upload_name = format!("Log of {title}").into();
            out.push(LogSource {
                id: format!("game-{ix}").into(),
                kind: SourceKind::Game(id),
                title,
                subtitle: is_install.then(|| install_sub.clone()),
                summary: summarize_log_file(&path).await,
                path,
                upload_name: Some(upload_name),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scans_app_rotated_crash_and_game_sources() {
        crate::i18n::register();
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path();
        let app_log = logs.join("irori.log");
        let old_log = logs.join("irori.log.old");
        let games = logs.join("games");
        std::fs::create_dir_all(&games).unwrap();
        std::fs::write(&app_log, "2026-11-28T11:32:01.000Z  INFO irori: starting\n").unwrap();
        std::fs::write(
            &old_log,
            "2026-11-28T02:10:01.000Z  WARN irori: old warning\n",
        )
        .unwrap();
        let crash_a = logs.join(format!("{}1765559700.txt", irori_core::crash::PREFIX));
        let crash_b = logs.join(format!("{}1765559800.txt", irori_core::crash::PREFIX));
        std::fs::write(&crash_a, "message: panic A\n").unwrap();
        std::fs::write(&crash_b, "message: panic B\n").unwrap();

        let game_log = games.join("epic-hades2.log");
        std::fs::write(&game_log, "0124:err:module:import_dll missing\n").unwrap();

        let mut map = HashMap::new();
        let gid = GameId {
            runner: irori_core::Runner::Legendary,
            app_name: "hades2".into(),
        };
        map.insert(
            game_log.clone(),
            (gid.clone(), SharedString::from("Hades II"), false),
        );

        let sources = scan_sources(
            logs,
            &app_log,
            &map,
            "Current".into(),
            "Previous".into(),
            "Install".into(),
        )
        .await;
        assert_eq!(sources.len(), 5);
        assert_eq!(sources[0].kind, SourceKind::AppCurrent);
        assert!(sources[0].subtitle.is_none());
        assert_eq!(sources[0].summary.lines, 1);
        assert_eq!(sources[0].summary.errors, 0);
        assert_eq!(sources[1].kind, SourceKind::AppPrevious);
        assert_eq!(sources[1].summary.warnings, 1);
        assert_eq!(sources[2].kind, SourceKind::Crash);
        assert_eq!(sources[3].kind, SourceKind::Crash);
        assert_ne!(
            sources[2].upload_name, sources[3].upload_name,
            "each crash report must get a unique upload_name"
        );
        assert_eq!(sources[4].kind, SourceKind::Game(Some(gid)));
        assert_eq!(sources[4].title.as_ref(), "Hades II");
        assert!(sources[4].subtitle.is_none());
        assert_eq!(sources[4].summary.errors, 1);
    }
}
