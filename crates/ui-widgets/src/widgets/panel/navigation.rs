use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_PAGE_REV: AtomicU64 = AtomicU64::new(1);

struct Tabs {
    all: Arc<Panel>,
    visible: Arc<Panel>,
    page_rev: u64,
    page: u8,
    folder: String,
}
impl Tabs {
    fn select(&mut self, z: Zone, page: u8, folder: String) {
        self.page = page;
        self.folder = folder;
        self.page_rev = NEXT_PAGE_REV.fetch_add(1, Ordering::Relaxed);
        self.visible = Arc::new(Panel {
            desk: self.all.desk.clone(),
            rows: self.all.rows,
            tiles: self
                .all
                .tiles
                .iter()
                .filter(|t| {
                    t.mount().is_empty()
                        && t.layout.zone == z
                        && t.layout.page == page
                        && (t.layout.folder.is_empty() || t.layout.folder == self.folder)
                })
                .cloned()
                .collect(),
            ..Panel::default()
        });
    }
}
pub(super) fn page(
    all: Arc<Panel>,
    panel_rev: u64,
    z: Zone,
    wide: bool,
    w: &mut Window,
    cx: &mut App,
) -> (Arc<Panel>, u64, Option<AnyElement>) {
    let mut pages = [false; 6];
    for t in all
        .tiles
        .iter()
        .filter(|t| t.mount().is_empty() && t.layout.zone == z)
    {
        if let Some(slot) = pages.get_mut(usize::from(t.layout.page)) {
            *slot = true;
        }
    }
    let tabs = w.use_keyed_state(
        SharedString::from(format!("pages-{z:?}-{panel_rev}")),
        cx,
        |_, _| {
            let mut tabs = Tabs {
                all: all.clone(),
                visible: all.clone(),
                page_rev: NEXT_PAGE_REV.fetch_add(1, Ordering::Relaxed),
                page: 0,
                folder: String::new(),
            };
            tabs.select(
                z,
                pages.iter().position(|&p| p).unwrap_or_default() as u8,
                String::new(),
            );
            tabs
        },
    );
    let s = tabs.read(cx);
    let mut items = Vec::new();
    if pages.iter().filter(|&&p| p).count() > 1 {
        for (i, &used) in pages.iter().enumerate() {
            if used {
                let name = all
                    .desk
                    .pages
                    .get(i)
                    .filter(|v| !v.is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("{} {}", t("addons.widgets.page"), i + 1));
                items.push((i as u8, String::new(), name, i == s.page as usize));
            }
        }
    }
    let mut folders = std::collections::BTreeSet::new();
    for l in all
        .tiles
        .iter()
        .filter(|t| t.mount().is_empty())
        .map(|t| &t.layout)
        .filter(|l| l.zone == z && l.page == s.page && !l.folder.is_empty())
    {
        if folders.insert(&l.folder) {
            let on = l.folder == s.folder;
            items.push((
                l.page,
                if on { String::new() } else { l.folder.clone() },
                format!("{} {}", if on { "−" } else { "+" }, l.folder),
                on,
            ));
        }
    }
    let visible = s.visible.clone();
    let page_rev = s.page_rev;
    if items.is_empty() {
        return (visible, page_rev, None);
    }
    let accent = cx.theme().primary;
    let vertical = all.desk.vertical && wide;
    let mut bar = h_flex()
        .gap_1()
        .px_2()
        .pb_1()
        .flex_wrap()
        .when(vertical, |d| d.flex_col().w(rems(7.)).items_start());
    for (i, (page, folder, label, on)) in items.into_iter().enumerate() {
        let tabs = tabs.clone();
        bar = bar.child(
            div()
                .id(("page", i))
                .keyboard_focusable(cx)
                .role(gpui_kit::Role::Button)
                .aria_label(label.clone())
                .cursor_pointer()
                .max_w_full()
                .truncate()
                .text_sm()
                .rounded_md()
                .px_2()
                .py_1()
                .bg(accent.opacity(if on { 0.18 } else { 0.04 }))
                .hover(move |d| d.bg(accent.opacity(0.24)))
                .child(label)
                .on_click(move |_, _, cx| {
                    tabs.update(cx, |s, cx| {
                        s.select(z, page, folder.clone());
                        cx.notify()
                    })
                }),
        );
    }
    (visible, page_rev, Some(bar.into_any_element()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_drops_inactive_pages_folders_and_zones() {
        let mut panel = Panel::default();
        for (zone, page, folder) in [
            (Zone::Top, 0, ""),
            (Zone::Top, 0, "Games"),
            (Zone::Top, 0, "Achievements"),
            (Zone::Top, 1, ""),
            (Zone::Sidebar, 0, ""),
        ] {
            let mut t = Tile::new(Source::Clock);
            t.layout = Layout {
                zone,
                page,
                folder: folder.to_owned(),
                ..Default::default()
            };
            panel.tiles.push(t);
        }
        let all = Arc::new(panel);
        let mut tabs = Tabs {
            all: all.clone(),
            visible: all.clone(),
            page_rev: 0,
            page: 0,
            folder: String::new(),
        };
        tabs.select(Zone::Top, 0, "Games".to_owned());
        assert_eq!(tabs.visible.tiles, &all.tiles[..2]);
        tabs.select(Zone::Top, 0, String::new());
        assert_eq!(tabs.visible.tiles, &all.tiles[..1]);
        tabs.select(Zone::Top, 1, String::new());
        assert_eq!(tabs.visible.tiles, &all.tiles[3..4]);
        tabs.select(Zone::Sidebar, 0, String::new());
        assert_eq!(tabs.visible.tiles, &all.tiles[4..]);
    }
}
