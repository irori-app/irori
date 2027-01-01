//! Compact desktop-only properties. Each change touches only one sparse field.
use super::*;
use crate::host::pack_theme::studio_art::widget_title;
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
    pub(super) fn navigation_rows(&self, rows: &mut Vec<Row>) {
        let links = self.displayed.title_links.unwrap_or_default();
        for top in [true, false] {
            let mut row = Vec::new();
            for link in navigation::items(links, top) {
                let next = navigation::cycle(links, link);
                let title_links =
                    (self.variant.is_some() || next != Default::default()).then_some(next);
                let mut button = self.set(
                    t(navigation::destination(link).0),
                    Style {
                        title_links,
                        ..self.style
                    },
                );
                button.navigation = Some(navigation::Control {
                    top,
                    link: Some(link),
                    links,
                });
                row.push(button);
            }
            if row.is_empty() {
                let mut empty =
                    OptionButton::new(t("shell.nav.drop_to_pin"), Action::ReadOnly, false);
                empty.navigation = Some(navigation::Control {
                    top,
                    link: None,
                    links,
                });
                row.push(empty);
            }
            rows.push(Section::Options.row(row));
        }
    }
    pub(super) fn finishes(&self, rows: &mut Vec<Row>, kind: Kind) {
        match (self.surface.id, kind) {
            ("desktop.navigation", Kind::Links) => select!(
                self,
                rows,
                dock,
                t("settings.pair.sidebar"),
                [
                    (Dock::Start, "←"),
                    (Dock::End, "→"),
                    (Dock::Top, "↑"),
                    (Dock::Bottom, "↓")
                ]
            ),
            ("desktop.library", Kind::Widget) => {
                select!(
                    self,
                    rows,
                    region,
                    t("addons.studio.widget"),
                    regions::REGIONS
                        .map(|r| (r, crate::host::pack_theme::studio_art::region_title(r)))
                );
                if self.displayed.region.unwrap_or_default() != scenes::Region::Space {
                    self.card_settings(rows, kind);
                }
            }
            ("desktop.library", Kind::Cards) => {
                use scenes::Deck;
                select!(
                    self,
                    rows,
                    deck,
                    t("library.look.tab.layout"),
                    [
                        (Deck::Auto, t("addons.scene.origin.auto")),
                        (Deck::Grid, t("library.toolbar.grid")),
                        (Deck::List, t("library.toolbar.list"))
                    ]
                );
                if self.board() {
                    self.card_settings(rows, kind);
                    select!(
                        self,
                        rows,
                        search_first,
                        t("library.fields.search"),
                        [(true, "←"), (false, "→")]
                    );
                }
                select!(
                    self,
                    rows,
                    dock,
                    label(Kind::Filters),
                    [(Dock::Start, "↑"), (Dock::End, "↓")]
                );
                if self.board() {
                    return;
                }
                select!(
                    self,
                    rows,
                    spotlight,
                    t("ui.studio.spotlight"),
                    [
                        (Spotlight::Off, "×"),
                        (Spotlight::Top, "↑"),
                        (Spotlight::Left, "←"),
                        (Spotlight::Right, "→")
                    ]
                );
            }
            ("desktop.game", _) => {
                if kind == Kind::Information {
                    select!(
                        self,
                        rows,
                        separate,
                        t("addons.studio.tabs"),
                        [(false, "↑"), (true, "↓")]
                    );
                }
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
                            AboutCard,
                            DetailsPanel,
                            PlayHistory,
                            Related,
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

impl Inspector<'_> {
    fn card_settings(&self, rows: &mut Vec<Row>, kind: Kind) {
        use scenes::{Legend, Picture};
        select!(
            self,
            rows,
            picture,
            t("library.look.shape"),
            [
                (Picture::Native, t("addons.scene.origin.auto")),
                (Picture::Portrait, label(Kind::Cover)),
                (Picture::Square, t("library.edit.slot.square")),
                (Picture::Banner, label(Kind::Banner))
            ]
        );
        if kind == Kind::Cards || self.displayed.region.is_some_and(|r| r.shelf()) {
            select!(
                self,
                rows,
                legend,
                label(Kind::Title),
                [
                    (Legend::Native, t("addons.scene.origin.auto")),
                    (Legend::Above, "↑".into()),
                    (Legend::Below, "↓".into()),
                    (Legend::Overlay, t("addons.studio.overlay")),
                    (Legend::Hidden, "×".into())
                ]
            );
        }
        if kind == Kind::Cards {
            select!(
                self,
                rows,
                mirror,
                label(Kind::Badges),
                [(false, "←"), (true, "→")]
            );
        }
    }
}
