//! Headless 10-foot state model for Big Picture's Installed Linux Apps overlay.
//!
//! Pure selection, Games/All filtering, live OSK search, focus stepping, and
//! `SideloadApp` conversion tested without a GPUI window.

use std::collections::HashSet;

use gpui_kit::{App, SharedString};
use irori_core::{GameId, Runner};
use irori_core_io::desktop_apps::InstalledDesktopApp;
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};

use crate::osk::OskState;

/// Whether removing `id` from Big Picture should never delete files on disk
/// (ROMs, Flatpaks, Microsoft Store apps, and native Linux desktop apps).
pub fn is_non_destructive_game(id: &GameId, cx: &App) -> bool {
    id.runner == Runner::Emulation
        || irori_ui::models(cx)
            .library
            .read(cx)
            .snapshot
            .get(id)
            .is_some_and(|g| {
                g.flatpak_app_id.is_some()
                    || g.ms_store_aumid.is_some()
                    || g.desktop_entry_id.is_some()
            })
}

/// Whether `id` is a sideloaded native Linux desktop application.
pub fn is_desktop_entry_game(id: &GameId, cx: &App) -> bool {
    irori_ui::models(cx)
        .library
        .read(cx)
        .snapshot
        .get(id)
        .is_some_and(|g| g.desktop_entry_id.is_some())
}

/// Pure state backing Big Picture's 10-foot Installed Apps overlay.
#[derive(Default)]
pub struct DesktopAppsOverlayState {
    pub apps: Vec<InstalledDesktopApp>,
    pub loading: bool,
    pub saving: bool,
    pub host_blocked: bool,
    pub error: Option<SharedString>,
    pub show_all: bool,
    pub query: String,
    pub osk: Option<OskState>,
    pub selected: HashSet<String>,
    pub existing: HashSet<String>,
    pub ix: usize,
    pub copied: bool,
}

impl DesktopAppsOverlayState {
    /// Reset transient overlay state for a fresh open (nothing auto-selected).
    pub fn reset_for_open(&mut self, existing: HashSet<String>) {
        self.loading = true;
        self.saving = false;
        self.host_blocked = false;
        self.error = None;
        self.show_all = false;
        self.query.clear();
        self.osk = None;
        self.selected.clear();
        self.existing = existing;
        self.ix = 0;
        self.copied = false;
    }

