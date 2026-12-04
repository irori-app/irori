//! Render implementation for the command palette.

use super::*;

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let host = self.host;
        let on_query = {
            let weak = weak.clone();
            move |query: &str, _: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |v, cx| v.set_query(query, cx));
            }
        };
        let on_select = {
            let weak = weak.clone();
            move |ix: IndexPath, _: &mut Window, cx: &mut App| {
                let Some(view) = weak.upgrade() else { return };
                let (row, preview) = {
                    let v = view.read(cx);
                    (v.row_at(ix).cloned(), v.preview.clone())
                };
                preview.update(cx, |p, cx| p.show(row, cx));
            }
        };
        let on_confirm = move |ix: IndexPath, window: &mut Window, cx: &mut App| {
            let Some(view) = weak.upgrade() else { return };
            let row = view.read(cx).row_at(ix).cloned();
            if let Some(row) = row {
                Self::confirm(&view, host, row, window, cx);
            }
        };
        let placeholder = match &self.level {
            Level::Root => t("shell.search.placeholder"),
            Level::Game(id) => {
                let title = irori_ui::backend(cx)
                    .game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_default();
                t_args("shell.palette.actions_placeholder", &[("title", &title)])
            }
            Level::Random => t("shell.palette.random_placeholder"),
            Level::Picked(_, id) => {
                let title = irori_ui::backend(cx)
                    .game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_default();
                t_args("shell.palette.picked_placeholder", &[("title", &title)])
            }
        };
        let mut list = Command::new(&self.state)
            .bordered(false)
            .rounded(cx.theme().radius_lg)
            .placeholder(placeholder)
            .max_h(px(440.))
            .filterable(false)
            .on_query(on_query)
            .on_select(on_select)
            .on_confirm(on_confirm);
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
        let launcher = self.host == Host::Window;
        let theme = cx.theme();
        let radius = theme.radius_lg;
        let (surface, border, spec) = (
            theme.popover,
            irori_ui::surface::hairline_strong(cx),
            irori_ui::surface::specular_color(cx),
        );
        h_flex()
            .relative()
            .image_cache(self.images.clone())
            .w_full()
            .items_stretch()
            .when(launcher, |root| {
                root.size_full()
                    .items_start()
                    .bg(surface)
                    .border_1()
                    .border_color(border)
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
                    this.enter_game(id, window, cx);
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
                    // Shift+Enter in the in-app palette plays/resumes directly
                    // (or opens the game page when Viewer mode is active).
                    Host::Dialog => {
                        let target = if irori_ui::models::viewer_mode(cx) {
                            PaletteTarget::Open(game.id())
                        } else {
                            let kind = models(cx).statuses.read(cx).kind(&game.id());
                            play_or_resume_target(&game, kind)
                        };
                        cx.stop_propagation();
                        window.close_dialog(cx);
                        run_target(target, window, cx);
                    }
                }
            }))
            .child(div().flex_1().min_w_0().child(list))
            .when(is_wide(window), |row| row.child(self.preview.clone()))
    }
}
