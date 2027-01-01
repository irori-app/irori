//! Artwork editor with per-slot previews.
use super::*;
use crate::dialogs::steamgrid::ArtKindExt as _;
const FORMATS: [(ArtKind, ArtUrlTarget, &str, IconName); 3] = [
    (
        ArtKind::Cover,
        ArtUrlTarget::Cover,
        "library.sideload.preview.cover",
        IconName::Image,
    ),
    (
        ArtKind::Background,
        ArtUrlTarget::Background,
        "library.sideload.preview.background",
        IconName::Image,
    ),
    (
        ArtKind::Icon,
        ArtUrlTarget::Icon,
        "library.sideload.preview.icon",
        IconName::Star,
    ),
];
impl SideloadDialog {
    pub(in crate::dialogs::sideload) fn render_art_studio(
        &self,
        picker: Entity<ArtPicker>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let compact = irori_ui::style::visible_size(window).width < window.rem_size() * 46.;
        let kind = picker.read(cx).kind();
        let formats = FORMATS;
        let mut rail = if compact {
            h_flex().flex_wrap().w_full()
        } else {
            v_flex()
                .w(rems(12.))
                .flex_shrink_0()
                .pr_3()
                .border_r_1()
                .border_color(c.hairline)
        };
        rail = rail.gap_2();
        for (index, (tab, _, key, symbol)) in formats.iter().copied().enumerate() {
            let url = text(&self.draft_images[index], cx);
            let img = (!url.is_empty())
                .then(|| self.preview_image(&url, physical_width(rems(4.), window), index == 2, cx))
                .flatten();
            let active = !self.media_expanded && tab == kind;
            let thumb = div()
                .size(rems(2.1))
                .rounded_md()
                .overflow_hidden()
                .bg(c.bg)
                .flex()
                .items_center()
                .justify_center()
                .child(if let Some(img) = img {
                    img.size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                } else {
                    Icon::new(symbol).small().into_any_element()
                });
            rail = rail.child(
                h_flex()
                    .id(key)
                    .gap_2()
                    .p_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .bg(if active {
                        c.primary.opacity(0.1)
                    } else {
                        c.secondary
                    })
                    .border_color(if active {
                        c.primary.opacity(0.6)
                    } else {
                        c.hairline
                    })
                    .hover(move |v| v.border_color(c.primary))
                    .child(thumb)
                    .child(div().min_w_0().text_xs().truncate().child(t(key)))
                    .when(!url.is_empty(), |v| {
                        v.child(Icon::new(IconName::Check).xsmall().text_color(c.primary))
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.media_expanded = false;
                        if let Some(p) = &this.picker
                            && p.read(cx).kind() != tab
                        {
                            let (q, src) = p.read(cx).search_context(cx);
                            this.find_art_with_source(tab, Some(&q), Some(src), w, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        rail = rail.child(
            h_flex()
                .id("studio-media")
                .gap_2()
                .p_2()
                .rounded_lg()
                .cursor_pointer()
                .border_1()
                .bg(if self.media_expanded {
                    c.primary.opacity(0.1)
                } else {
                    c.secondary
                })
                .border_color(if self.media_expanded {
                    c.primary.opacity(0.6)
                } else {
                    c.hairline
                })
                .hover(move |v| v.border_color(c.primary))
                .child(
                    div()
                        .size(rems(2.1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Music).small()),
                )
                .child(div().text_xs().child(t("library.sideload.av")))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.media_expanded = true;
                    cx.notify();
                })),
        );
        let mut body = v_flex()
            .min_w_0()
            .gap_2()
            .when(!compact, |v| v.flex_1())
            .when(compact, |v| v.w_full());
        if self.media_expanded {
            body = body.child(self.render_ambient_media_section(cx));
        } else {
            let i = formats.iter().position(|v| v.0 == kind).unwrap_or(0);
            let target = formats[i].1;
            let input = &self.draft_images[i];
            let open = self.s.art_url_editor == Some(target);
            let file: fn(&Self) -> &Entity<InputState> = match i {
                0 => |d| &d.draft_images[0],
                1 => |d| &d.draft_images[1],
                _ => |d| &d.draft_images[2],
            };
            let bar = h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("studio-file")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::File)
                        .label(t("library.media.file"))
                        .on_click(cx.listener(move |d, _, w, cx| d.browse(file, false, w, cx))),
                )
                .child(
                    Button::new("studio-url")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Link)
                        .label("URL")
                        .on_click(cx.listener(move |d, _, w, cx| {
                            d.s.art_url_editor = (!open).then_some(target);
                            if !open {
                                d.draft_images[i].focus_handle(cx).focus(w, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("studio-remove")
                        .small()
                        .ghost()
                        .icon(IconName::Trash)
                        .label(t("library.sideload.remove_art"))
                        .disabled(text(input, cx).is_empty())
                        .on_click(cx.listener(move |d, _, w, cx| {
                            set_input(&d.draft_images[i], String::new(), w, cx);
                            d.s.art_url_editor = None;
                            cx.notify();
                        })),
                );
            body = body
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(div().font_semibold().text_sm().child(kind.title()))
                        .when(kind == ArtKind::Cover, |row| {
                            row.child(irori_ui::tooltip::info_tip(
                                "sideload-cover-formats",
                                t("library.edit.cover_hint"),
                                cx,
                            ))
                        }),
                )
                .child(picker)
                .child(bar)
                .when(open, |v| v.child(Input::new(input).small()));
        }
        (if compact {
            v_flex()
        } else {
            h_flex().items_start()
        })
        .gap_4()
        .w_full()
        .child(rail)
        .child(body)
        .into_any_element()
    }
}
