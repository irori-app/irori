use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, rems,
};

/// Title row of a page with optional description and trailing actions.
#[derive(IntoElement)]
pub struct PageHeader {
    title: SharedString,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
}

impl PageHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            actions: Vec::new(),
        }
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_actions = !self.actions.is_empty();
        let align_center = self.description.is_none();
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .when(align_center, |row| row.items_center())
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .gap_1()
                    .max_w_full()
                    .when_else(has_actions, |col| col.min_w(rems(12.)), |col| col.min_w_0())
                    .child(
                        div()
                            .debug_selector(|| "page-header-title".into())
                            .map(|d| crate::surface::section_rule(d, cx))
                            .text_2xl()
                            .font_bold()
                            .child(self.title),
                    )
                    .when_some(self.description, |this, d| {
                        this.child(
                            div()
                                .text_sm()
                                .max_w(rems(48.))
                                .text_color(cx.theme().muted_foreground)
                                .child(d),
                        )
                    }),
            )
            .when(has_actions, |this| {
                this.child(
                    h_flex()
                        .debug_selector(|| "page-header-actions".into())
                        .flex_wrap()
                        .max_w_full()
                        .gap_2()
                        .flex_shrink_0()
                        .children(self.actions),
                )
            })
    }
}

/// Heading of a section within a page.
#[derive(IntoElement)]
pub struct SectionTitle {
    title: SharedString,
    trailing: Option<AnyElement>,
}

impl SectionTitle {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            trailing: None,
        }
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
}

impl RenderOnce for SectionTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .w_full()
            .justify_between()
            .child(crate::style::caption(self.title, cx))
            .when_some(self.trailing, |this, t| this.child(t))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::{Sizable as _, h_flex};
    use gpui_kit::{
        AppContext as _, Bounds, Context, Render, TestAppContext, VisualTestContext, WindowBounds,
        WindowOptions, px, size,
    };

    use super::*;
    use crate::components::CAPSULE_RADIUS;

    struct NarrowHeaderHarness;

    impl Render for NarrowHeaderHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let actions = h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new("test-install-folder")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label("Instalar pasta"),
                )
                .child(
                    Button::new("test-install-archive")
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label("Instalar arquivo"),
                );
            // Mirrors the Complementos content column inside a 960x600 window
            // alongside the collapsed main rail + 0.36 Settings sidebar.
            div()
                .debug_selector(|| "narrow-header-pane".into())
                .w(px(510.))
                .px_5()
                .pt_4()
                .child(PageHeader::new("Complementos").action(actions))
        }
    }

    #[gpui_kit::test]
    fn page_header_wraps_actions_instead_of_splitting_title_vertically_at_960x600_22px(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| NarrowHeaderHarness))
                .expect("open 960x600 header window")
        });

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(22.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let pane = vcx
            .debug_bounds("narrow-header-pane")
            .expect("narrow-header-pane rendered");
        let title = vcx
            .debug_bounds("page-header-title")
            .expect("page-header-title rendered");
        let actions = vcx
            .debug_bounds("page-header-actions")
            .expect("page-header-actions rendered");

        // A single-line 2xl heading at 22px rem is ~36-46px tall; letter-by-letter
        // wrapping produced 8 lines (>280px).
        assert!(
            title.size.height < px(75.),
            "Complementos title wrapped vertically across multiple lines: {title:?}"
        );
        assert!(
            title.size.width >= px(22. * 12. - 1.),
            "title column must stay wide enough for a single-line heading: {title:?}"
        );
        assert!(
            actions.top() >= title.bottom(),
            "actions {actions:?} should wrap below title {title:?} when space is tight"
        );
        assert!(
            actions.right() <= pane.right() + px(1.),
            "actions {actions:?} must stay inside pane {pane:?}"
        );
    }
}