    /// Indices into `self.apps` matching the active Games/All filter and search query.
    pub fn filtered_indices(&self) -> Vec<usize> {
        let q = self.query.trim().to_ascii_lowercase();
        self.apps
            .iter()
            .enumerate()
            .filter(|(_, app)| self.show_all || app.is_game)
            .filter(|(_, app)| {
                if q.is_empty() {
                    return true;
                }
                app.name.to_ascii_lowercase().contains(&q)
                    || app.desktop_id.to_ascii_lowercase().contains(&q)
                    || app.exec_program.to_ascii_lowercase().contains(&q)
                    || app
                        .comment
                        .as_deref()
                        .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Clamp `self.ix` to the current filtered list length.
    pub fn clamp_focus(&mut self) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.ix = 0;
        } else if self.ix >= len {
            self.ix = len - 1;
        }
    }

    /// Move vertical focus by `delta` (`-1` up, `+1` down), clamping at list edges.
    pub fn step(&mut self, delta: isize) -> bool {
        let len = self.filtered_indices().len();
        if len == 0 {
            return false;
        }
        let next = (self.ix as isize + delta).clamp(0, (len - 1) as isize) as usize;
        if next != self.ix {
            self.ix = next;
            true
        } else {
            false
        }
    }

    /// Toggle Games-only vs All-apps filter and clamp focus.
    pub fn toggle_show_all(&mut self) {
        self.show_all = !self.show_all;
        self.clamp_focus();
    }

    /// Toggle checkbox selection for `desktop_id`, ignoring entries already in library.
    pub fn toggle_id(&mut self, desktop_id: &str) -> bool {
        if self.existing.contains(desktop_id) {
            return false;
        }
        if !self.selected.remove(desktop_id) {
            self.selected.insert(desktop_id.to_string());
        }
        true
    }

    /// Toggle checkbox selection on the currently focused visible row.
    pub fn toggle_focused(&mut self) -> bool {
        let visible = self.filtered_indices();
        let Some(&app_idx) = visible.get(self.ix) else {
            return false;
        };
        let Some(id) = self.apps.get(app_idx).map(|a| a.desktop_id.clone()) else {
            return false;
        };
        self.toggle_id(&id)
    }

    /// Number of newly selected (not already in library) apps ready to batch add.
    pub fn selected_count(&self) -> usize {
        self.selected
            .iter()
            .filter(|id| !self.existing.contains(id.as_str()))
            .count()
    }

    /// Selected apps (excluding already-in-library entries) in list order.
    pub fn selected_apps(&self) -> Vec<InstalledDesktopApp> {
        self.apps
            .iter()
            .filter(|a| {
                self.selected.contains(&a.desktop_id) && !self.existing.contains(&a.desktop_id)
            })
            .cloned()
            .collect()
    }

    /// Convert a discovered [`InstalledDesktopApp`] to a [`SideloadApp`].
    pub fn to_sideload_app(app: &InstalledDesktopApp) -> SideloadApp {
        let exe_path = std::path::Path::new(&app.exec_program);
        let (executable, command) = if exe_path.is_absolute() && app.exec_args.is_empty() {
            (Some(exe_path.to_path_buf()), None)
        } else {
            let exe = exe_path.is_absolute().then(|| exe_path.to_path_buf());
            (exe, Some(app.command_string()))
        };
        SideloadApp {
            title: app.name.clone(),
            executable,
            platform: SideloadPlatform::Linux,
            icon_art: app.icon_ref.clone(),
            install_folder: app.working_dir.clone(),
            description: app.comment.clone(),
            command,
            desktop_entry_id: Some(app.desktop_id.clone()),
            terminal: app.terminal,
            try_exec: app.try_exec.clone(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, name: &str, is_game: bool, terminal: bool) -> InstalledDesktopApp {
        InstalledDesktopApp {
            desktop_id: id.into(),
            name: name.into(),
            comment: None,
            exec_program: name.to_lowercase(),
            exec_args: vec![],
            try_exec: None,
            working_dir: None,
            terminal,
            icon_ref: Some(format!("xdg-icon:{}", name.to_lowercase())),
            icon_path: None,
            categories: if is_game {
                vec!["Game".into()]
            } else {
                vec!["Utility".into()]
            },
            is_game,
            is_emulator: false,
        }
    }

    #[test]
    fn default_filter_hides_non_games_and_never_auto_selects() {
        let mut st = DesktopAppsOverlayState::default();
        st.reset_for_open(HashSet::from(["stk.desktop".to_string()]));
        st.apps = vec![
            sample("stk.desktop", "SuperTuxKart", true, false),
            sample("nethack.desktop", "NetHack", true, true),
            sample("calc.desktop", "Calculator", false, false),
        ];
        assert_eq!(st.selected_count(), 0);
        assert_eq!(st.filtered_indices(), vec![0, 1]);

        // Existing entry cannot be toggled on.
        assert!(!st.toggle_focused());
        assert_eq!(st.selected_count(), 0);

        // Move to NetHack and toggle selection.
        assert!(st.step(1));
        assert!(st.toggle_focused());
        assert_eq!(st.selected_count(), 1);
        assert_eq!(st.selected_apps()[0].desktop_id, "nethack.desktop");

        // Toggle Show all reveals Calculator.
        st.toggle_show_all();
        assert_eq!(st.filtered_indices(), vec![0, 1, 2]);

        // Search filters live and clamps focus.
        st.query = "calc".into();
        st.clamp_focus();
        assert_eq!(st.filtered_indices(), vec![2]);
        assert_eq!(st.ix, 0);
    }
}
