//! Starter compositions are ordinary, editable widget documents.
use super::*;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Template {
    Soft,
    Glass,
    Mini,
    Arcade,
    Cinema,
    Pulse,
    Bento,
    Pocket,
    Gallery,
    Orbit,
}
use Template::*;
const ALL: [(Template, &str); 10] = [
    (Soft, "Soft Console"),
    (Glass, "Aurora"),
    (Mini, "Mono"),
    (Arcade, "Neon"),
    (Cinema, "Panorama"),
    (Pulse, "Pulse"),
    (Bento, "Bento"),
    (Pocket, "Pocket"),
    (Gallery, "Galeria"),
    (Orbit, "Orbit"),
];

impl Template {
    fn layout(self) -> Snapshot {
        use CardFormat as C;
        use Effect as E;
        use Presentation as P;
        use Source::*;
        type Spec = (P, C, E, u8, u8, &'static [(Source, u8, u8)]);
        let (presentation, format, effect, gap, radius, slots): Spec = match self {
            Soft => (
                P::Dashboard,
                C::Square,
                E::Lift,
                3,
                5,
                &[
                    (Resume, 0, 3),
                    (Music, 3, 3),
                    (Selection, 12, 3),
                    (Friends, 15, 3),
                ],
            ),
            Glass => (
                P::Dashboard,
                C::Round,
                E::Glow,
                4,
                6,
                &[(Clock, 0, 2), (Activity, 2, 2), (Music, 4, 2)],
            ),
            Mini => (P::Minimal, C::Square, E::Outline, 1, 1, &[]),
            Arcade => (
                P::Arcade,
                C::Large,
                E::Swing,
                2,
                2,
                &[(Random, 12, 2), (Achievements, 14, 2), (Retro, 16, 2)],
            ),
            Cinema => (
                P::Cinema,
                C::Hero,
                E::Zoom,
                1,
                2,
                &[(Selection, 12, 3), (Resume, 15, 3)],
            ),
            Pulse => (
                P::Dashboard,
                C::Wide,
                E::Glow,
                2,
                4,
                &[
                    (Music, 0, 3),
                    (Playtime, 3, 3),
                    (Downloads, 12, 3),
                    (Activity, 15, 3),
                ],
            ),
            Bento => (
                P::Dashboard,
                C::Square,
                E::Zoom,
                3,
                3,
                &[
                    (Resume, 0, 2),
                    (Random, 4, 2),
                    (Clock, 6, 2),
                    (Latest, 16, 2),
                ],
            ),
            Pocket => (
                P::Minimal,
                C::Wide,
                E::Outline,
                1,
                4,
                &[(Resume, 0, 3), (Clock, 3, 3)],
            ),
            Gallery => (
                P::Cinema,
                C::Portrait,
                E::Lift,
                2,
                1,
                &[(Selection, 12, 3), (Latest, 15, 3)],
            ),
            Orbit => (P::ConsoleGrid, C::Round, E::Swing, 3, 6, &[]),
        };
        let mut p = Panel::default();
        p.desk.shelf = super::Shelf {
            recipe: if slots.is_empty() {
                Recipe::Icons
            } else {
                Recipe::Panel
            },
            format,
            effect,
            gap,
            radius,
            artwork: match format {
                C::Wide | C::Hero => GameImage::Banner,
                C::Portrait => GameImage::Cover,
                _ => GameImage::Square,
            },
            titles: matches!(self, Mini | Pocket | Cinema),
            installed: matches!(self, Pocket | Bento),
            matte: if matches!(self, Soft | Glass | Gallery) {
                2
            } else {
                0
            },
            economy: self == Pocket,
            on_hover: !matches!(self, Mini | Pocket),
            highlights: false,
            ..Default::default()
        };
        p.desk.stage = Some(Box::new(Stage {
            presentation,
            mask: if radius >= 3 {
                Mask::Round
            } else {
                Mask::Native
            },
            shadow: matches!(self, Soft | Glass | Bento),
            gradient: matches!(self, Glass | Soft | Arcade | Cinema),
            ..Default::default()
        }));
        for &(source, cell, span) in slots {
            let mut tile = Tile::new(source);
            tile.span = span;
            tile.layout.cell = Some(cell);
            tile.finish = match self {
                Soft | Bento => Finish::Outline,
                Arcade | Pulse => Finish::Accent,
                _ => Finish::Plain,
            };
            p.tiles.push(tile);
        }
        p.snapshot()
    }
}
#[derive(Default)]
pub struct Templates {
    backup: Option<Snapshot>,
    chosen: Option<Template>,
}
impl Templates {
    pub fn select(&mut self, choice: Option<Template>, p: &mut Panel) {
        if let Some(t) = choice {
            self.backup.get_or_insert_with(|| p.snapshot());
            p.restore(t.layout());
        } else if let Some(s) = self.backup.take() {
            p.restore(s);
        }
        self.chosen = choice;
    }
    pub fn chooser(
        &self,
        send: impl Fn(Option<Template>, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Div {
        let mut bar = row();
        for (choice, name) in ALL {
            bar = bar.child(chip(
                format!("recipe-{choice:?}"),
                name,
                self.chosen == Some(choice),
                Some(choice),
                send.clone(),
                cx,
            ));
        }
        if self.backup.is_some() {
            bar = bar.child(chip("restore-template", "↶", false, None, send, cx));
        }
        bar
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_templates_are_portable_unique_and_reversible() {
        let mut p = Panel::default();
        p.tiles.push(Tile::new(Source::Text));
        p.tiles[0].parts[0].value = "Private".into();
        let start = p.clone();
        let mut state = Templates::default();
        let mut docs = BTreeSet::new();
        for (choice, _) in ALL {
            state.select(Some(choice), &mut p);
            assert!(p.valid());
            let doc = serde_json::to_string(&p).unwrap();
            assert!(!doc.contains("Private"));
            assert_eq!(serde_json::from_str::<Panel>(&doc).unwrap(), p);
            assert!(docs.insert(doc));
        }
        state.select(None, &mut p);
        assert_eq!(p, start);
    }
}
