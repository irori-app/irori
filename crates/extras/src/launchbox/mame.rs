//! Reading LaunchBox's `Mame.xml`: the name of each MAME machine.
//!
//! An arcade ROM set is named after its MAME machine (`3countb.zip`), not
//! its game. `Mame.xml` is a flat list of `<MameFile>` records under
//! `<LaunchBox>`, one per machine: its short name (`FileName`), its game's
//! name (`Name`, shared by a parent and its clones) and what sets the
//! machine apart (`Version`: `(Japan)`, `(set 2)`). Only those three
//! fields are kept, with the same caps as [`super::parse`].

use std::collections::BTreeMap;
use std::io::{BufReader, Read};

use anyhow::{Context as _, Result};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

use super::parse::{BoundedRuns, MAX_FIELD, push_capped};

/// The most machines kept; MAME has about 50,000.
const MAX_MACHINES: usize = 200_000;

/// A MAME machine's game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MameName {
    /// The game's name ("3 Count Bout").
    pub name: String,
    /// What sets this machine apart from the game's others, one label per
    /// parenthesised part of its `Version` (`["Japan"]`, `["set 2"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub version: Vec<String>,
}

/// Machines by short name.
pub type MameNames = BTreeMap<String, MameName>;

/// A short name as MAME gives it: lower-case letters, digits and `_`.
fn short_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `(Bellfruit) (set 1)` → `["Bellfruit", "set 1"]`.
fn labels(version: &str) -> Vec<String> {
    version
        .split(['(', ')'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Read `Mame.xml` from `input`.
pub fn read(input: impl Read) -> Result<MameNames> {
    let mut reader =
        Reader::from_reader(BufReader::with_capacity(64 * 1024, BoundedRuns::new(input)));
    let mut buf = Vec::with_capacity(8 * 1024);
    let mut depth = 0usize;
    let mut machine = false;
    let (mut file, mut name, mut version) = (String::new(), String::new(), String::new());
    let mut field: Option<u8> = None;
    let mut value = String::new();
    let mut out = MameNames::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .context("LaunchBox's MAME list isn't valid XML")?;
        match event {
            Event::Start(e) => {
                depth += 1;
                match depth {
                    2 => {
                        machine = e.local_name().as_ref() == "MameFile";
                        file.clear();
                        name.clear();
                        version.clear();
                    }
                    3 if machine => {
                        field = match e.local_name().as_ref() {
                            "FileName" => Some(0),
                            "Name" => Some(1),
                            "Version" => Some(2),
                            _ => None,
                        };
                        value.clear();
                    }
                    _ => {}
                }
            }
            Event::Text(t) if field.is_some() => push_capped(&mut value, &t.xml10_content()),
            Event::CData(t) if field.is_some() => push_capped(&mut value, t.as_ref()),
            Event::GeneralRef(r) if field.is_some() => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    let mut tmp = [0u8; 4];
                    push_capped(&mut value, c.encode_utf8(&mut tmp));
                } else if let Some(s) =
                    quick_xml::escape::resolve_predefined_entity(&r.xml10_content())
                {
                    push_capped(&mut value, s);
                }
            }
            Event::End(_) => {
                if depth == 3
                    && let Some(f) = field.take()
                {
                    // A field at the cap was cut: better nothing than a wrong name.
                    if value.len() < MAX_FIELD {
                        let v = value.trim().to_string();
                        match f {
                            0 => file = v,
                            1 => name = v,
                            _ => version = v,
                        }
                    }
                } else if depth == 2
                    && machine
                    && short_name(&file)
                    && !name.is_empty()
                    && out.len() < MAX_MACHINES
                {
                    out.insert(
                        std::mem::take(&mut file),
                        MameName {
                            name: std::mem::take(&mut name),
                            version: labels(&version),
                        },
                    );
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FIXTURE: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <MameFile>
    <FileName>3countb</FileName>
    <Name>3 Count Bout</Name>
    <Publisher>SNK</Publisher>
    <Year>1993</Year>
  </MameFile>
  <MameFile>
    <FileName>fswords</FileName>
    <Name>3 Count Bout</Name>
    <CloneOf>3countb</CloneOf>
    <Version>(Korean release)</Version>
  </MameFile>
  <MameFile>
    <FileName>sc4abra</FileName>
    <Name>Abracadabra &amp; Co</Name>
    <Version>(Bellfruit) (Scorpion 4) (set 1)</Version>
  </MameFile>
  <MameFile>
    <FileName>../evil</FileName>
    <Name>Not a machine</Name>
  </MameFile>
  <MameFile>
    <FileName>noname</FileName>
  </MameFile>
</LaunchBox>"#;

    #[test]
    fn keeps_each_machines_game_and_version() {
        let names = read(FIXTURE.as_bytes()).unwrap();
        assert_eq!(names.len(), 3, "{names:?}");
        assert_eq!(names["3countb"].name, "3 Count Bout");
        assert!(names["3countb"].version.is_empty());
        assert_eq!(names["fswords"].name, "3 Count Bout");
        assert_eq!(names["fswords"].version, ["Korean release"]);
        assert_eq!(names["sc4abra"].name, "Abracadabra & Co");
        assert_eq!(
            names["sc4abra"].version,
            ["Bellfruit", "Scorpion 4", "set 1"]
        );
    }

    #[test]
    fn broken_xml_is_an_error() {
        assert!(read(&b"<LaunchBox><MameFile><Name>x</FileName>"[..]).is_err());
    }
}
