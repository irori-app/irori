//! Portable library recipe editor. Local shortcuts are edited in the library.
use super::*;
use shelf::{
    edit::{mode_name, next_mode},
    plan,
};
impl Editor {
    pub(super) fn shelf_preview(
        &mut self,
        col: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.panel.desk.shelf;
        let mut tabs = row();
        for (mode, key) in [
            (Recipe::Classic, "settings.option.nav_sounds.classic"),
            (Recipe::Icons, "addons.shelf.icons"),
            (Recipe::Panel, "addons.shelf.panel"),
        ] {
            tabs = tabs.child(
                button(
                    format!("shelf-{mode:?}"),
                    t(key),
                    s.recipe == mode,
                    Edit::Set(Set::Shelf(Shelf { recipe: mode, ..s })),
                    cx,
                )
                .flex_1(),
            );
        }
        let owner = cx.weak_entity();
        let chooser = self.templates.chooser(
            move |choice, w, cx| {
                if let Some(owner) = owner.upgrade() {
                    owner.update(cx, |ed, cx| {
                        ed.templates.select(choice, &mut ed.panel);
                        ed.designer = Default::default();
                        ed.live_shelf = None;
                        ed.selection = 0;
                        ed.layer = 0;
                        ed.preview = None;
                        ed.reset = false;
                        ed.sync(w, cx);
                        cx.notify();
                    });
                }
            },
            cx,
        );
        let mut output = v_flex().gap_3().w_full().child(chooser).child(tabs);
        let mut controls = row().child(button(
            "stage-open",
            t("addons.studio.flow"),
            false,
            Edit::Tool(Tool::Stage),
            cx,
        ));
        if s.recipe == Recipe::Classic {
            return output.child(controls).child(self.board(cx));
        }
        controls = controls
            .child(button(
                "shelf-samples",
                t("addons.studio.samples"),
                !self.real_games,
                if self.real_games {
                    Edit::Set(Set::MyGames)
                } else {
                    Edit::Tool(Tool::Shelf)
                },
                cx,
            ))
            .child(button(
                "shelf-live",
                t("addons.lab.games"),
                self.real_games,
                if self.real_games {
                    Edit::Tool(Tool::Shelf)
                } else {
                    Edit::Set(Set::MyGames)
                },
                cx,
            ));
        output = output.child(controls);
        if self.real_games {
            if self.live_shelf.is_none() {
                self.live_shelf = shelf::preview(&self.panel, w, cx);
            }
            if let Some(view) = self.live_shelf.clone() {
                return output
                    .child(
                        v_flex()
                            .relative()
                            .w_full()
                            .h(rems((col * 0.5).clamp(10., 23.)))
                            .overflow_hidden()
                            .child(view)
                            .child(div().absolute().inset_0().occlude()),
                    )
                    .child(label(t("addons.lab.private")));
            }
            return output.child(label(t("addons.scene.empty")));
        }
        let mut user = crate::host::models::UserData::default();
        let games: Vec<_> = (0..18)
            .map(|i| {
                Arc::new(GameInfo {
                    app_name: i.to_string(),
                    ..Default::default()
                })
            })
            .collect();
        user.favourites.insert(games[2].key_str().to_string());
        let map = plan::build(
            &self.panel,
            &games,
            &user,
            &Arrangement::default(),
            "",
            6,
            false,
        );
        let gap = (0.15 + f32::from(s.gap) * 0.1).min(col / 36.);
        let step = (col / 6.).clamp(1., 7.);
        let mut surface = div().relative().w(rems(step * 6. - gap)).h(rems(step * 3.));
        let radius = rems(f32::from(s.radius) * 0.16);
        for &c in map.pages.first().into_iter().flatten() {
            let (x, y) = c.origin(6);
            let radius = if s.format == CardFormat::Round
                && c.w == c.h
                && matches!(c.kind, plan::Kind::Game(..))
            {
                rems(step * 0.5)
            } else {
                radius
            };
            let mut item = v_flex()
                .items_center()
                .justify_center()
                .absolute()
                .left(rems(x as f32 * step))
                .top(rems(y as f32 * step))
                .rounded(radius)
                .overflow_hidden()
                .w(rems(c.w as f32 * step - gap))
                .h(rems(c.h as f32 * step - gap))
                .bg(if s.tint {
                    cx.theme().primary.opacity(0.18)
                } else {
                    cx.theme().secondary
                });
            match c.kind {
                plan::Kind::Game(i, _) => {
                    item = item.child(art(i).rounded(radius));
                    if s.titles {
                        item = item.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .rounded_b(radius)
                                .w_full()
                                .bg(cx.theme().background.opacity(0.86))
                                .text_center()
                                .child(format!("{:02}", i + 1)),
                        )
                    }
                }
                plan::Kind::Widget(i) => {
                    if let Some(icon) = self
                        .panel
                        .tiles
                        .get(i)
                        .and_then(|t| t.parts.first())
                        .map(|part| part.source.icon())
                    {
                        item = item.child(gpui_kit::component::Icon::new(icon));
                    }
                }
                _ => {}
            }
            surface = surface.child(item);
        }
        output = output
            .child(surface)
            .child(label(t("addons.studio.samples")));
        output.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("addons.shelf.hint")),
        )
    }
    pub(super) fn shelf_options(&self, cx: &Context<Self>) -> Div {
        let s = self.panel.desk.shelf;
        let mut d = v_flex().gap_2().child(label(t("addons.scene.grid")));
        if s.recipe == Recipe::Classic {
            return d.child(t("settings.option.nav_sounds.classic"));
        }
        let set = |v| Edit::Set(Set::Shelf(v));
        let owner = cx.weak_entity();
        d = d.child(irori_ui_dialogs::pane_designer::card_controls(
            s,
            move |v, w, cx| {
                owner
                    .update(cx, |ed, cx| ed.edit(Edit::Set(Set::Shelf(v)), w, cx))
                    .ok();
            },
            cx,
        ));
        d = d
            .child(
                row()
                    .child(button(
                        "shelf-gap",
                        format!("{} · {}", t("addons.label.spacing"), s.gap),
                        false,
                        set(Shelf {
                            gap: (s.gap + 1) % 5,
                            ..s
                        }),
                        cx,
                    ))
                    .child(button(
                        "shelf-radius",
                        format!("{} · {}", t("addons.shelf.corners"), s.radius),
                        false,
                        set(Shelf {
                            radius: (s.radius + 1) % 7,
                            ..s
                        }),
                        cx,
                    )),
            )
            .child(
                row()
                    .child(button(
                        "shelf-titles",
                        t("library.sort.title"),
                        s.titles,
                        set(Shelf {
                            titles: !s.titles,
                            ..s
                        }),
                        cx,
                    ))
                    .child(button(
                        "shelf-bg",
                        t("addons.widgets.accent"),
                        s.tint,
                        set(Shelf { tint: !s.tint, ..s }),
                        cx,
                    ))
                    .when(s.recipe == Recipe::Panel, |r| {
                        r.child(button(
                            "shelf-highlights",
                            t("ui.studio.spotlight"),
                            s.highlights,
                            set(Shelf {
                                highlights: !s.highlights,
                                ..s
                            }),
                            cx,
                        ))
                    }),
            );
        let mut effects = row();
        for (effect, key) in [
            (Effect::Outline, "library.look.hover_outline"),
            (Effect::Zoom, "addons.scene.zoom"),
            (Effect::Glow, "addons.shelf.glow"),
            (Effect::Lift, "library.look.hover_lift"),
            (Effect::Swing, "addons.shelf.swing"),
        ] {
            effects = effects.child(button(
                format!("focus-{effect:?}"),
                t(key),
                s.effect == effect,
                set(Shelf { effect, ..s }),
                cx,
            ))
        }
        d.child(label(t("addons.scene.select")))
            .child(effects)
            .child(label(t("settings.field.ui_animated_artwork.label")))
            .child(
                row()
                    .child(button(
                        "shelf-playback",
                        mode_name(s.playback),
                        false,
                        set(Shelf {
                            playback: next_mode(s.playback),
                            ..s
                        }),
                        cx,
                    ))
                    .child(button(
                        "shelf-economy",
                        t("addons.shelf.economy"),
                        s.economy,
                        set(Shelf {
                            economy: !s.economy,
                            ..s
                        }),
                        cx,
                    )),
            )
            .when(
                !crate::host::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ui
                    .animated_artwork
                    .animates(true),
                |v| v.child(div().text_sm().child(t("addons.shelf.disabled"))),
            )
    }
}
