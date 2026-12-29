use super::*;

pub(in crate::stats) fn kpi_strip(
    items: &[(IconName, Hsla, SharedString, SharedString)],
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let (th, c) = (cx.theme(), UiColors::of(cx));
    let night = irori_ui::theme::is_irori_night(cx);
    let mono = th.mono_font_family.clone();
    wrap_row(0.5)
        .children(items.iter().map(|(icon, col, label, value)| {
            v_flex()
                .min_w(rems(6.2))
                .gap_0p5()
                .px_3()
                .py_2()
                .rounded(th.radius)
                .bg(c.bg.opacity(0.74))
                .when(night, |d| {
                    d.bg(irori_ui::surface::night_wash(c.secondary, *col, 0.041))
                        .gap_1()
                })
                .border_1()
                .border_color(c.hairline)
                .child(
                    row_mid(0.25)
                        .text_xs()
                        .text_color(c.muted)
                        .child(Icon::new(*icon).xsmall().text_color(*col))
                        .child(trunc(label.clone())),
                )
                .child(
                    trunc(value.clone())
                        .text_base()
                        .font_bold()
                        .font_family(mono.clone()),
                )
        }))
        .children(trailing)
        .into_any_element()
}
