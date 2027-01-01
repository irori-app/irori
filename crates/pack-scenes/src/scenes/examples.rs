//! Starting compositions are ordinary editable projects, with no runtime
//! branching on template names or bundled demonstration assets.
use super::motion::{Effect, Event, Motion, Rule};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Blank,
    Cinema,
    Compact,
    Showcase,
}

impl Node {
    pub fn group(id: &str, kind: Kind, children: Vec<Self>) -> Self {
        Self {
            children,
            ..Self::new(id, kind)
        }
    }

    pub fn narrow(&mut self, style: Style) {
        self.variants.push(Variant {
            name: "portable".into(),
            when: Conditions {
                below_rem: Some(75),
                ..Default::default()
            },
            style,
        });
    }
}

impl Composition {
    pub fn new(root: Node) -> Self {
        Self {
            version: 1,
            root,
            components: BTreeMap::new(),
        }
    }
}

pub fn block(kind: Kind) -> Node {
    let mut node = Node::new(kind.id(), kind);
    match kind {
        Kind::Media => node.when.media = Some(true),
        Kind::Achievements => node.when.achievements = Some(true),
        Kind::Extensions => node.when.provider = Some(true),
        _ => {}
    }
    node
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Row => "row",
            Self::Column => "column",
            Self::Grid => "grid",
            Self::Stack => "stack",
            Self::Layer => "layer",
            Self::Instance => "instance",
            Self::Banner => "banner",
            Self::Cover => "cover",
            Self::Title => "title",
            Self::Logo => "logo",
            Self::Actions => "actions",
            Self::Information => "information",
            Self::Media => "media",
            Self::Achievements => "achievements",
            Self::Widget => "widget",
            Self::Extensions => "extensions",
            Self::Hero => "hero",
            Self::ContinuePlaying => "continue-playing",
            Self::Installed => "installed",
            Self::Collections => "collections",
            Self::Cards => "cards",
            Self::Filters => "filters",
            Self::Badges => "badges",
            Self::Links => "links",
            Self::Shortcuts => "shortcuts",
            Self::Groups => "groups",
            Self::Rows => "rows",
            Self::Notice => "notice",
            Self::Artwork => "artwork",
        }
    }
}

impl Preset {
    pub fn scene(self, template: Template) -> Scene {
        let (root, rules) = if self == Self::Blank {
            (
                Node::group(
                    "root",
                    Kind::Column,
                    template.essential().iter().copied().map(block).collect(),
                ),
                Vec::new(),
            )
        } else if template == Template::Game {
            self.game()
        } else {
            let mut root = Node::group(
                "root",
                Kind::Column,
                template.blocks().iter().copied().map(block).collect(),
            );
            root.style.gap = Some(if self == Self::Compact { 0.25 } else { 1. });
            if template == Template::Dashboard && self == Self::Showcase {
                root.children.reverse();
            }
            let event = template.events().first().copied().unwrap_or(Event::Page);
            (
                root,
                vec![Rule::preset(event, "surface", self == Self::Showcase)],
            )
        };
        Scene {
            widgets: None,
            cards: None,
            options: Options {
                intensity: Some(100),
                ..Default::default()
            },
            composition: Some(Composition::new(root)),
            composition_v2: None,
            motion: (!rules.is_empty()).then_some(Motion { version: 1, rules }),
        }
    }

    fn game(self) -> (Node, Vec<Rule>) {
        use Kind::*;
        let mut cover = block(Cover);
        cover.style.width_percent = Some(25);
        cover.style.aspect = Some(2. / 3.);
        cover.style.max_width = Some(16.);
        cover.narrow(Style {
            max_width: Some(7.),
            ..Default::default()
        });
        let mut banner = block(Banner);
        banner.style.height = Some(21.);
        banner.narrow(Style {
            height: Some(10.),
            ..Default::default()
        });
        let title = block(Title);
        let actions = block(Actions);
        let info = block(Information);
        let media = block(Media);
        let achievements = block(Achievements);
        let ext = block(Extensions);
        let (mut root, rule) = match self {
            Self::Compact => {
                cover.style.width_percent = Some(100);
                let mut rail = Node::group("rail", Column, vec![cover, actions]);
                rail.style.width_percent = Some(30);
                rail.narrow(Style {
                    width_percent: Some(100),
                    ..Default::default()
                });
                let details = Node::group(
                    "details",
                    Column,
                    vec![title, info, media, achievements, ext],
                );
                let mut root = Node::group("root", Row, vec![rail, details]);
                root.style.stack_below_rem = Some(75);
                (root, Rule::preset(Event::Select, "cover", false))
            }
            Self::Showcase => {
                let mut heading = Node::group(
                    "heading",
                    Row,
                    vec![
                        cover,
                        Node::group("summary", Column, vec![title, actions, info]),
                    ],
                );
                heading.style.gap = Some(1.);
                let mut body = Node::group("spotlight", Grid, vec![achievements, media]);
                body.style.columns = Some(2);
                body.style.stack_below_rem = Some(75);
                let mut rule = Rule::preset(Event::Page, "surface", false);
                rule.effect = Effect::Sequence;
                rule.stagger_ms = 12;
                (Node::group("root", Column, vec![heading, body, ext]), rule)
            }
            Self::Blank | Self::Cinema => {
                let foreground = Node::group(
                    "heading",
                    Row,
                    vec![cover, Node::group("identity", Column, vec![title, actions])],
                );
                let stage = Node::group("stage", Stack, vec![banner, foreground]);
                let mut body = Node::group("details", Row, vec![info, media]);
                body.style.stack_below_rem = Some(75);
                (
                    Node::group("root", Column, vec![stage, body, achievements, ext]),
                    Rule::preset(Event::Switch, "banner", true),
                )
            }
        };
        root.style.gap = Some(if self == Self::Compact { 0.5 } else { 1. });
        (root, vec![rule])
    }
}
