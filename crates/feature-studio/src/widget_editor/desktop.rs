use super::*;
pub(super) use irori_packs::share::studio::widgets_edit::{DeskSet as Set, apply_desk};
mod grid_edit;
mod options;
mod palette;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Gallery,
    Images,
    Layout,
    Search,
    History,
    Shelf,
    Stage,
}
impl Editor {
    pub(super) fn change(&mut self, op: Set) {
        if let Err(key) = apply_desk(
            &mut self.panel,
            &mut self.selection,
            &mut self.layer,
            &mut self.append,
            op,
        ) {
            self.error = Some(t(key));
        }
    }
    pub(super) fn example(&self, cx: &App) -> Option<Arc<GameInfo>> {
        let lib = crate::host::models(cx).library.read(cx);
        lib.snapshot
            .games
            .iter()
            .take(64)
            .find(|g| !lib.is_hidden(&g.id()))
            .cloned()
    }
    pub(super) fn tabs(&self, cx: &Context<Self>) -> Div {
        let mut bar = row();
        for (i, (tool, title)) in [
            (Tool::Gallery, t("ui.studio.widgets")),
            (Tool::Layout, t("addons.scene.grid")),
            (Tool::Images, t("settings.media.images")),
            (
                Tool::Search,
                SharedString::from(if cfg!(target_os = "macos") {
                    "⌘ K"
                } else {
                    "Ctrl + K"
                }),
            ),
            (Tool::History, t("addons.label.versions")),
            (Tool::Shelf, t("shell.nav.library")),
        ]
        .into_iter()
        .enumerate()
        {
            bar = bar.child(
                button(
                    format!("desk-tab-{i}"),
                    title,
                    self.tool == tool || (tool == Tool::Shelf && self.tool == Tool::Stage),
                    Edit::Tool(tool),
                    cx,
                )
                .flex_1(),
            );
        }
        bar
    }
    pub(super) fn history(&self, cx: &Context<Self>) -> Div {
        let mut d = v_flex()
            .w_full()
            .gap_2()
            .child(label(t("addons.label.versions")));
        d = d.child(
            row()
                .child(button(
                    "copy-panel",
                    t("ui.logs.copy"),
                    false,
                    Edit::Copy,
                    cx,
                ))
                .child(button(
                    "paste-panel",
                    t("manage.store_window.paste"),
                    false,
                    Edit::Paste,
                    cx,
                )),
        );
        for (i, s) in self.panel.snapshots.iter().enumerate() {
            d = d.child(
                row()
                    .child(label(format!(
                        "#{} · {} {}",
                        i + 1,
                        s.tiles.len(),
                        t("ui.studio.widgets")
                    )))
                    .child(button(
                        format!("recall-{i}"),
                        t("settings.addons.action.apply"),
                        false,
                        Edit::Set(Set::Recall(i)),
                        cx,
                    ))
                    .child(button(
                        format!("delete-{i}"),
                        t("library.categories.delete"),
                        false,
                        Edit::Set(Set::Drop(i)),
                        cx,
                    )),
            );
        }
        if self.panel.snapshots.len() < 3 {
            d = d.child(button(
                "save-desk",
                format!("＋ {} / 3", self.panel.snapshots.len()),
                false,
                Edit::Set(Set::Save),
                cx,
            ));
        }
        d
    }
}
