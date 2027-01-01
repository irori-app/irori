//! Render implementation for the AAA Command Center (`Ctrl+K` / Quick Launcher).

use super::*;
use gpui_kit::KeyDownEvent;
use irori_ui::i18n::t_args;

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let host = self.host;
        let on_query = {
            let w = weak.clone();
            move |q: &str, _: &mut Window, cx: &mut App| {
                let _ = w.update(cx, |v, cx| v.set_query(q, cx));
            }
        };
        let on_select = {
            let w = weak.clone();
            move |ix: IndexPath, _: &mut Window, cx: &mut App| {
                let Some(view) = w.upgrade() else { return };
                let (row, preview) = {
                    let v = view.read(cx);
                    (v.row_at(ix).cloned(), v.preview.clone())
                };
                preview.update(cx, |p, cx| p.show(row, cx));
                view.update(cx, |_, cx| cx.notify());
            }
        };
        let on_confirm = {
            let w = weak.clone();
            move |ix: IndexPath, window: &mut Window, cx: &mut App| {
                let Some(view) = w.upgrade() else { return };
                if let Some(row) = view.read(cx).row_at(ix).cloned() {
                    Self::confirm(&view, host, row, window, cx);
                }
            }
        };
        let on_scope: rows::ScopeCallback = {
            let w = weak.clone();
            Rc::new(move |s, window, cx| {
                let _ = w.update(cx, |v, cx| v.apply_scope(s, window, cx));
            })
        };
        let on_back: rows::UiCallback = {
            let w = weak.clone();
            Rc::new(move |window, cx| {
                let _ = w.update(cx, |v, cx| v.set_level(Level::Root, window, cx));
            })
        };
        let on_reset: rows::UiCallback = Rc::new(move |window, cx| {
            let _ = weak.update(cx, |v, cx| v.clear_search(window, cx));
        });

        let parsed = parse_input(&self.query);
        let active_scope = parsed.scope;
        let has_query = !parsed.text.is_empty();
        let game_title = |id| {
            irori_ui::backend(cx)
                .game(id)
                .map(|g| g.title.clone())
                .unwrap_or_default()
        };
        let placeholder = match &self.level {
            Level::Root => match active_scope {
                ScopeFilter::Settings => t("shell.palette.placeholder.settings"),
                ScopeFilter::Commands => t("shell.palette.placeholder.commands"),
                ScopeFilter::Categories => t("shell.palette.placeholder.views"),
                ScopeFilter::All | ScopeFilter::PlayIntent => t("shell.search.placeholder"),
            },
            Level::Game(id) => t_args(
                "shell.palette.actions_placeholder",
                &[("title", &game_title(id))],
            ),
            Level::Random => t("shell.palette.random_placeholder"),
            Level::Picked(_, id) => t_args(
                "shell.palette.picked_placeholder",
                &[("title", &game_title(id))],
            ),
        };

        let launcher = self.host == Host::Window;
        let rem = window.rem_size();
        let body_h = height(launcher, window, cx);
        // Search input row inside `Command` is ~2.35rem tall; let the virtual
        // list span the full remaining body height right down to the footer.
        let list_max_h = (body_h - rem * 2.35).max(rem * 5.);

        let mut list = Command::new(&self.state)
            .bordered(false)
            .bg(gpui_kit::transparent_black())
            .rounded(px(0.))
            .h_full()
            .placeholder(placeholder)
            .max_h(list_max_h)
            .filterable(false)
            .on_query(on_query)
            .on_select(on_select)
            .on_confirm(on_confirm)
            .empty(move |_, _, cx| {
                rows::empty_state(active_scope, has_query, on_reset.clone(), cx)
            });

        for (ix, group) in self.shown.iter().enumerate() {
            if ix > 0 {
                list = list.separator();
            }
            let mut cmd_group = CommandGroup::new();
            if !group.heading.is_empty() {
                cmd_group = cmd_group.label(group.heading.clone());
            }
            cmd_group = cmd_group.items(group.rows.iter().map(Row::item));
            list = list.group(cmd_group);
        }

        let theme = cx.theme();
        let radius = theme.radius_lg;
        let (surface, border, spec) = (
            theme.popover,
            irori_ui::surface::hairline_strong(cx),
            irori_ui::surface::specular_color(cx),
        );
        let selected_row = self.selected(cx).cloned();
        let total_rows = self.total_rows();

        v_flex()
            .relative()
            .image_cache(self.images.clone())
            .w_full()
            .bg(surface)
            .rounded(radius)
            .overflow_hidden()
            .when(launcher, |root| {
                root.size_full().border_1().border_color(border)
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(radius)
                    .right(radius)
                    .h(px(1.))
                    .bg(spec),
            )
            // Tab / Shift+Tab cycles scopes at the root level without leaving the search field.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let ks = &event.keystroke;
                if this.level == Level::Root
                    && ks.key.eq_ignore_ascii_case("tab")
                    && !ks.modifiers.control
                    && !ks.modifiers.alt
                    && !ks.modifiers.platform
                {
                    cx.stop_propagation();
                    this.cycle_scope(!ks.modifiers.shift, window, cx);
                }
            }))
            // In the capture phase, before the search field takes the keys
            // for its cursor and the dialog takes Escape.
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.level == Level::Root
                    && let Some(id) = this
                        .selected(cx)
                        .and_then(|r| r.game.as_ref())
                        .map(|g| g.id())
                {
                    cx.stop_propagation();
                    this.set_level(Level::Game(id), window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                if this.level != Level::Root && this.query.is_empty() {
                    cx.stop_propagation();
                    this.set_level(Level::Root, window, cx);
                }
            }))
            .capture_action(
                cx.listener(|this, _: &InputEscape, window, cx| this.escape(window, cx)),
            )
            .capture_action(cx.listener(|this, _: &Cancel, window, cx| this.escape(window, cx)))
            .capture_action(cx.listener(|this, enter: &InputEnter, window, cx| {
                if !enter.shift {
                    return;
                }
                let Some(game) = this.selected(cx).and_then(|r| r.game.clone()) else {
                    return;
                };
                match this.host {
                    // Shift+Enter in Quick Launcher opens the game in Irori.
                    Host::Window => {
                        cx.stop_propagation();
                        crate::quick_launch::close(cx);
                        crate::quick_launch::show_in_main(PaletteTarget::Open(game.id()), cx);
                    }
                    // Shift+Enter in the in-app palette plays/resumes directly.
                    Host::Dialog => {
                        let kind = models(cx).statuses.read(cx).kind(&game.id());
                        let target = play_or_resume_target(&game, kind);
                        cx.stop_propagation();
                        window.close_dialog(cx);
                        run_target(target, window, cx);
                    }
                }
            }))
            .child(rows::top_bar(
                active_scope,
                &self.level,
                on_scope,
                on_back,
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .when(launcher, |el| el.flex_1().min_h_0())
                    .when(!launcher, |el| el.h(body_h))
                    .items_stretch()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .bg(surface)
                            .child(list),
                    )
                    .when(show_preview(launcher, window, cx), |row| {
                        row.child(self.preview.clone())
                    }),
            )
            .child(rows::footer_bar(
                self.host,
                &self.level,
                selected_row.as_ref(),
                total_rows,
                cx,
            ))
    }
}

fn show_preview(launcher: bool, window: &Window, cx: &gpui_kit::App) -> bool {
    if launcher {
        is_wide(window)
    } else {
        crate::palette::desktop::search(cx).preview
            && crate::palette::desktop::geometry(window, cx).0 >= window.rem_size() * 46.
    }
}

fn height(launcher: bool, window: &Window, cx: &gpui_kit::App) -> gpui_kit::Pixels {
    let rem = window.rem_size();
    if launcher {
        (irori_ui::style::visible_size(window).height - rem * 5.).max(rem * 16.)
    } else {
        crate::palette::desktop::body(window, cx)
    }
}
