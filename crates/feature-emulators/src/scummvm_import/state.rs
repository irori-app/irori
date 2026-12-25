//! Headless selection, sorting, filtering, and keyboard/D-pad navigation
//! state for the ScummVM `scummvm.ini` import picker dialog.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use irori_extras::scummvm_import::{ScummvmPlan, ScummvmPlannedGame};
use irori_ui::store_ports::emulation::{ScummvmMeta, ScummvmUpsertItem};

/// How a `scummvm.ini` entry compares to the user's current Irori library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScummvmEntryStatus {
    New,
    AlreadyImported,
    FolderMoved,
}

/// One selectable row in the ScummVM import picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmPickerItem {
    pub entry: ScummvmPlannedGame,
    pub status: ScummvmEntryStatus,
    pub selected: bool,
    search_haystack: String,
}

impl ScummvmPickerItem {
    /// Whether selecting this entry adds a new game or updates a moved folder
    /// whose target path exists on disk.
    pub fn is_actionable(&self) -> bool {
        self.entry.path_exists && self.status != ScummvmEntryStatus::AlreadyImported
    }
}

/// Counts of currently checked entries split by action kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScummvmSelectionCounts {
    pub selected: usize,
    pub new_count: usize,
    pub updated_count: usize,
    pub missing_count: usize,
}

impl ScummvmSelectionCounts {
    pub fn actionable(self) -> usize {
        self.new_count + self.updated_count
    }
}

/// Pure, UI-independent state for the ScummVM import picker dialog.
#[derive(Debug, Clone)]
pub struct ScummvmPickerState {
    pub items: Vec<ScummvmPickerItem>,
    pub filter: String,
    pub focused_visible: Option<usize>,
    visible: Rc<Vec<usize>>,
    missing_total: usize,
    has_library_entries: bool,
}

impl ScummvmPickerState {
    /// Build initial picker state from `plan` and the targets already stored in
    /// `EmulationStore` (`target -> path`).
    pub fn new(plan: ScummvmPlan, existing: &HashMap<String, PathBuf>) -> Self {
        let mut items: Vec<ScummvmPickerItem> = plan
            .games
            .into_iter()
            .map(|entry| {
                let status = match existing.get(&entry.target) {
                    None => ScummvmEntryStatus::New,
                    Some(prev) if *prev == entry.path => ScummvmEntryStatus::AlreadyImported,
                    Some(_) => ScummvmEntryStatus::FolderMoved,
                };
                let selected = entry.path_exists && status != ScummvmEntryStatus::AlreadyImported;
                let search_haystack = build_search_haystack(&entry);
                ScummvmPickerItem {
                    entry,
                    status,
                    selected,
                    search_haystack,
                }
            })
            .collect();

        items.sort_by_cached_key(|item| {
            (
                sort_bucket(item),
                item.entry.title.to_lowercase(),
                item.entry.target.clone(),
            )
        });

        let missing_total = items.iter().filter(|i| !i.entry.path_exists).count();
        let has_library_entries = items.iter().any(|i| {
            matches!(
                i.status,
                ScummvmEntryStatus::AlreadyImported | ScummvmEntryStatus::FolderMoved
            )
        });
        let visible = Rc::new((0..items.len()).collect());
        let focused_visible = (!items.is_empty()).then_some(0);
        Self {
            items,
            filter: String::new(),
            focused_visible,
            visible,
            missing_total,
            has_library_entries,
        }
    }

    pub fn is_empty_config(&self) -> bool {
        self.items.is_empty()
    }

    pub fn missing_total(&self) -> usize {
        self.missing_total
    }

    pub fn has_library_entries(&self) -> bool {
        self.has_library_entries
    }

    /// Cheap `Rc` handle to the cached visible indices for virtualized list
    /// rendering without per-frame allocation.
    pub fn visible_rc(&self) -> Rc<Vec<usize>> {
        Rc::clone(&self.visible)
    }

