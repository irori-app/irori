use super::*;
use crate::slots_prefs::{render_seed_swatch, seed_swatch_colors};
use gpui_kit::{ObjectFit, StyledImage as _, img, prelude::FluentBuilder as _};
use irori_packs::PackTarget;

const MEDIA: [(Media, &str); 5] = [
    (Media::Wallpaper, "share-background"),
    (Media::Font, "share-typeface"),
    (Media::PlayIcon, "share-icon"),
    (Media::AcceptGlyph, "share-glyph"),
    (Media::MoveCue, "share-sound"),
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
    pub(super) fn footer(view: &Entity<Self>, cx: &mut App) -> AnyElement {
        if let Some(footer) = Self::release_footer(view, cx) {
            return footer;
        }
        let sheet = view.read(cx);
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
        if sheet.studio.is_some() && sheet.ready.is_none() && sheet.adding.is_none() {
            let draft = view.clone();
            buttons.push(
                CapsuleBtn::outline("studio-save", t("addons.studio.save"))
                    .debug("studio-save")
                    .off(busy)
                    .on_press(move |_, w, cx| draft.update(cx, |s, cx| s.save_draft(w, cx)))
                    .into_any_element(),
            );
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
        let mut scopes = h_flex().flex_wrap().gap_2();
        for (id, label, scope) in [
            (
                "share-desktop",
                t("settings.addons.target.desktop"),
                Scope::Desktop,
            ),
            (
                "share-screen",
                t("settings.addons.target.bigpicture"),
                Scope::BigScreen,
            ),
            ("share-both", t("addons.share.both"), Scope::Both),
        ] {
            let v = cx.entity();
            scopes = scopes.child(
                button(id, label, self.session.current().draft.scope == scope)
                    .off(self.busy || (!self.has_screen && scope.screen()))
                    .on_press(move |_, _, cx| {
                        v.update(cx, |s, cx| {
                            s.session.change(|d| d.draft.scope = scope);
                            cx.notify();
                        })
                    }),
            );
        }
        let scope = self.session.current().draft.scope;
        let mut body = v_flex()
            .gap_2()
            .w_full()
            .child(muted(
                cx,
                format!("{} · 1…60", t("manage.addons.catalog.sort_name")),
            ))
            .child(Input::new(&self.name).disabled(self.busy))
            .child(scopes)
            .child(muted(cx, t("addons.share.privacy")));
        for (active, title, seed) in [
            (
                scope.desktop(),
                t("settings.addons.target.desktop"),
                &self.session.current().draft.desktop.seed,
            ),
            (
                scope.screen(),
                t("settings.addons.target.bigpicture"),
                &self.session.current().draft.screen.seed,
            ),
        ] {
            if active && let Some(swatch) = seed_swatch_colors(seed) {
                body = body.child(
                    h_flex()
                        .gap_2()
                        .justify_between()
                        .child(title)
                        .child(render_seed_swatch(swatch, 1., cx)),
                );
            }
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
                Media::PlayIcon => "manage.addons.catalog.badge_icons",
                Media::AcceptGlyph => "manage.addons.catalog.badge_glyphs",
                Media::MoveCue => "manage.addons.catalog.badge_sounds",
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
                    Media::PlayIcon | Media::AcceptGlyph => "SVG · ≤ 64 KiB",
                    Media::MoveCue => "WAV · PCM",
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
            .child(muted(cx, t("manage.mod_store.detail.license")))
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
                        format!("{} · {} KiB", m.id, r.file.size().div_ceil(1024)),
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
        if let Some(b) = &m.bigpicture {
            body = body.child(div().text_sm().child(format!(
                "{} · {} · {} · {}",
                t("settings.addons.target.bigpicture"),
                b.font.as_deref().unwrap_or("irori"),
                t(&format!(
                    "bigpicture.layout.{}",
                    self.session.current().draft.screen.layout
                )),
                match self.session.current().draft.screen.covers.shape.as_deref() {
                    Some("auto") => t("bigpicture.display.auto"),
                    Some("landscape") => t("bigpicture.cover_shape.landscape"),
                    Some("square") => t("bigpicture.cover_shape.square"),
                    _ => t("bigpicture.cover_shape.portrait"),
                }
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(release) = self.release_page(cx) {
            release
        } else if let Some(r) = &self.ready {
            self.result(r, cx)
        } else if let Some(kind) = self.adding {
            self.media(kind, cx)
        } else if self.studio.is_some() {
            self.editor(cx)
        } else {
            self.choose(cx)
        }
    }
}
