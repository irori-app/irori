//! Two functional layouts derived from Aurora. The themes do not override
//! system accessibility settings and never request a custom runtime.
use super::*;
use irori_packs::scenes::Node;
use irori_settings_schema::settings::Density;

pub(super) fn tune(design: &mut Design, portable: bool) {
    let d = &mut design.draft.desktop;
    let screen = &mut design.draft.screen;
    d.opacity = 1.;
    d.lift = 0.;
    screen.focus.style = Some("ring".into());
    screen.focus.scale = Some(1.);
    for seed in [&mut d.seed, &mut screen.seed] {
        seed.background = if portable { "#0B141A" } else { "#000000" }.into();
        seed.surface = if portable { "#172A30" } else { "#151515" }.into();
        seed.foreground = "#FFFFFF".into();
        seed.highlight = Some(seed.accent.clone());
    }
    if portable {
        d.border = 1.5;
        d.radius = 6.;
        d.sidebar = "compact".into();
        d.density = Density::Comfortable;
        screen.layout = "compact".into();
        screen.covers.shape = Some("landscape".into());
        screen.covers.size = Some("medium".into());
        screen.covers.corners = Some("rounded".into());
    } else {
        d.typography = 1.2;
        d.border = 2.;
        d.radius = 0.;
        d.sidebar = "wide".into();
        d.density = Density::Spacious;
        screen.layout = "shelves".into();
        screen.covers.shape = Some("portrait".into());
        screen.covers.size = Some("large".into());
        screen.covers.corners = Some("sharp".into());
    }
}

fn item(kind: Kind) -> Node {
    let mut node = Node::new(kind.id(), kind);
    match kind {
        Kind::Media => node.when.media = Some(true),
        Kind::Achievements => node.when.achievements = Some(true),
        Kind::Extensions => node.when.provider = Some(true),
        _ => {}
    }
    node
}

fn game(portable: bool) -> Node {
    use Kind::*;
    let mut cover = item(Cover);
    cover.style.width_percent = Some(if portable { 19 } else { 23 });
    cover.style.max_width = Some(if portable { 9. } else { 13. });
    cover.style.aspect = Some(2. / 3.);
    cover.narrow(Style {
        max_width: Some(6.),
        ..Default::default()
    });
    if portable {
        // Keep title and launch in the first row even at 1280×800.
        let mut play = Node::group(
            "play",
            Column,
            vec![item(Title), item(Actions), item(Achievements)],
        );
        play.style.gap = Some(0.5);
        let mut header = Node::group("header", Row, vec![cover, play]);
        header.style.stack_below_rem = Some(42);
        let mut body = Node::group("body", Row, vec![item(Information), item(Media)]);
        body.style.stack_below_rem = Some(86);
        Node::group("root", Column, vec![header, body, item(Extensions)])
    } else {
        // Full-width controls precede all artwork, also when enlarged.
        let mut details = Node::group("content", Row, vec![cover, item(Information)]);
        details.style.stack_below_rem = Some(55);
        Node::group(
            "root",
            Column,
            vec![
                item(Title),
                item(Actions),
                details,
                item(Achievements),
                item(Extensions),
            ],
        )
    }
}

pub(super) fn layout(scene: &mut Scene, template: Template, portable: bool) -> Result<()> {
    use Kind::*;
    let root = &mut scene
        .composition
        .as_mut()
        .context("missing editable tree")?
        .root;
    scene.motion = None;
    scene.options.intensity = None;
    let density = if portable {
        Density::Comfortable
    } else {
        Density::Spacious
    };
    if matches!(
        template,
        Template::Game | Template::Home | Template::Library
    ) {
        scene.options.density = Some(density);
    }
    match template {
        Template::Game => {
            *root = game(portable);
            scene.options.cover_right = None;
        }
        Template::Home => {
            root.children = if portable {
                vec![item(ContinuePlaying), item(Installed), item(Collections)]
            } else {
                vec![
                    item(Installed),
                    item(Collections),
                    item(ContinuePlaying),
                    item(Extensions),
                ]
            };
        }
        Template::Library if portable => root.children.retain(|n| n.kind != Badges),
        Template::Achievement | Template::Launch => {
            root.children.retain(|n| n.kind != Artwork);
        }
        _ => {}
    }
    root.style.gap = Some(if portable { 0.5 } else { 1.25 });
    Ok(())
}