    pub fn set_filter(&mut self, query: String) {
        self.filter = query;
        let q = self.filter.trim().to_lowercase();
        let next: Vec<usize> = if q.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.search_haystack.contains(&q))
                .map(|(ix, _)| ix)
                .collect()
        };
        self.focused_visible = (!next.is_empty()).then_some(0);
        self.visible = Rc::new(next);
    }

    pub fn scope_has_selected(&self) -> bool {
        self.visible
            .iter()
            .any(|&ix| self.items.get(ix).is_some_and(|i| i.selected))
    }

    pub fn scope_has_actionable(&self) -> bool {
        self.visible.iter().any(|&ix| {
            self.items
                .get(ix)
                .is_some_and(ScummvmPickerItem::is_actionable)
        })
    }

    /// Clear selection in the active scope if anything in scope is checked;
    /// otherwise select all actionable entries in that scope.
    pub fn toggle_scope_selection(&mut self) {
        let clear = self.scope_has_selected();
        for &ix in self.visible.iter() {
            if let Some(item) = self.items.get_mut(ix) {
                item.selected = if clear { false } else { item.is_actionable() };
            }
        }
    }

    pub fn toggle(&mut self, item_idx: usize) {
        if let Some(item) = self.items.get_mut(item_idx) {
            item.selected = !item.selected;
        }
    }

    /// Move keyboard/D-pad focus within the visible list. Returns `false` when
    /// already at the list edge so callers can propagate focus.
    pub fn move_focus(&mut self, delta: isize) -> bool {
        let len = self.visible.len();
        if len == 0 {
            self.focused_visible = None;
            return false;
        }
        let current = self.focused_visible.unwrap_or(0).min(len - 1);
        let next = if delta < 0 {
            if current == 0 {
                return false;
            }
            current.saturating_sub(delta.unsigned_abs())
        } else {
            let target = current.saturating_add(delta as usize);
            if target >= len {
                return false;
            }
            target
        };
        self.focused_visible = Some(next);
        true
    }

    /// Toggle the currently focused visible row.
    pub fn toggle_focused(&mut self) -> bool {
        let Some(pos) = self.focused_visible.filter(|&p| p < self.visible.len()) else {
            return false;
        };
        if let Some(&item_idx) = self.visible.get(pos) {
            self.toggle(item_idx);
            return true;
        }
        false
    }

    pub fn selection_counts(&self) -> ScummvmSelectionCounts {
        let mut out = ScummvmSelectionCounts::default();
        for item in &self.items {
            if !item.selected {
                continue;
            }
            out.selected += 1;
            match item.status {
                ScummvmEntryStatus::New => out.new_count += 1,
                ScummvmEntryStatus::FolderMoved => out.updated_count += 1,
                ScummvmEntryStatus::AlreadyImported => {}
            }
            if !item.entry.path_exists {
                out.missing_count += 1;
            }
        }
        out
    }

    /// Convert actionable selected entries (`New` and `FolderMoved`) into
    /// [`ScummvmUpsertItem`] payloads for [`irori_ui::store_ports::emulation::EmulationStore`].
    pub fn selected_upsert_items(&self) -> Vec<ScummvmUpsertItem> {
        self.items
            .iter()
            .filter(|item| item.selected && item.status != ScummvmEntryStatus::AlreadyImported)
            .map(|item| ScummvmUpsertItem {
                title: item.entry.title.clone(),
                tags: item.entry.tags.clone(),
                stem: item.entry.stem.clone(),
                path: item.entry.path.clone(),
                meta: ScummvmMeta {
                    target: item.entry.target.clone(),
                    from_config: true,
                    game_id: item.entry.game_id.clone(),
                    engine_id: item.entry.engine_id.clone(),
                    config_path: Some(item.entry.config_path.clone()),
                },
            })
            .collect()
    }
}

fn build_search_haystack(entry: &ScummvmPlannedGame) -> String {
    let mut out = String::with_capacity(entry.title.len() + entry.target.len() + 64);
    out.push_str(&entry.title.to_lowercase());
    out.push('\0');
    out.push_str(&entry.target.to_lowercase());
    if let Some(gid) = entry.game_id.as_deref() {
        out.push('\0');
        out.push_str(&gid.to_lowercase());
    }
    if let Some(eid) = entry.engine_id.as_deref() {
        out.push('\0');
        out.push_str(&eid.to_lowercase());
    }
    for tag in &entry.tags {
        out.push('\0');
        out.push_str(&tag.to_lowercase());
    }
    out.push('\0');
    out.push_str(&entry.path.to_string_lossy().to_lowercase());
    out
}

