//! Immediate preview over five fictional games. No user profile access.
use super::*;
use gpui_kit::component::{StyledExt as _, input::Input};

impl Studio {
    fn revise(&mut self, edit: impl FnOnce(&mut Recipe), cx: &mut Context<Self>) {
        self.previous = Some(self.recipe.clone());
        edit(&mut self.recipe);
        self.result = None;
        cx.notify();
    }
    pub(super) fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let r = &self.recipe;
        let mut tabs = h_flex().gap_1().flex_wrap();
        for (layout, label, icon) in [
            (Layout::Panel, "addons.shelf.panel", IconName::Layers),
            (
                Layout::Collection,
                "addons.label.collections",
                IconName::BookOpen,
            ),
            (
                Layout::Badge,
                "addons.scene.block.library.year.badges.eyebrow",
                IconName::Tags,
            ),
        ] {
            let b = Button::new(label)
                .small()
                .icon(icon)
                .label(t(label))
                .disabled(self.busy);
            let b = if r.layout == layout {
                b.primary()
            } else {
                b.outline()
            };
            tabs = tabs.child(
                b.on_click(cx.listener(move |s, _, _, cx| s.revise(|r| r.layout = layout, cx))),
            );
        }
        let mut form = v_flex()
            .flex_1()
            .min_w(rems(13.))
            .gap_2()
            .child(Input::new(&self.name).disabled(self.busy));
        if r.layout != Layout::Badge {
            let mut toggles = h_flex().gap_1().flex_wrap();
            for (i, (value, key)) in [
                (r.installed, "addons.label.installed"),
                (r.unplayed, "library.group.playtime.never"),
                (r.alphabetical, "library.sort.title"),
                (r.public, "settings.addons.workshop.public"),
            ]
            .into_iter()
            .enumerate()
            {
                let b = Button::new(key)
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .disabled(self.busy)
                    .label(format!("{}{}", if i == 2 { "A–Z · " } else { "" }, t(key)));
                let b = if value {
                    b.outline().icon(IconName::Check)
                } else {
                    b.ghost()
                };
                toggles = toggles.child(b.on_click(cx.listener(move |s, _, _, cx| {
                    s.revise(
                        |r| match i {
                            0 => r.installed = !value,
                            1 => r.unplayed = !value,
                            2 => r.alphabetical = !value,
                            _ => r.public = !value,
                        },
                        cx,
                    )
                })));
            }
            form = form.child(toggles).child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .child(t("settings.addons.perm.library_read")),
            );
        }
        form = form.child(
            Button::new("undo-recipe")
                .small()
                .ghost()
                .label(t("ui.diagnostics.undo"))
                .disabled(self.previous.is_none() || self.busy)
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(mut last) = s.previous.take() {
                        last.title = s.recipe.title.clone();
                        s.recipe = last;
                        s.result = None;
                        cx.notify();
                    }
                })),
        );
        v_flex()
            .gap_2()
            .child(tabs)
            .child(
                h_flex()
                    .items_start()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .child(form)
                    .child(self.preview(cx)),
            )
            .into_any_element()
    }
    fn preview(&self, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let r = &self.recipe;
        let label = if r.title.trim().is_empty() {
            t("settings.addons.workshop.first")
        } else {
            r.title.clone().into()
        };
        let mut panel = v_flex()
            .flex_1()
            .min_w(rems(12.))
            .p_2()
            .rounded_lg()
            .bg(c.secondary)
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("addons.label.preview")),
            );
        let names = r.preview();
        if r.layout == Layout::Badge {
            panel = panel
                .child(div().text_lg().child("Aurora"))
                .child(Pill::neutral(label));
        } else {
            panel = panel.child(div().font_semibold().truncate().child(format!(
                "{} · {}",
                label,
                names.len()
            )));
            if r.layout == Layout::Panel {
                let mut covers = h_flex().w_full().gap_1();
                for title in names.into_iter().take(3) {
                    covers = covers.child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .rounded_lg()
                            .bg(c.muted_bg)
                            .p_1()
                            .gap_1()
                            .items_center()
                            .child(irori_ui::surface::icon_halo(
                                IconName::Sparkles,
                                c.primary,
                                rems(2.),
                                cx,
                            ))
                            .child(div().text_xs().truncate().child(title)),
                    );
                }
                panel = panel.child(covers);
            } else {
                panel = panel.child(div().text_sm().whitespace_normal().child(names.join(" · ")));
            }
        }
        panel.into_any_element()
    }
}
