//! Bundled designs and opt-in local snapshots. No polling or media decoding.
//! Open as an editable project, then use the regular review/install path.
use super::*;
use crate::host::style::KeyboardFocusable as _;
use crate::palette::{SeedSwatchColors, seed_swatch_colors};
use gpui_kit::{Div, StatefulInteractiveElement as _};
use irori_packs::share::studio::LocalGallery;

macro_rules! bundled {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packs/examples/scene_projects/layout/",
            $name,
            ".json"
        ))
    };
}

macro_rules! stage_game {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packs/examples/stage/game/",
            $name,
            ".json"
        ))
    };
}

pub(super) const EDITIONS: [(&str, Preset, usize, &str); 8] = [
    ("Irori Brasa", Preset::Showcase, 0, bundled!("galeria")),
    ("Irori Órbita", Preset::Cinema, 2, bundled!("orbita")),
    ("Irori Argila", Preset::Compact, 3, bundled!("bolso")),
    ("Irori Console", Preset::Showcase, 0, stage_game!("console")),
    ("Irori Cinema", Preset::Cinema, 2, stage_game!("cinema")),
    ("Irori Minimal", Preset::Compact, 3, stage_game!("minimal")),
    ("Irori Arcade", Preset::Cinema, 4, stage_game!("arcade")),
    (
        "Irori Dashboard",
        Preset::Showcase,
        1,
        stage_game!("dashboard"),
    ),
];

macro_rules! recipe {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packs/examples/stage/",
            $name,
            ".json"
        ))
    };
}
const PANELS: [&str; 5] = [
    recipe!("console"),
    recipe!("cinema"),
    recipe!("minimal"),
    recipe!("arcade"),
    recipe!("dashboard"),
];

pub(super) fn edition(i: usize) -> anyhow::Result<Design> {
    let &(name, preset, index, source) = EDITIONS
        .get(i)
        .ok_or_else(|| anyhow::anyhow!("unknown theme"))?;
    let mut d = desktop_project(Design::starter(preset)?);
    let seed = looks::palette(index).ok_or_else(|| anyhow::anyhow!("unknown palette"))?;
    d.draft.desktop.seed = seed;
    d.draft.name = name.into();
    d.allow_remix = true;
    if i < 3 {
        d.scenes_mut()
            .insert("desktop.game".into(), serde_json::from_str(source)?);
    }
    if preset == Preset::Showcase {
        for (id, scene) in d.scenes_mut() {
            if irori_packs::surfaces::template(id)
                == Some(irori_packs::surfaces::Template::Dashboard)
            {
                *scene = scene.edited(id, "root", Edit::Direction(Kind::Row))?.0;
            }
        }
    }
    flow::sequence(&mut d, false, preset != Preset::Compact)?;
    if let Some(slot) = i.checked_sub(3) {
        // Apply the authored game page after sequencing the other routes.
        d.scenes_mut()
            .insert("desktop.game".into(), serde_json::from_str(source)?);
        // The gallery is parsed only when the user opens a project on the worker.
        let doc = d.scenes_mut().entry("desktop.library".into()).or_default();
        if slot == 3 {
            *doc = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../packs/examples/prisma-library.json"
            )))?;
        } else {
            *doc = Default::default();
        }
        doc.widgets = Some(std::sync::Arc::new(serde_json::from_str(PANELS[slot])?));
    }
    d.review()?;
    Ok(d)
}

