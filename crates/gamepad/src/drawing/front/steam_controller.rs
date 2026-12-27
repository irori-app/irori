use super::super::Colours;
use std::fmt::{Arguments, Write as _};
fn emit(out: &mut String, args: Arguments<'_>) {
    if let Err(err) = out.write_fmt(args) {
        tracing::debug!("writing Steam Controller SVG fragment: {err}");
    }
}

/// Render the distinctive Valve Steam Controller swept shell, glossy center
/// bridge, and subtle rear-grip paddle callout wings.
pub(super) fn write_body_shell(out: &mut String, colours: &Colours) {
    let body = colours.body.as_str();
    let outline = colours.outline.as_str();
    let part = colours.part.as_str();

    // Swept forward-angled Steam Controller silhouette with wide upper touchpad wings.
    let shell = "M342 102C412 108 588 108 658 102C758 94 844 126 882 212C918 294 920 434 892 536C876 592 832 620 784 610C736 600 714 554 686 494C664 448 628 434 574 434L426 434C372 434 336 448 314 494C286 554 264 600 216 610C168 620 124 592 108 536C80 434 82 294 118 212C156 126 242 94 342 102Z";

    // Subtle rear-grip paddle silhouettes peeking along the inner lower curves.
    emit(
        out,
        format_args!(
            r##"<path d="M276 474C254 514 236 554 246 574C258 594 282 582 308 534L322 496Z" fill="{part}" stroke="{outline}" stroke-width="2.4" opacity="0.72"/><path d="M724 474C746 514 764 554 754 574C742 594 718 582 692 534L678 496Z" fill="{part}" stroke="{outline}" stroke-width="2.4" opacity="0.72"/>"##
        ),
    );

    // Layered grounded shadow.
    emit(
        out,
        format_args!(
            r##"<path d="{shell}" transform="translate(0 24)" fill="#000000" opacity="0.11"/><path d="{shell}" transform="translate(0 13)" fill="#000000" opacity="0.19"/><path d="{shell}" transform="translate(0 5)" fill="#000000" opacity="0.15"/>"##
        ),
    );

    // Primary shell + sheen.
    emit(
        out,
        format_args!(
            r##"<path d="{shell}" fill="{body}" stroke="url(#edge)" stroke-width="4"/><path d="{shell}" fill="url(#carbon)"/>"##
        ),
    );

    // Signature Steam Controller glossy center bridge panel.
    emit(
        out,
        format_args!(
            r##"<path d="M372 114H628C652 170 652 274 624 334H376C348 274 348 170 372 114Z" fill="#ffffff" opacity="0.045" stroke="{outline}" stroke-opacity="0.32" stroke-width="2"/>"##
        ),
    );

    // Sculpted lower handle shading.
    let left_grip = "M138 352C116 422 110 492 122 538C136 584 174 604 214 596C252 588 274 550 302 492C264 434 202 386 138 352Z";
    let right_grip = "M862 352C884 422 890 492 878 538C864 584 826 604 786 596C748 588 726 550 698 492C736 434 798 386 862 352Z";
    for grip in [left_grip, right_grip] {
        emit(
            out,
            format_args!(r##"<path d="{grip}" fill="url(#grip)"/>"##),
        );
    }
}