fn sort_bucket(item: &ScummvmPickerItem) -> u8 {
    if !item.entry.path_exists {
        2
    } else if item.status == ScummvmEntryStatus::AlreadyImported {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use irori_extras::scummvm_import::ScummvmConfigSource;

    use super::*;

    fn game(
        target: &str,
        title: &str,
        path: &str,
        exists: bool,
        tags: &[&str],
    ) -> ScummvmPlannedGame {
        ScummvmPlannedGame {
            target: target.into(),
            title: title.into(),
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            stem: title.into(),
            path: PathBuf::from(path),
            path_exists: exists,
            game_id: Some(target.into()),
            engine_id: Some("scumm".into()),
            config_path: PathBuf::from("/cfg/scummvm.ini"),
            source: ScummvmConfigSource::System,
        }
    }

    #[test]
    fn sorts_by_actionable_priority_and_preselects_only_valid_changes() {
        let plan = ScummvmPlan {
            configs: Vec::new(),
            games: vec![
                game("missing-a", "Aardvark", "/gone/a", false, &["DOS"]),
                game("monkey", "Monkey Island", "/ok/monkey", true, &["DOS"]),
                game("atlantis", "Atlantis", "/moved/atlantis", true, &["DOS CD"]),
                game("iceman", "Codename: Iceman", "/ok/iceman", true, &["DOS"]),
            ],
            warnings: Vec::new(),
        };
        let existing = HashMap::from([
            ("monkey".to_string(), PathBuf::from("/ok/monkey")),
            ("atlantis".to_string(), PathBuf::from("/old/atlantis")),
        ]);
        let state = ScummvmPickerState::new(plan, &existing);

        let order: Vec<(&str, ScummvmEntryStatus, bool)> = state
            .items
            .iter()
            .map(|i| (i.entry.target.as_str(), i.status, i.selected))
            .collect();
        assert_eq!(
            order,
            vec![
                ("atlantis", ScummvmEntryStatus::FolderMoved, true),
                ("iceman", ScummvmEntryStatus::New, true),
                ("monkey", ScummvmEntryStatus::AlreadyImported, false),
                ("missing-a", ScummvmEntryStatus::New, false),
            ]
        );
        let counts = state.selection_counts();
        assert_eq!(counts.new_count, 1);
        assert_eq!(counts.updated_count, 1);
        assert_eq!(counts.missing_count, 0);
        assert_eq!(state.selected_upsert_items().len(), 2);
    }

    #[test]
    fn scope_toggle_respects_active_filter_and_ignores_in_library_counts() {
        let plan = ScummvmPlan {
            configs: Vec::new(),
            games: vec![
                game("indy-dos", "Indiana Jones", "/ok/dos", true, &["DOS"]),
                game("indy-amiga", "Indiana Jones", "/ok/amiga", true, &["Amiga"]),
                game("monkey", "Monkey Island", "/ok/monkey", true, &["DOS"]),
            ],
            warnings: Vec::new(),
        };
        let existing = HashMap::from([("monkey".to_string(), PathBuf::from("/ok/monkey"))]);
        let mut state = ScummvmPickerState::new(plan, &existing);

        // Filter to Amiga and clear only the visible Amiga entry.
        state.set_filter("amiga".into());
        assert_eq!(state.visible_rc().len(), 1);
        state.toggle_scope_selection();
        assert!(
            !state
                .items
                .iter()
                .find(|i| i.entry.target == "indy-amiga")
                .unwrap()
                .selected
        );
        assert!(
            state
                .items
                .iter()
                .find(|i| i.entry.target == "indy-dos")
                .unwrap()
                .selected
        );

        // Selecting an already-imported item does not inflate actionable counts.
        state.set_filter(String::new());
        let monkey_ix = state
            .items
            .iter()
            .position(|i| i.entry.target == "monkey")
            .unwrap();
        state.toggle(monkey_ix);
        let counts = state.selection_counts();
        assert_eq!(counts.selected, 2);
        assert_eq!(counts.new_count, 1);
        assert_eq!(counts.actionable(), 1);
        assert_eq!(state.selected_upsert_items().len(), 1);
    }

    #[test]
    fn keyboard_navigation_stops_at_edges_and_toggles_focused_row() {
        let plan = ScummvmPlan {
            configs: Vec::new(),
            games: vec![
                game("a", "Alpha", "/ok/a", true, &[]),
                game("b", "Beta", "/ok/b", true, &[]),
            ],
            warnings: Vec::new(),
        };
        let mut state = ScummvmPickerState::new(plan, &HashMap::new());
        assert_eq!(state.focused_visible, Some(0));
        assert!(!state.move_focus(-1));
        assert!(state.move_focus(1));
        assert_eq!(state.focused_visible, Some(1));
        assert!(!state.move_focus(1));
        assert!(state.toggle_focused());
        assert!(!state.items[1].selected);
    }
}
