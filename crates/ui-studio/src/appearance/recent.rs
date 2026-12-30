//! File names stay in this profile. Opening a recent draft never restores attachments.
use super::*;
use std::path::PathBuf;
fn index() -> Option<PathBuf> {
    Some(
        irori_core::Paths::try_get()?
            .config
            .join("studio-recent.json"),
    )
}
pub(super) fn load() -> Vec<PathBuf> {
    let Some(p) = index() else { return Vec::new() };
    let mut items: Vec<PathBuf> = irori_core::json_store::read_or_default(&p);
    items.truncate(3);
    items.retain(|p| p.is_absolute() && p.extension().is_some_and(|e| e == "irori-draft"));
    items
}
pub(super) fn store(items: &[PathBuf]) {
    if let Some(path) = index()
        && let Err(e) = irori_core::json_store::write(&path, items)
    {
        tracing::warn!("Cannot save recent studio projects: {e}");
    }
}
pub(super) fn updated(items: &[PathBuf], path: &Path) -> Vec<PathBuf> {
    std::iter::once(path.to_owned())
        .chain(items.iter().filter(|p| *p != path).cloned())
        .take(3)
        .collect()
}
impl Sheet {
    pub(super) fn recents(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let mut row = h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .child(render::muted(cx, t("addons.studio.recent_projects")));
        for (i, path) in self.recent.iter().enumerate() {
            let file = path.clone();
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .take(28)
                .collect::<String>();
            let id = ["recent-first", "recent-second", "recent-third"][i];
            let owner = cx.weak_entity();
            row = row.child(
                CapsuleBtn::outline(id, name.into())
                    .debug(id)
                    .off(self.busy)
                    .btn_icon(gpui_kit::assets::IconName::FolderOpen)
                    .on_press(move |_, w, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |ed, cx| ed.read_project(file.clone(), false, w, cx))
                        }
                    }),
            );
        }
        row
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_are_bounded_unique_and_most_recent_first() {
        let mut list = Vec::new();
        for name in ["a", "b", "c", "a", "d"] {
            list = updated(&list, Path::new(name))
        }
        assert_eq!(list, ["d", "a", "c"].map(PathBuf::from));
    }
}