// These are layout diagrams. Reuse the three existing Studio images and
// never read a user's library or parse packs while paging the gallery.
fn stage_poster(i: usize, c: SeedSwatchColors) -> Div {
    use gpui_kit::{ObjectFit, StyledImage as _, img, relative};
    // Anchor the artwork to a fixed viewport. Asynchronous image measurements
    // must never change a card's height or push its caption off the page.
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        div()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(w))
            .h(relative(h))
            .rounded_md()
            .overflow_hidden()
    };
    let picture = |n, x, y, w, h| {
        let wide = w > 0.32;
        rect(x, y, w, h)
            .bg(c.accent.opacity([0.32, 0.54, 0.2][n % 3]))
            .child(
                img(crate::host::pack_theme::studio_art::sample(n).image(wide))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_md()
                    .object_fit(ObjectFit::Cover),
            )
    };
    let strip = |x: f32, y: f32, w: f32, h: f32, count: usize, start: usize| {
        let step = w / count as f32;
        (0..count).map(move |n| picture(n + start, x + n as f32 * step, y, step - 0.014, h))
    };
    let frame = div()
        .relative()
        .w_full()
        .h(rems(8.5))
        .overflow_hidden()
        .rounded_lg()
        .bg(c.background);
    match i {
        3 => frame
            .child(picture(1, 0.035, 0.07, 0.54, 0.43))
            .child(picture(0, 0.59, 0.07, 0.22, 0.86))
            .child(rect(0.825, 0.07, 0.14, 0.43).bg(c.accent))
            .child(rect(0.825, 0.54, 0.14, 0.39).bg(c.surface))
            .children(strip(0.035, 0.54, 0.555, 0.39, 3, 2)),
        4 => frame
            .child(picture(2, 0.035, 0.07, 0.66, 0.55))
            .children((0..3).map(|n| {
                rect(0.71, 0.07 + n as f32 * 0.2, 0.255, 0.15).bg(if n == 0 {
                    c.accent
                } else {
                    c.foreground.opacity(0.22)
                })
            }))
            .children(strip(0.035, 0.665, 0.945, 0.265, 6, 0)),
        5 => frame
            .child(rect(0.035, 0.09, 0.045, 0.82).bg(c.accent.opacity(0.3)))
            .children(strip(0.13, 0.1, 0.83, 0.36, 5, 0))
            .children(strip(0.13, 0.54, 0.83, 0.36, 5, 2)),
        6 => frame
            .child(picture(2, 0.05, 0.15, 0.25, 0.36))
            .child(picture(0, 0.7, 0.15, 0.25, 0.36))
            .child(picture(1, 0.275, 0.065, 0.45, 0.53))
            .child(
                rect(0.275, 0.065, 0.45, 0.53)
                    .border_1()
                    .border_color(c.accent),
            )
            .children(strip(0.035, 0.66, 0.945, 0.27, 5, 0)),
        _ => frame
            .child(rect(0.035, 0.07, 0.24, 0.24).bg(c.accent.opacity(0.27)))
            .children(
                [0.23, 0.49, 0.31, 0.42, 0.19]
                    .into_iter()
                    .enumerate()
                    .map(|(n, h)| rect(0.035 + n as f32 * 0.05, 0.92 - h, 0.039, h).bg(c.accent)),
            )
            .children(strip(0.31, 0.07, 0.67, 0.5, 4, 0))
            .child(picture(1, 0.31, 0.615, 0.655, 0.305)),
    }
}

fn poster(preset: Preset, c: SeedSwatchColors) -> Div {
    let line = |width: f32, h: f32, ink: gpui_kit::Hsla| {
        div()
            .w(gpui_kit::relative(width))
            .h(rems(h))
            .rounded_sm()
            .bg(ink)
    };
    let copy = v_flex()
        .flex_1()
        .gap_2()
        .child(line(0.56, 0.4, c.foreground))
        .child(line(0.95, 0.18, c.foreground.opacity(0.38)))
        .child(line(0.72, 0.18, c.foreground.opacity(0.38)))
        .child(line(0.4, 0.72, c.accent));
    let cover = v_flex()
        .w(gpui_kit::relative(0.32))
        .h(rems(4.6))
        .rounded_md()
        .bg(c.accent.opacity(0.32))
        .p_2()
        .justify_end()
        .child(line(0.67, 0.3, c.accent));
    let row = h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(c.surface);
    let row = if preset == Preset::Showcase {
        row.child(copy).child(cover)
    } else {
        row.child(cover).child(copy)
    };
    let tiles =
        h_flex()
            .w_full()
            .gap_1()
            .children((0..if preset == Preset::Compact { 6 } else { 4 }).map(|n| {
                div().flex_1().h(rems(1.4)).rounded_sm().bg(if n == 1 {
                    c.accent
                } else {
                    c.foreground.opacity(0.18)
                })
            }));
    let frame = v_flex()
        .w_full()
        .p_2()
        .gap_2()
        .rounded_lg()
        .bg(c.background);
    if preset == Preset::Cinema {
        frame.child(tiles).child(row)
    } else {
        frame.child(row).child(tiles)
    }
}

