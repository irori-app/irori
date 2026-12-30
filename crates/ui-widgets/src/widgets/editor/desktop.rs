use super::*;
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
#[derive(Clone)]
pub(super) enum Set {
    MyGames,
    Design(super::stage::Change),
    Shelf(Shelf),
    Layout(Layout),
    Image(String, Option<GameImage>),
    TileImage(Option<GameImage>),
    Size(IconScale),
    Clear,
    Title,
    Fallback,
    Place(u8),
    Grid,
    Fill,
    Lock,
    Vertical,
    Search(Search),
    Save,
    Recall(usize),
    Drop(usize),
    Frame(String, Frame),
}
impl Editor {
    pub(super) fn change(&mut self, op: Set) {
        if let Set::Design(change) = op {
            return self.edit_stage(change);
        }
        let p = &mut self.panel;
        let tile = p.tiles.get_mut(self.selection);
        match op {
            Set::MyGames | Set::Design(_) => {}
            Set::Shelf(s) => p.desk.shelf = s,
            Set::Image(k, source) => {
                let images = &mut p.desk.images;
                if k.is_empty() {
                    images.source = source.unwrap_or_default()
                } else if let Some(v) = source {
                    if images.slots.len() < 32 || images.slots.contains_key(&k) {
                        images.slots.insert(k, v);
                    } else {
                        self.error = Some(t("addons.widgets.limit"))
                    }
                } else {
                    images.slots.remove(&k);
                }
            }
            Set::Clear => p.desk.images.transparent = !p.desk.images.transparent,
            Set::Fallback => p.desk.images.cover_fallback = !p.desk.images.cover_fallback,
            Set::Title => p.desk.images.title = !p.desk.images.title,
            Set::Size(size) => p.desk.images.size = size,
            Set::Grid => p.desk.grid = !p.desk.grid,
            Set::Vertical => p.desk.vertical = !p.desk.vertical,
            Set::Fill => {
                p.desk.grid = true;
                for t in &mut p.tiles {
                    if !t.layout.locked {
                        t.layout.cell = None;
                    }
                }
            }
            Set::Search(search) => p.desk.search = search,
            Set::Save if p.snapshots.len() < 3 => p.snapshots.push(p.snapshot()),
            Set::Recall(i) if i < p.snapshots.len() => {
                p.restore(p.snapshots[i].clone());
                self.selection = 0;
                self.layer = 0;
                self.append = false;
            }
            Set::Drop(i) if i < p.snapshots.len() => {
                p.snapshots.remove(i);
            }
            Set::Frame(key, frame) => {
                if frame == Frame::Off {
                    p.desk.frames.remove(&key);
                } else if p.desk.frames.len() < 32 || p.desk.frames.contains_key(&key) {
                    p.desk.frames.insert(key, frame);
                } else {
                    self.error = Some(t("addons.widgets.limit"));
                }
            }
            _ => {
                if let Some(t) = tile {
                    match op {
                        Set::TileImage(v) => t.layout.image = v,
                        Set::Lock => {
                            t.layout.locked = !t.layout.locked;
                        }
                        Set::Place(c) => {
                            t.layout.cell = Some(c);
                            p.desk.grid = true;
                        }
                        Set::Layout(layout) => {
                            if layout.height != t.layout.height {
                                p.desk.grid = true;
                            }
                            t.layout = layout;
                        }
                        _ => {}
                    }
                }
            }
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
