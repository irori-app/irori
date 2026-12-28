use super::*;
use irori_ui::components::{
    ColorWheel, ColorWheelPick, ColorWheelReset, ColorWheelTarget, standard_color_wheel_labels,
};

pub(crate) const COLORS: [&str; 12] = [
    "#FF7847", "#E44C64", "#DC76C6", "#AB83FF", "#788EFF", "#46B7F0", "#4DDACB", "#87CA65",
    "#FFCC5B", "#FFFFFF", "#939AA3", "#171822",
];

impl Editor {
    pub(super) fn color(&self, ix: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.subject.schema.fields.get(ix) else {
            return;
        };
        let Control::Color { default } = &field.control else {
            return;
        };
        let label = SharedString::from(field.label.resolve(&language()).to_owned());
        let value = self.draft.get(field);
        let Some(hex) = value.as_str().and_then(|s| s.strip_prefix('#')) else {
            return;
        };
        let fallback = default.trim_start_matches('#');
        let weak = cx.weak_entity();
        let wheel = cx.new(|cx| {
            ColorWheel::new(
                ColorWheelTarget {
                    hex,
                    fallback_hex: fallback,
                    reset: ColorWheelReset::DefaultHex(fallback.into()),
                    pair_hex: None,
                },
                standard_color_wheel_labels(label.clone(), t("settings.addons.action.reset")),
                vec![],
                irori_ui::components::color_wheel::wheel_image(),
                move |pick, released, w, cx| {
                    if released
                        && let ColorWheelPick::Hex(color) = pick
                        && let Some(view) = weak.upgrade()
                    {
                        view.update(cx, |ed, cx| {
                            ed.set(ix, Some(Value::String(format!("#{color}"))), w, cx)
                        });
                    }
                },
                w,
                cx,
            )
            .compact()
        });
        open_modal_shell(
            ModalShellSpec {
                scroll: Some(("author-wheel".into(), 26.)),
                ..ModalShellSpec::new(label, 21.)
            },
            Rc::new(move |_, _| wheel.clone().into_any_element()),
            Some(Rc::new(|_, cx| {
                modal_footer(
                    None,
                    vec![
                        CapsuleBtn::primary("author-done", t("settings.addons.action.close"))
                            .on_press(|_, w, cx| w.close_dialog(cx))
                            .into_any_element(),
                    ],
                    cx,
                )
            })),
            w,
            cx,
        );
    }
}