impl Sheet {
    pub(in crate::appearance) fn in_gallery(&self) -> bool {
        self.studio
            .as_ref()
            .is_some_and(|s| s.look.market && s.pane == Page::Looks)
    }
    pub(in crate::appearance) fn toggle_market(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.studio
            && !self.busy
            && !s.trying
            && s.pane == Page::Looks
        {
            s.look.market = !s.look.market;
            s.look.cursor = s.look.market.then_some((0, 0));
            s.focus.focus(w, cx);
            cx.notify();
        }
    }
    fn select_edition(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(i) = index.checked_sub(EDITIONS.len()) {
            let Some((name, d)) = self
                .studio
                .as_ref()
                .and_then(|s| s.look.local_gallery.as_ref())
                .and_then(|g| g.items.get(i))
                .cloned()
            else {
                return;
            };
            self.open_edition(name.into(), d, w, cx);
            return;
        }
        self.work(
            w,
            cx,
            move || edition(index),
            |ed, d, w, cx| ed.open_edition(d.draft.name.clone().into(), d, w, cx),
        );
    }
    fn open_edition(
        &mut self,
        name: SharedString,
        d: Design,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_market(w, cx);
        self.change_page(Page::Start, w, cx);
        self.propose(name, d, w, cx);
        if self.studio.as_ref().is_some_and(|s| s.pending.is_none()) {
            self.change_page(Page::Looks, w, cx);
        }
    }

