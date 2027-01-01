//! Bounded, declarative desktop presentation. No paths, scripts or extension permissions.
use super::*;

macro_rules! choices {
    ($name:ident, $default:ident, $($other:ident),+) => {
        #[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum $name {
            #[default]
            $default,
            $($other),+
        }
    }
}

choices!(Tone, Plain, Subtle, Accent, Ink);
choices!(NavLink, Library, Downloads, Stores, Stats, Settings);
choices!(Dock, Start, End, Top, Bottom);
choices!(Deck, Auto, Grid, List);
choices!(Picture, Native, Portrait, Square, Banner);
choices!(Legend, Native, Above, Below, Overlay, Hidden);
choices!(
    Region, Feature, Details, Recent, Favourites, Installed, Space
);
choices!(Spotlight, Off, Top, Left, Right);
choices!(Art, None, Tide, Summit, Dawn, Lines, Dots);
choices!(
    Widget,
    Playtime,
    Developer,
    Publisher,
    Description,
    Store,
    AboutCard,
    PlayHistory,
    Related,
    DetailsPanel,
    First,
    Second,
    Third
);

impl Widget {
    pub fn slot(self) -> Option<usize> {
        match self {
            Self::First => Some(0),
            Self::Second => Some(1),
            Self::Third => Some(2),
            _ => None,
        }
    }
}
impl Style {
    pub(super) fn board_fields(self) -> bool {
        self.region.is_some()
            || self.deck.is_some()
            || self.picture.is_some()
            || self.legend.is_some()
            || self.mirror.is_some()
            || self.search_first.is_some()
    }
    pub fn framed(self) -> bool {
        self.tone.unwrap_or_default() != Tone::Plain
            || self.stroke.unwrap_or_default() > 0
            || self.rounding.is_some()
    }
}
impl Composition {
    pub(super) fn check_surface(&self, id: &str) -> Result<()> {
        if id == "screen.library" {
            let mut ok = true;
            for root in std::iter::once(&self.root).chain(self.components.values().map(|c| &c.root))
            {
                root.visit(&mut |node, _| {
                    ok &= node.kind != Kind::Widget
                        && std::iter::once(node.style)
                            .chain(node.variants.iter().map(|v| v.style))
                            .all(|s| {
                                s.title_links.is_none()
                                    && s.dock.is_none()
                                    && s.spotlight.is_none()
                                    && !s.board_fields()
                            });
                });
            }
            ensure!(ok, "desktop library only");
        }
        Ok(())
    }
}
impl Node {
    pub(super) fn check_desktop(&self, template: Template) -> Result<()> {
        for s in std::iter::once(self.style).chain(self.variants.iter().map(|v| v.style)) {
            ensure!(
                s.title_links.is_none()
                    || (template == Template::Navigation && self.kind == Kind::Links),
                "title links require desktop navigation"
            );
            let game = template == Template::Game;
            let library = template == Template::Library;
            ensure!(
                !library || self.kind != Kind::Widget || self.style.region.is_some(),
                "provide a library region"
            );

            ensure!(
                s.separate.is_none() || game && self.kind == Kind::Information,
                "separate details need game information"
            );
            ensure!(!s.board_fields() || library, "library layout only");
            ensure!(
                s.region.is_none() || self.kind == Kind::Widget,
                "region requires a library widget"
            );
            ensure!(
                (s.deck.is_none() && s.search_first.is_none() && s.mirror.is_none())
                    || self.kind == Kind::Cards,
                "use the collection for this setting"
            );
            ensure!(
                (s.picture.is_none() && s.legend.is_none())
                    || matches!(self.kind, Kind::Widget | Kind::Cards),
                "choose cards or a shelf"
            );
            ensure!(
                !matches!(s.dock, Some(Dock::Top | Dock::Bottom))
                    || template == Template::Navigation,
                "horizontal dock requires navigation"
            );
            ensure!(
                s.widget.is_none() || (game && self.kind == Kind::Widget),
                "data requires a desktop widget"
            );
            ensure!(
                s.art.is_none() || (game && self.kind == Kind::Layer),
                "art requires a game layer"
            );
            ensure!(
                s.dock.is_none()
                    || matches!(
                        (template, self.kind),
                        (Template::Navigation, Kind::Links) | (Template::Library, Kind::Cards)
                    ),
                "invalid dock target"
            );
            ensure!(
                s.spotlight.is_none()
                    || (template == Template::Library && self.kind == Kind::Cards),
                "spotlight requires library cards"
            );
            ensure!(
                s.rounding.is_none_or(|v| v <= 24) && s.stroke.is_none_or(|v| v <= 3),
                "invalid component finish"
            );
            ensure!(
                game || (s.rounding.is_none() && s.stroke.is_none() && s.tone.is_none()),
                "component finishes require a game page"
            );
        }
        Ok(())
    }
}

impl Spotlight {
    /// Keep carousel art from starving the virtual grid on portable screens.
    pub fn fit(self, width: f32, height: f32) -> Self {
        if height < 32. || width < 38. {
            Self::Off
        } else if width < 68. && matches!(self, Self::Left | Self::Right) {
            Self::Top
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests;
