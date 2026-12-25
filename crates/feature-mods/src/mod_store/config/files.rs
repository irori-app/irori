//! File browser shared between the full editor and narrow layout.
use super::*;
use irori_ui::style::{KeyboardFocusable as _, max_h_scroll};
use irori_ui::surface::hover_wash;

pub(super) fn title(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let short = if stem.starts_with("com.") || stem.starts_with("org.") {
        stem.rsplit('.').next().unwrap_or(stem)
    } else {
        stem
    };
    if short.is_empty() {
        name.to_owned()
    } else {
        short.replace('_', " ")
    }
}

impl ModStoreSection {
    pub(super) fn file_picker(
        &self,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let query = self.file_search.read(cx).value().trim().to_lowercase();
        let search = crate::common::capsule_input(
            &self.file_search,
            Some(ui::search_icon(cx)),
            true,
            true,
            window,
            cx,
        );
        let mut last = None;
        let mut list = v_flex().w_full().gap_1().p_2();
        for (index, file) in self.config_files.iter().enumerate() {
            let name = config_file_name(&file.path, &file.label);
            let pretty = title(&name);
            if !query.is_empty()
                && !file.label.to_lowercase().contains(&query)
                && !pretty.to_lowercase().contains(&query)
            {
                continue;
            }
            let package = file.package.as_deref();
            if last != Some(package) {
                last = Some(package);
                list = list.child(
                    muted_xs(
                        package
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("manage.mod_store.picker.folder")),
                        cx,
                    )
                    .truncate()
                    .px_2()
                    .py_1(),
                );
            }
            let selected = self.selected_config.as_ref() == Some(&file.path);
            let (path, label) = (file.path.clone(), file.label.clone());
            let hint = SharedString::from(label.clone());
            list = list.child(
                h_flex()
                    .id(ElementId::Name(format!("cfg-file-{index}").into()))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if selected {
                        c.primary.opacity(0.45)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(selected, |el| el.bg(c.primary.opacity(0.12)))
                    .when(!selected, |el| el.hover(move |s| s.bg(hover)))
                    .tooltip(move |w, cx| crate::common::plain_tooltip(hint.clone(), w, cx))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_config_file(path.clone(), label.clone(), w, cx)
                    }))
                    .child(icon_halo(
                        if package.is_some() {
                            IconName::Layers
                        } else {
                            IconName::FileText
                        },
                        if selected { c.primary } else { c.muted },
                        rems(1.75),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_semibold().text_sm().child(pretty))
                            .child(muted_xs(name, cx).truncate()),
                    )
                    .when(selected, |r| {
                        r.child(Icon::new(IconName::Check).xsmall().text_color(c.primary))
                    }),
            );
        }
        if last.is_none() {
            list = list.child(muted_xs(t("manage.mod_store.picker.empty"), cx));
        }
        surface_box(cx)
            .flex()
            .flex_col()
            .overflow_hidden()
            .flex_shrink_0()
            .when(height > 0., |el| el.w(rems(16.)).max_h_full())
            .when(height == 0., |el| el.w_full())
            .child(
                v_flex()
                    .flex_shrink_0()
                    .p_2()
                    .gap_2()
                    .child(div().text_sm().font_semibold().child(t_args(
                        "manage.mod_store.config.files_heading",
                        &[("count", &self.config_files.len().to_string())],
                    )))
                    .child(search),
            )
            .child(max_h_scroll(
                "mod-cfg-sidebar-list",
                rems(if height > 0. {
                    (height / 18. - 19.).clamp(10., 40.)
                } else {
                    9.
                }),
                list,
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_preserve_version_and_simplify_namespaces() {
        assert_eq!(title("com.github.name.MyPlugin.cfg"), "MyPlugin");
        assert_eq!(title("audio_v2.1.ini"), "audio v2.1");
        assert_eq!(title("BepInEx.cfg"), "BepInEx");
    }
}
