use super::*;
use crate::palette::{render_seed_swatch, seed_swatch_colors};
use gpui_kit::{ObjectFit, StyledImage as _, img, prelude::FluentBuilder as _};
use irori_packs::PackTarget;

const MEDIA: [(Media, &str); 3] = [
    (Media::Wallpaper, "share-background"),
    (Media::Font, "share-typeface"),
    (Media::PlayIcon, "share-icon"),
];

pub(super) fn button(id: &'static str, label: SharedString, selected: bool) -> CapsuleBtn {
    let mut btn = if selected {
        CapsuleBtn::primary(id, label)
    } else {
        CapsuleBtn::outline(id, label)
    }
    .debug(id);
    btn.toggled = Some(selected);
    btn
}

pub(super) fn muted(cx: &App, label: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .whitespace_normal()
        .child(label.into())
}

impl Sheet {
    fn open_widgets(widgets: &Entity<Self>, w: &mut Window, cx: &mut App) {
        Self::widget_target(widgets, crate::widgets::Destination::Gallery, w, cx);
    }
    pub(super) fn widget_target(
        widgets: &Entity<Self>,
        entry: crate::widgets::Destination,
        w: &mut Window,
        cx: &mut App,
    ) {
        studio::art::gallery(cx);
        let mut catalog = crate::widgets::Catalog::default();
        catalog.entry = entry;
        catalog.art = Some(studio::art::source);
        for scene in widgets.read(cx).session.current().scenes.values() {
            if let Some(book) = &scene.cards {
                catalog.add(book);
            }
        }
        let v = widgets.downgrade();
        let panel = widgets
            .read(cx)
            .session
            .current()
            .scenes
            .get("desktop.library")
            .and_then(|d| d.widgets.as_deref())
            .cloned()
            .unwrap_or_default();
        let leave = widgets.downgrade();
        let editor = crate::widgets::project(
            panel,
            catalog,
            move |panel, w, cx| {
                if let Err(err) = v.update(cx, |ed, cx| {
                    ed.session.change(|design| {
                        let doc = design
                            .scenes_mut()
                            .entry("desktop.library".into())
                            .or_default();
                        doc.widgets = panel;
                        if *doc == Default::default() {
                            design.scenes_mut().remove("desktop.library");
                        }
                    });
                    ed.sync_desk();
                    if ed
                        .studio
                        .as_ref()
                        .is_some_and(|s| s.pane == studio::Page::Compare)
                    {
                        ed.refresh_comparison(w, cx);
                    }
                    cx.notify();
                }) {
                    tracing::debug!("Widget view dropped: {err:#}");
                }
            },
            move |cx| {
                if let Some(view) = leave.upgrade() {
                    view.update(cx, |ed, cx| {
                        ed.widgets = None;
                        cx.notify()
                    })
                }
            },
            w,
            cx,
        );
        widgets.update(cx, |ed, cx| {
            ed.widgets = Some(editor);
            if let Some(s) = &ed.studio {
                s.focus.focus(w, cx);
            }
            cx.notify()
        });
    }
    pub(super) fn toolbar(view: &Entity<Self>, window: &Window, cx: &App) -> AnyElement {
        use gpui_kit::{assets::IconName as I, component::Icon};
        let ed = view.read(cx);
        let mut row = h_flex()
            .w_full()
            .min_w_0()
            .pr_8()
            .gap_2()
            .child(Icon::new(I::Palette).text_color(cx.theme().primary))
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .child(t("addons.studio.title")),
            );
        if ed.widgets.is_some() {
            return row
                .child(" / ")
                .child(t("ui.studio.widgets"))
                .into_any_element();
        }
        let Some(state) = &ed.studio else {
            return row.into_any_element();
        };
        if ed.ready.is_some()
            || ed.adding.is_some()
            || ed.editing_details()
            || state.trying
            || ed.in_gallery()
        {
            return row.into_any_element();
        }
        let compact = crate::host::style::visible_size(window).width / window.rem_size() < 43.;
        let name = ed.name.read(cx).value();
        let changed = ed.saved_name.as_ref().map_or_else(
            || ed.session.is_dirty() || ed.session.current().draft.name != name.as_ref(),
            |last| ed.session.is_dirty() || last.as_str() != name.as_ref(),
        );
        let name = if name.is_empty() {
            state.source.clone()
        } else {
            name
        };
        if changed && !compact {
            row = row.child(
                div()
                    .rounded_full()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().primary.opacity(0.14))
                    .text_sm()
                    .child(t("addons.studio.changed")),
            );
        }
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(name),
        );
        for (forward, id, key, icon) in [
            (false, "studio-undo", "bigpicture.hint.undo", I::Undo2),
            (true, "studio-redo", "bigpicture.hint.redo", I::Redo2),
        ] {
            let owner = view.clone();
            row = row.child(
                CapsuleBtn::icon_only(id, icon, t(key))
                    .debug(id)
                    .off(ed.busy || !ed.session.can_step(forward))
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| ed.history(forward, w, cx))
                    }),
            );
        }
        let label = t("ui.studio.library.title");
        let toolbar = if crate::host::style::visible_size(window).width / window.rem_size() < 72. {
            CapsuleBtn::icon_only("studio-library", I::ListFilter, label)
        } else {
            CapsuleBtn::outline("studio-library", label).btn_icon(I::ListFilter)
        };
        row = row.child(
            toolbar
                .debug("studio-library")
                .off(ed.busy)
                .on_press(|_, w, cx| irori_ui_dialogs::library_toolbar::open(w, cx)),
        );
        let widgets = view.clone();
        let btn = if compact
            || crate::host::style::visible_size(window).width / window.rem_size() < 57.
        {
            CapsuleBtn::icon_only("studio-widgets", I::Package, t("ui.studio.widgets"))
        } else {
            CapsuleBtn::outline("studio-widgets", t("ui.studio.widgets"))
                .btn_icon(I::LayoutDashboard)
        };
        row = row.child(
            btn.debug("studio-widgets")
                .off(ed.busy)
                .on_press(move |_, w, cx| Self::open_widgets(&widgets, w, cx)),
        );
        let fullscreen = view.clone();
        let board = view.clone();
        let key = if ed.desk.is_some() {
            t("game.page.back")
        } else {
            t("addons.compose.editor")
        };
        let visual = if compact {
            CapsuleBtn::icon_only("studio-compose", I::Grid3x3, key)
        } else {
            CapsuleBtn::ghost("studio-compose", key).btn_icon(I::Grid3x3)
        };
        row = row
            .child(
                visual
                    .debug("studio-compose")
                    .off(ed.busy)
                    .on_press(move |_, w, cx| board.update(cx, |ed, cx| ed.visual_toggle(w, cx))),
            )
            .child(
                CapsuleBtn::icon_only(
                    "studio-fullscreen",
                    I::Monitor,
                    t("shell.palette.toggle_fullscreen"),
                )
                .debug("studio-fullscreen")
                .on_press(move |_, w, cx| {
                    fullscreen.update(cx, |ed, cx| {
                        ed.restore_screen = !w.is_fullscreen();
                        w.toggle_fullscreen();
                        cx.notify();
                    })
                }),
            );
        let draft = view.clone();
        let save = if compact {
            CapsuleBtn::icon_only("studio-save", I::Save, t("addons.studio.save"))
        } else {
            CapsuleBtn::ghost("studio-save", t("addons.studio.save")).btn_icon(I::Save)
        };
        row = row
            .child(
                div()
                    .w_1()
                    .h_4()
                    .border_l_1()
                    .border_color(cx.theme().border),
            )
            .child(
                save.debug("studio-save")
                    .off(ed.busy)
                    .on_press(move |_, w, cx| draft.update(cx, |ed, cx| ed.save_draft(w, cx))),
            );
        if state.pane != studio::Page::Start {
            let export = view.clone();
            row = row.child(
                if state.pane == studio::Page::Compare
                    && crate::host::style::visible_size(window).width / window.rem_size() > 70.
                {
                    CapsuleBtn::outline("share-review", t("addons.share.review"))
                        .btn_icon(I::Package)
                } else {
                    CapsuleBtn::icon_only("share-review", I::Package, t("addons.share.review"))
                }
                .debug("share-review")
                .off(ed.busy)
                .on_press(move |_, w, cx| export.update(cx, |ed, cx| ed.build(w, cx))),
            );
        }
        row.into_any_element()
    }

    pub(super) fn footer(view: &Entity<Self>, window: &Window, cx: &mut App) -> AnyElement {
        if view.read(cx).widgets.is_some() {
            return div().into_any_element();
        }
        if let Some(footer) = Self::release_footer(view, cx) {
            return footer;
        }
        let sheet = view.read(cx);
        if sheet.desk.is_some() && sheet.ready.is_none() && sheet.adding.is_none() {
            return div().into_any_element();
        }
        if sheet.editing_details() {
            return div().into_any_element();
        }
        if sheet.studio.as_ref().is_some_and(|s| s.trying) {
            return Self::try_footer(view, cx);
        }
        if sheet.in_gallery() && sheet.ready.is_none() && sheet.adding.is_none() {
            let owner = view.clone();
            return modal_footer(
                None,
                vec![
                    CapsuleBtn::outline("gallery-return", t("addons.look.looks"))
                        .debug("gallery-return")
                        .off(sheet.busy)
                        .on_press(move |_, w, cx| {
                            owner.update(cx, |ed, cx| ed.toggle_market(w, cx))
                        })
                        .into_any_element(),
                ],
                cx,
            );
        }
        let busy = sheet.busy;
        let back = view.clone();
        let next = view.clone();
        let mut buttons = Vec::new();
        if sheet.adding.is_some() || sheet.ready.is_some() {
            buttons.push(
                CapsuleBtn::ghost("share-edit", t("settings.common.edit"))
                    .debug("share-edit")
                    .off(busy)
                    .on_press(move |_, _, cx| back.update(cx, |s, cx| s.edit(cx)))
                    .into_any_element(),
            );
        } else {
            buttons.push(
                CapsuleBtn::ghost("share-cancel", t("settings.common.cancel"))
                    .debug("share-cancel")
                    .on_press(|_, w, cx| w.close_dialog(cx))
                    .into_any_element(),
            );
        }
        if let Some(state) = &sheet.studio
            && sheet.adding.is_none()
            && sheet.ready.is_none()
            && state.pane != studio::Page::Start
        {
            buttons.push(
                CapsuleBtn::primary("studio-try", t("addons.look.try"))
                    .md()
                    .debug("studio-try")
                    .off(busy)
                    .on_press(move |_, w, cx| next.update(cx, |s, cx| s.try_now(true, w, cx)))
                    .into_any_element(),
            );
            if let Some(status) = Self::status_bar(view, window, cx) {
                return h_flex()
                    .w_full()
                    .gap_1()
                    .flex_wrap()
                    .justify_between()
                    .child(status)
                    .child(h_flex().gap_2().children(buttons))
                    .into_any_element();
            }
            return modal_footer(None, buttons, cx);
        }
        let action = if let Some(r) = &sheet.ready {
            let test = view.clone();
            buttons.push(
                CapsuleBtn::outline("share-check", t("addons.share.check"))
                    .debug("share-check")
                    .off(busy || r.passed)
                    .on_press(move |_, w, cx| test.update(cx, |s, cx| s.check(w, cx)))
                    .into_any_element(),
            );
            CapsuleBtn::primary("share-save", t("settings.common.save"))
                .debug("share-save")
                .on_press(move |_, w, cx| next.update(cx, |s, cx| s.save(w, cx)))
        } else if sheet.adding.is_some() {
            CapsuleBtn::primary("share-pick", t("addons.share.added"))
                .debug("share-pick")
                .off(!sheet.rights || busy)
                .on_press(move |_, w, cx| next.update(cx, |s, cx| s.pick(w, cx)))
        } else {
            CapsuleBtn::primary("share-review", t("addons.share.review"))
                .debug("share-review")
                .on_press(move |_, w, cx| next.update(cx, |s, cx| s.build(w, cx)))
        };
        buttons.push(action.busy(busy).into_any_element());
        modal_footer(None, buttons, cx)
    }

    pub(super) fn choose(&self, cx: &mut Context<Self>) -> AnyElement {
        let scope = self.session.current().draft.scope;
        let mut body = v_flex()
            .gap_2()
            .w_full()
            .child(muted(
                cx,
                format!("{} · 1…60", t("manage.addons.catalog.sort_name")),
            ))
            .child(Input::new(&self.name).disabled(self.busy))
            .child(muted(cx, t("addons.share.privacy")));
        if self.fallback.is_some() {
            let label = t("settings.addons.target.desktop");
            body = body.child(muted(
                cx,
                format!(
                    "{} · {} · {}",
                    t("ui.exe_picker.badge_current"),
                    label,
                    t("addons.studio.copy_fallback")
                ),
            ));
        }
        if let Some(swatch) = seed_swatch_colors(&self.session.current().draft.desktop.seed) {
            body = body.child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(t("settings.addons.target.desktop"))
                    .child(render_seed_swatch(swatch, 1., cx)),
            );
        }
        let mut row = h_flex().flex_wrap().gap_2();
        for (kind, id) in MEDIA {
            if !eligible(scope, kind) {
                continue;
            }
            let selected = self
                .session
                .current()
                .files
                .iter()
                .any(|f| f.kind() == kind);
            let view = cx.entity();
            let label = t(match kind {
                Media::Wallpaper => "settings.art.background",
                Media::Font => "settings.field.ui_font_family.label",
                _ => "manage.addons.catalog.badge_icons",
            });
            row = row.child(
                button(id, label, selected)
                    .tip(kind.path().into())
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        view.update(cx, |s, cx| {
                            s.adding = Some(kind);
                            s.rights = false;
                            s.credit.update(cx, |v, cx| v.set_value("", w, cx));
                            s.license.update(cx, |v, cx| v.set_value("", w, cx));
                            s.credit.focus_handle(cx).focus(w, cx);
                            cx.notify();
                        })
                    }),
            );
        }
        body.child(muted(cx, t("addons.share.assets")))
            .child(row)
            .into_any_element()
    }

    fn media(&self, kind: Media, cx: &mut Context<Self>) -> AnyElement {
        let rights = cx.entity();
        let remove = cx.entity();
        let existing = self
            .session
            .current()
            .files
            .iter()
            .find(|f| f.kind() == kind);
        v_flex()
            .w_full()
            .gap_2()
            .child(kind.path())
            .child(muted(
                cx,
                match kind {
                    Media::Wallpaper => "PNG / JPG / WebP · 320 × 180 … 2560 × 1600 · ≤ 4 MiB",
                    Media::Font => "TrueType · ≤ 2 MiB",
                    _ => "SVG · ≤ 64 KiB",
                },
            ))
            .when_some(existing, |body, f| {
                body.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(muted(cx, format!("{} · {}", f.credit(), f.license())))
                        .child(
                            CapsuleBtn::ghost("share-remove", t("settings.common.remove"))
                                .off(self.busy)
                                .on_press(move |_, _, cx| {
                                    remove.update(cx, |s, cx| {
                                        s.session.change(|d| d.files.retain(|a| a.kind() != kind));
                                        s.edit(cx);
                                    })
                                }),
                        ),
                )
            })
            .child(muted(cx, t("addons.share.credits")))
            .child(Input::new(&self.credit).disabled(self.busy))
            .child(muted(cx, t("addons.label.license")))
            .child(Input::new(&self.license).disabled(self.busy))
            .child(
                button("share-rights", t("addons.share.rights"), self.rights)
                    .off(self.busy)
                    .on_press(move |_, _, cx| {
                        rights.update(cx, |s, cx| {
                            s.rights = !s.rights;
                            cx.notify();
                        })
                    }),
            )
            .into_any_element()
    }

    fn result(&self, r: &Ready, cx: &Context<Self>) -> AnyElement {
        let m = r.review.manifest();
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_1()
                    .child(m.name.clone())
                    .child(muted(
                        cx,
                        format!(
                            "{} · {} · {} KiB",
                            m.id,
                            m.version,
                            r.file.size().div_ceil(1024)
                        ),
                    )),
            )
            .when(r.passed, |col| {
                col.child(div().text_sm().child(t("addons.share.passed")))
            })
            .child(
                img(r.image.clone())
                    .w_full()
                    .h(rems(12.))
                    .object_fit(ObjectFit::Contain),
            )
            .child(muted(
                cx,
                format!(
                    "WCAG  Aa {:.2} ∶ 1   ·   {} {:.2} ∶ 1",
                    r.review.text_ratio,
                    t("bigpicture.editor.accent"),
                    r.review.accent_ratio
                ),
            ))
            .child(muted(cx, "manifest.json + preview.png"));
        if !r.review.corrections.is_empty() {
            body = body.child(muted(cx, t("addons.share.changes")));
        }
        for change in &r.review.corrections {
            let surface = match change.surface {
                PackTarget::Desktop => t("settings.addons.target.desktop"),
                PackTarget::Bigpicture => t("settings.addons.target.bigpicture"),
            };
            let label = match change.field {
                "foreground" => SharedString::from("Aa"),
                "accent" => t("bigpicture.editor.accent"),
                _ => SharedString::from("◉"),
            };
            body = body.child(div().text_sm().child(format!(
                "{} · {}  {} → {}",
                surface, label, change.before, change.after
            )));
        }
        if let Some(d) = &m.desktop {
            let style = &self.session.current().draft.desktop;
            body = body.child(div().text_sm().child(format!(
                "{} · {} · {:.0}% · {:.0}px ↑{:.0}px",
                t("settings.addons.target.desktop"),
                d.font.as_deref().unwrap_or("irori"),
                style.typography * 100.,
                style.radius,
                style.lift
            )));
        }
        if self.studio.is_some() && r.passed {
            body = body.child(self.release_button(cx));
        }
        for f in self.included() {
            body = body.child(div().text_sm().child(format!(
                "{} · {} · {}",
                f.kind().path(),
                f.credit(),
                f.license()
            )));
        }
        body.into_any_element()
    }
}

