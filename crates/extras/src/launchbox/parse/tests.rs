use super::*;

pub(crate) const FIXTURE: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>Super Mario Bros. 3</Name>
    <Overview>Bowser &amp; his children are back.</Overview>
    <DatabaseID>10</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
    <Genres />
  </Game>
  <Game>
    <Name>Sonic &amp; Knuckles</Name>
    <DatabaseID>20</DatabaseID>
    <Platform>Sega Genesis</Platform>
  </Game>
  <Game>
    <Name>Halo: Combat Evolved</Name>
    <DatabaseID>1</DatabaseID>
    <Platform>Windows</Platform>
  </Game>
  <Game>
    <Name>Boxless</Name>
    <DatabaseID>30</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
  </Game>
  <Platform><Name>Nintendo Entertainment System</Name></Platform>
  <GameAlternateName>
    <AlternateName>Super Mario Bros. 3 (Famicom)</AlternateName>
    <DatabaseID>10</DatabaseID>
    <Region>Japan</Region>
  </GameAlternateName>
  <GameAlternateName>
    <AlternateName>Halo 1</AlternateName>
    <DatabaseID>1</DatabaseID>
  </GameAlternateName>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>aaaa-1111.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
    <CRC32>1</CRC32>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>bbbb-2222.png</FileName>
    <Type>Box - Front</Type>
    <Region>Japan</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cccc-3333.png</FileName>
    <Type>Box - Front - Reconstructed</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>dddd-4444.png</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>../escape.png</FileName>
    <Type>Box - Front</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>eeee-5555.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>Europe</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>1</DatabaseID>
    <FileName>ffff-6666.jpg</FileName>
    <Type>Box - Front</Type>
  </GameImage>
</LaunchBox>"#;

pub(crate) fn platforms() -> HashMap<String, String> {
    [
        ("Nintendo Entertainment System", "nes"),
        ("Nintendo Famicom Disk System", "nes"),
        ("Sega Genesis", "genesis"),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_string(), s.to_string()))
    .collect()
}

#[test]
fn keeps_front_boxes_of_the_named_platforms() {
    let out = read(FIXTURE.as_bytes(), &platforms()).unwrap();
    assert_eq!(out.keys().collect::<Vec<_>>(), ["genesis", "nes"]);

    let nes = &out["nes"].games;
    // "Boxless" has no art at all and Halo is on a platform nobody asked for.
    assert_eq!(nes.len(), 1);
    let smb3 = &nes[0];
    assert_eq!(smb3.id, 10);
    assert_eq!(smb3.name, "Super Mario Bros. 3");
    assert_eq!(smb3.alternate, ["Super Mario Bros. 3 (Famicom)"]);
    let files: Vec<&str> = smb3.boxes.iter().map(|b| b.file.as_str()).collect();
    // The screenshot and the file name with a path are left out.
    assert_eq!(files, ["aaaa-1111.jpg", "bbbb-2222.png", "cccc-3333.png"]);
    assert_eq!(smb3.boxes[0].region.as_deref(), Some("North America"));
    assert!(!smb3.boxes[0].reconstructed);
    assert_eq!(smb3.boxes[2].region, None);
    assert!(smb3.boxes[2].reconstructed);

    // Entities are read.
    assert_eq!(out["genesis"].games[0].name, "Sonic & Knuckles");
}

#[test]
fn images_listed_before_their_game_still_join_it() {
    let xml = r#"<LaunchBox>
  <GameImage><DatabaseID>7</DatabaseID><FileName>x.png</FileName><Type>Box - Front</Type></GameImage>
  <GameAlternateName><AlternateName>Rockman</AlternateName><DatabaseID>7</DatabaseID></GameAlternateName>
  <Game><Name>Mega Man</Name><DatabaseID>7</DatabaseID><Platform>Nintendo Famicom Disk System</Platform></Game>
</LaunchBox>"#;
    let out = read(xml.as_bytes(), &platforms()).unwrap();
    let game = &out["nes"].games[0];
    assert_eq!(game.boxes.len(), 1);
    assert_eq!(game.alternate, ["Rockman"]);
}

#[test]
fn cut_fields_are_dropped() {
    let long = "A".repeat(MAX_FIELD + 10);
    let xml = format!(
        "<LaunchBox><Game><Name>{long}</Name><DatabaseID>1</DatabaseID>\
         <Platform>Sega Genesis</Platform></Game>\
         <GameImage><DatabaseID>1</DatabaseID><FileName>a.png</FileName>\
         <Type>Box - Front</Type></GameImage></LaunchBox>"
    );
    let out = read(xml.as_bytes(), &platforms()).unwrap();
    assert!(out.is_empty());
}

#[test]
fn a_text_without_end_stops_the_read() {
    let mut xml = String::from("<LaunchBox><Game><Overview>");
    xml.push_str(&"x".repeat(MAX_TEXT_RUN + 1));
    xml.push_str("</Overview></Game></LaunchBox>");
    let err = read(xml.as_bytes(), &platforms()).unwrap_err();
    assert!(format!("{err:#}").contains("far too long"), "{err:#}");
}

#[test]
fn bounded_runs_count_across_reads() {
    let data = b"<a>xxxx<b>yy";
    let mut r = BoundedRuns::new(io::BufReader::with_capacity(3, &data[..]));
    let mut out = Vec::new();
    r.read_to_end(&mut out).unwrap();
    assert_eq!(out, data);
    // "b>yy" since the last `<`.
    assert_eq!(r.run, 4);
}

#[test]
fn broken_xml_is_an_error() {
    assert!(read("<LaunchBox><Game></LaunchBox>".as_bytes(), &platforms()).is_err());
}

#[test]
fn regional_clear_logos_and_boxless_art_games_are_retained() {
    let xml = r#"<LaunchBox>
  <Game>
    <Name>Super Mario 64</Name>
    <DatabaseID>216</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
  </Game>
  <GameImage>
    <DatabaseID>216</DatabaseID>
    <FileName>jp-logo.png</FileName>
    <Type>Clear Logo</Type>
    <Region>Japan</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>216</DatabaseID>
    <FileName>world-logo.png</FileName>
    <Type>Clear Logo</Type>
    <Region>World</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>216</DatabaseID>
    <FileName>fanart-cart.png</FileName>
    <Type>Fanart - Cart - Front</Type>
    <Region>North America</Region>
  </GameImage>
</LaunchBox>"#;
    let out = read(xml.as_bytes(), &platforms()).unwrap();
    let game = &out["nes"].games[0];
    // Game has no Box - Front, yet stays indexed for its logo + fanart cart.
    assert!(game.boxes.is_empty());
    // Default legacy `logo` prefers World over Japan even though Japan appeared first in XML.
    assert_eq!(game.logo.as_deref(), Some("world-logo.png"));
    assert_eq!(game.logos.len(), 2);
    assert_eq!(
        super::super::best_logo(&game.logos, game.logo.as_deref(), &["USA".into()]).as_deref(),
        Some("https://images.launchbox-app.com/world-logo.png")
    );
    assert_eq!(
        super::super::best_logo(&game.logos, game.logo.as_deref(), &["Japan".into()]).as_deref(),
        Some("https://images.launchbox-app.com/jp-logo.png")
    );
    assert_eq!(
        super::super::rank_physical(&game.media, &["USA".into()]),
        ["https://images.launchbox-app.com/fanart-cart.png"]
    );
}
