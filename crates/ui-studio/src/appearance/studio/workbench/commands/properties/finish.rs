//! Compact desktop-only properties. Each change touches only one sparse field.
use super::*;
use irori_ui::pack_theme::studio_art::widget_title;
use scenes::{Art, Dock, Spotlight, Tone, Widget};

macro_rules! select {
    ($i:expr,$rows:expr,$field:ident,$title:expr,$choices:expr) => {{
        let mut row = vec![$i.value(
            $title.to_string(),
            Style {
                $field: None,
                ..$i.style
            },
            |s| s.$field.is_some(),
        )];
        for (v, label) in $choices {
            let mut b = $i.set(
                label,
                Style {
                    $field: Some(v),
                    ..$i.style
                },
            );
            b.active = $i.displayed.$field.unwrap_or_default() == v;
            row.push(b);
        }
        $rows.push(Section::Finish.row(row));
    }};
}
impl Inspector<'_> {
    pub(super) fn finishes(&self, rows: &mut Vec<Row>, kind: Kind) {
        match (self.surface.id, kind) {
            ("desktop.navigation", Kind::Links) => select!(
                self,
                rows,
                dock,
                t("settings.pair.sidebar"),
                [(Dock::Start, "←"), (Dock::End, "→")]
            ),
            ("desktop.library", Kind::Cards) => {
                select!(
                    self,
                    rows,
                    dock,
                    label(Kind::Filters),
                    [(Dock::Start, "↑"), (Dock::End, "↓")]
                );
                select!(
                    self,
                    rows,
                    spotlight,
                    t("addons.studio.spotlight"),
                    [
                        (Spotlight::Off, "×"),
                        (Spotlight::Top, "↑"),
                        (Spotlight::Left, "←"),
                        (Spotlight::Right, "→")
                    ]
                );
            }
            ("desktop.game", _) => {
                if kind == Kind::Widget {
                    use Widget::*;
                    select!(
                        self,
                        rows,
                        widget,
                        label(kind),
                        [
                            Playtime,
                            Developer,
                            Publisher,
                            Description,
                            Store,
                            First,
                            Second,
                            Third
                        ]
                        .map(|w| (w, widget_title(w)))
                    );
                }
                if kind == Kind::Layer {
                    select!(
                        self,
                        rows,
                        art,
                        label(Kind::Artwork),
                        [
                            (Art::None, t("addons.scene.layer")),
                            (Art::Tide, "Tide".into()),
                            (Art::Summit, "Summit".into()),
                            (Art::Dawn, "Dawn".into()),
                            (Art::Lines, "▎▎▎".into()),
                            (Art::Dots, "● ● ●".into())
                        ]
                    );
                }
                select!(
                    self,
                    rows,
                    tone,
                    t("settings.art.background"),
                    [
                        (Tone::Plain, t("settings.addons.slots.default_option")),
                        (Tone::Subtle, t("addons.studio.subtle")),
                        (Tone::Accent, t("bigpicture.editor.accent")),
                        (Tone::Ink, t("addons.studio.ink"))
                    ]
                );
                let mut controls = Vec::new();
                prop!(
                    self,
                    controls,
                    "settings.addons.layout.radius",
                    rounding,
                    0,
                    2.,
                    0.,
                    24.,
                    " px"
                );
                prop!(
                    self,
                    controls,
                    "settings.addons.layout.border",
                    stroke,
                    0,
                    1.,
                    0.,
                    3.,
                    " px"
                );
                Section::Finish.mark(&mut controls);
                rows.extend(controls);
            }
            _ => {}
        }
    }
}
