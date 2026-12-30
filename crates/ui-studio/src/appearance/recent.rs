//! A miniature is reconstructed from the local desktop palette and layout.
//! Only the three paths persist. Never load licensed attachments for previews.
use super::*;
use gpui_kit::{
    Div, InteractiveElement as _, StatefulInteractiveElement as _, prelude::FluentBuilder as _,
};
use irori_ui::style::KeyboardFocusable as _;
use std::path::PathBuf;

#[derive(Clone)]
pub(super) struct Project {
    path: PathBuf,
    view: Option<Mini>,
}
#[derive(Clone)]
struct Mini {
    seed: ThemeSeed,
    tiles: usize,
    icons: bool,
    header: bool,
}
impl Mini {
    fn from_design(design: &Design) -> Self {
        let lib = design.scenes.get("desktop.library");
        let panel = lib.and_then(|s| s.widgets.as_deref());
        Self {
            seed: design.draft.desktop.seed.clone(),
            tiles: panel.map_or(0, |p| p.tiles.len()),
            icons: panel.is_some_and(|p| {
                p.desk.images.resolve("grid", None, None)
                    == irori_core::settings::widgets::GameImage::Icon
            }),
            header: lib.is_some_and(|s| s.composition.is_some() || s.cards.is_some()),
        }
    }
    fn draw(&self, cx: &App) -> Div {
        let Some(c) = crate::palette::seed_swatch_colors(&self.seed) else {
            return unavailable(cx);
        };
        let mut strip = h_flex().flex_1().w_full().gap_px();
        for i in 0..if self.tiles == 0 {
            4
        } else {
            self.tiles.clamp(2, 5)
        } {
            strip = strip.child(
                div()
                    .h_full()
                    .flex_1()
                    .bg(if i == 0 {
                        c.accent
                    } else {
                        c.foreground.opacity(0.45)
                    })
                    .when(self.icons, |d| d.rounded_full().max_h(rems(0.7))),
            );
        }
        h_flex()
            .w(rems(3.8))
            .h(rems(2.25))
            .flex_shrink_0()
            .rounded_md()
            .overflow_hidden()
            .bg(c.background)
            .child(
                div()
                    .h_full()
                    .w(rems(0.48))
                    .bg(c.surface)
                    .child(div().h(rems(0.4)).bg(c.accent)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .p_1()
                    .gap_1()
                    .child(
                        div()
                            .w_full()
                            .h(rems(if self.header { 0.64 } else { 0.21 }))
                            .bg(c.accent.opacity(0.62)),
                    )
                    .child(strip),
            )
    }
}
fn unavailable(cx: &App) -> Div {
    h_flex()
        .w(rems(3.8))
        .h(rems(2.25))
        .justify_center()
        .rounded_md()
        .bg(cx.theme().secondary)
        .child(gpui_kit::component::Icon::new(
            gpui_kit::assets::IconName::FolderOpen,
        ))
}

fn index() -> Option<PathBuf> {
    Some(
        irori_core::Paths::try_get()?
            .config
            .join("studio-recent.json"),
    )
}
pub(super) fn load() -> Vec<Project> {
    let Some(p) = index() else { return Vec::new() };
    let items: Vec<PathBuf> = irori_core::json_store::read_or_default(&p);
    // This runs on the project loader's blocking worker. Use the same bounded,
    // no-symlink decoder as Open. Keep broken paths recoverable by the user.
    items
        .into_iter()
        .filter(|p| p.is_absolute() && p.extension().is_some_and(|e| e == "irori-draft"))
        .take(3)
        .map(|path| {
            let view = Design::load(&path, false)
                .ok()
                .as_ref()
                .map(Mini::from_design);
            Project { path, view }
        })
        .collect()
}
pub(super) fn store(items: &[Project]) {
    let paths: Vec<_> = items.iter().map(|p| &p.path).collect();
    if let Some(path) = index()
        && let Err(e) = irori_core::json_store::write(&path, &paths)
    {
        tracing::warn!("Cannot save recent studio projects: {e}");
    }
}
pub(super) fn updated(items: &[Project], path: &Path, design: &Design) -> Vec<Project> {
    std::iter::once(Project {
        path: path.into(),
        view: Some(Mini::from_design(design)),
    })
    .chain(items.iter().filter(|p| p.path != path).cloned())
    .take(3)
    .collect()
}
impl Sheet {
    pub(super) fn recents(&self, cx: &Context<Self>) -> Div {
        let mut row = h_flex().w_full().gap_2().flex_wrap();
        for (i, item) in self.recent.iter().enumerate() {
            let file = item.path.clone();
            let name = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let id = ["recent-first", "recent-second", "recent-third"][i];
            let owner = cx.weak_entity();
            let accent = cx.theme().primary;
            let hint = SharedString::from(name.clone());
            row = row.child(
                h_flex()
                    .flex_1()
                    .max_w_full()
                    .min_w(rems(11.))
                    .gap_2()
                    .p_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        item.view
                            .as_ref()
                            .map_or_else(|| unavailable(cx), |m| m.draw(cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(name.clone()),
                    )
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(gpui_kit::Role::Button)
                    .aria_label(name)
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                    .when(!self.busy, |d| {
                        d.keyboard_focusable(cx)
                            .cursor_pointer()
                            .hover(move |d| d.border_color(accent).bg(accent.opacity(0.08)))
                            .on_click(move |_, w, cx| {
                                if let Some(owner) = owner.upgrade() {
                                    owner.update(cx, |ed, cx| {
                                        ed.read_project(file.clone(), false, w, cx)
                                    })
                                }
                            })
                    }),
            );
        }
        v_flex()
            .gap_1()
            .w_full()
            .child(render::muted(cx, t("addons.studio.recent_projects")))
            .child(row)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_are_bounded_unique_and_most_recent_first() {
        let mut list = vec![];
        let mut d = Design::template().unwrap();
        for name in ["a", "b", "c", "a", "d"] {
            d.draft.desktop.seed.accent = format!("#{name}a0099");
            list = updated(&list, Path::new(name), &d);
        }
        assert_eq!(
            list.iter().map(|p| p.path.clone()).collect::<Vec<_>>(),
            ["d", "a", "c"].map(PathBuf::from)
        );
        assert_eq!(list[0].view.as_ref().unwrap().seed.accent, "#da0099");
        assert_eq!(list[2].view.as_ref().unwrap().seed.accent, "#ca0099");
    }
}