    fn folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.in_gallery() {
            return;
        }
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("addons.lab.folder")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(e) = this.update_in(cx, move |ed, w, cx| {
                ed.busy = false;
                cx.notify();
                if let Ok(Ok(Some(paths))) = result
                    && let Some(folder) = paths.into_iter().next()
                {
                    ed.work(
                        w,
                        cx,
                        move || {
                            let mut gallery = LocalGallery::read(&folder)?;
                            let before = gallery.items.len();
                            gallery.items.retain(|(_, d)| d.draft.scope.desktop());
                            gallery.excluded += before - gallery.items.len();
                            Ok(gallery)
                        },
                        |ed, g, w, cx| {
                            if let Some(s) = &mut ed.studio
                                && s.look.market
                            {
                                let start = if g.items.is_empty() {
                                    0
                                } else {
                                    EDITIONS.len()
                                };
                                s.look.local_gallery = Some(Box::new(g));
                                s.look.cursor = Some((0, start));
                                s.focus.focus(w, cx);
                            }
                        },
                    );
                }
            }) {
                tracing::debug!("gallery closed: {e:#}");
            }
        })
        .detach();
    }
    pub(super) fn market_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        let i = s.look.cursor.map_or(0, |(_, i)| i);
        let count = EDITIONS.len() + s.look.local_gallery.as_ref().map_or(0, |g| g.items.len());
        match key {
            "left" | "up" => s.look.cursor = Some((0, (i + count - 1) % count)),
            "right" | "down" => s.look.cursor = Some((0, (i + 1) % count)),
            "pageup" => {
                s.look.cursor = Some((
                    0,
                    if i < 3 {
                        (count - 1) / 3 * 3
                    } else {
                        (i / 3 - 1) * 3
                    },
                ))
            }
            "pagedown" => {
                s.look.cursor = Some((
                    0,
                    if (i / 3 + 1) * 3 >= count {
                        0
                    } else {
                        (i / 3 + 1) * 3
                    },
                ))
            }
            "o" => self.folder(w, cx),
            "enter" | "space" => self.select_edition(i, w, cx),
            "backspace" | "escape" => self.toggle_market(w, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
    pub(super) fn market(&self, s: &State, w: &Window, cx: &Context<Self>) -> Div {
        let mut cards = if crate::host::style::visible_size(w).width / w.rem_size() < 36. {
            v_flex()
        } else {
            h_flex()
        };
        let local = s.look.local_gallery.as_deref();
        let count = EDITIONS.len() + local.map_or(0, |g| g.items.len());
        let page = s.look.cursor.map_or(0, |(_, i)| i.min(count - 1) / 3);
        for i in page * 3..count.min((page + 1) * 3) {
            let (name, preset, seed) = if let Some(&(name, preset, palette, _)) = EDITIONS.get(i) {
                let Some(seed) = looks::palette(palette) else {
                    continue;
                };
                (name, preset, seed)
            } else if let Some((name, design)) = local.and_then(|g| g.items.get(i - EDITIONS.len()))
            {
                let seed = &design.draft.desktop.seed;
                let preset =
                    if design.draft.desktop.density == crate::host::settings::Density::Compact {
                        Preset::Compact
                    } else {
                        Preset::Showcase
                    };
                (name.as_str(), preset, seed.clone())
            } else {
                continue;
            };
            let Some(colors) = seed_swatch_colors(&seed) else {
                continue;
            };
            let tag = format!("market-theme-{i}");
            let caption = match i
                .checked_sub(EDITIONS.len())
                .and_then(|j| local?.items.get(j))
            {
                Some((_, d)) if d.draft.name.is_empty() => format!("ZIP · {name}"),
                Some(_) => format!("{} · {name}", t("addons.studio.project")),
                None => name.to_owned(),
            };
            let active = self.session.current().draft.name == name
                && self.session.current().draft.desktop.seed == seed;
            cards = cards.child(
                looks::tile(
                    caption.clone().into(),
                    match i {
                        3..=7 => stage_poster(i, colors),
                        _ => poster(preset, colors),
                    }
                    .into_any_element(),
                    active,
                    s.look.cursor == Some((0, i)) && s.focus.is_focused(w),
                    cx,
                )
                .id(ElementId::Name(tag.clone().into()))
                .role(gpui_kit::Role::Button)
                .accessibility_id(tag.clone())
                .aria_label(caption)
                .aria_selected(active)
                .debug_selector(move || tag.clone())
                .when(!self.busy, |el| {
                    el.keyboard_focusable(cx)
                        .cursor_pointer()
                        .on_click(cx.listener(move |ed, _, w, cx| ed.select_edition(i, w, cx)))
                }),
            );
        }
        let owner = cx.entity();
        let review = owner.clone();
        let mut nav = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                button("market-folder", t("addons.lab.folder"), false)
                    .tip(format!("{} · O", t("addons.lab.folder")).into())
                    .off(self.busy)
                    .on_press(move |_, w, cx| owner.update(cx, |ed, cx| ed.folder(w, cx))),
            )
            .child(
                button("market-share", t("addons.share.review"), false)
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        review.update(cx, |ed, cx| {
                            ed.change_page(Page::Start, w, cx);
                            if !ed.name.read(cx).value().trim().is_empty() {
                                ed.build(w, cx);
                            }
                        })
                    }),
            );
        if count > 3 {
            for (id, mark, key) in [
                ("gallery-previous", "‹", "pageup"),
                ("gallery-next", "›", "pagedown"),
            ] {
                let view = cx.entity();
                let total = count.div_ceil(3);
                let to = if key == "pageup" {
                    (page + total - 1) % total
                } else {
                    (page + 1) % total
                };
                let caption = format!("{mark}  {}/{}", to + 1, total);
                nav = nav.child(button(id, caption.into(), false).off(self.busy).on_press(
                    move |_, w, cx| {
                        view.update(cx, |ed, cx| {
                            ed.market_key(key, w, cx);
                        });
                    },
                ));
            }
        }
        let mut body = v_flex().w_full().gap_2().child(nav);
        if let Some(g) = local {
            let more = if g.truncated { "+" } else { "" };
            body = body.child(muted(
                cx,
                format!(
                    "{} · {}  ·  {} {}{more}",
                    t("addons.lab.local"),
                    g.items.len(),
                    t("addons.mix.excluded"),
                    g.excluded
                ),
            ));
        }
        let label = if page * 3 < EDITIONS.len() {
            "addons.lab.bundled"
        } else {
            "manage.addons.tab.catalog"
        };
        body.child(muted(
            cx,
            format!("{} · {} / {}", t(label), page + 1, count.div_ceil(3)),
        ))
        .child(cards.w_full().gap_2())
    }
}