impl Render for Sheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cache = self.image_cache.clone();
        let v2_banner = self.session.current().has_v2_scenes().then(|| {
            div()
                .w_full()
                .px_3()
                .py_2()
                .mb_2()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().primary.opacity(0.45))
                .bg(cx.theme().primary.opacity(0.10))
                .text_sm()
                .child(t("addons.studio.v2_preserved_banner"))
        });
        if let (Some(view), Some(state)) = (&self.widgets, &self.studio) {
            use gpui_kit::InteractiveElement as _;
            return div()
                .w_full()
                .image_cache(cache)
                .track_focus(&state.focus)
                .child(view.clone())
                .capture_key_down(cx.listener(|ed, key: &gpui_kit::KeyDownEvent, w, cx| {
                    if key.keystroke.key == "escape" && !key.keystroke.modifiers.modified() {
                        w.prevent_default();
                        cx.stop_propagation();
                        if !cx.stop_active_drag(w) {
                            ed.widgets = None;
                            cx.notify();
                        }
                    }
                }))
                .into_any_element();
        }
        let body = if let Some(release) = self.release_page(cx) {
            release
        } else if let Some(r) = &self.ready {
            self.result(r, cx)
        } else if let Some(kind) = self.adding {
            self.media(kind, cx)
        } else if let (Some(d), Some(s)) = (&self.desk, &self.studio) {
            return div()
                .w_full()
                .image_cache(cache)
                .when_some(v2_banner, |el, b| el.child(b))
                .child(self.visual_board(d, s, window, cx))
                .into_any_element();
        } else if self.studio.is_some() {
            self.editor(window, cx)
        } else {
            self.choose(cx)
        };
        let body = match v2_banner {
            Some(banner) => v_flex()
                .w_full()
                .child(banner)
                .child(body)
                .into_any_element(),
            None => body,
        };
        let Some(state) = &self.studio else {
            return div()
                .w_full()
                .image_cache(cache)
                .child(body)
                .into_any_element();
        };
        let cap = crate::host::components::clamped_modal_height(
            if window.is_fullscreen() { 160. } else { 55. },
            window,
        );
        if self.ready.is_none()
            && self.adding.is_none()
            && let Some(scroll) = state.layout_scroll()
        {
            use gpui_kit::{
                InteractiveElement as _, StatefulInteractiveElement as _,
                component::scroll::ScrollableElement as _,
            };
            return div()
                .w_full()
                .image_cache(cache)
                .max_h(cap)
                .id("studio-layout-scroll")
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(body)
                .vertical_scrollbar(scroll)
                .into_any_element();
        }
        div()
            .w_full()
            .image_cache(cache)
            .child(crate::host::style::max_h_scroll(
                "share-scroll",
                cap,
                div().w_full().child(body),
            ))
            .into_any_element()
    }
}
