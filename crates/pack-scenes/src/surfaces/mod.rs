//! Screen contracts. Features own destination IDs. Templates describe the native
//! controls they can make available, even when the authoring UI is omitted.
mod generated;
pub use generated::{EDITABLE, template};

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    Game,
    Home,
    Library,
    Navigation,
    Menu,
    Settings,
    QuickAccess,
    Achievement,
    Launch,
    Dashboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    Account,
    Confirmation,
    Destructive,
    Device,
    Permission,
    Recovery,
    Session,
    TextInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Inherit,
    Protected(Protection),
    Editable(Template),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub id: &'static str,
    pub policy: Policy,
}

impl Surface {
    pub const fn template(self) -> Option<Template> {
        match self.policy {
            Policy::Editable(template) => Some(template),
            Policy::Inherit | Policy::Protected(_) => None,
        }
    }
}

/// A declaration next to the enum supplies both the exhaustive runtime match
/// and a list that can be read without constructing any payloads.
pub trait Destination {
    const SURFACES: &'static [Surface];
    fn theme_surface(&self) -> Surface;
}

#[derive(Debug, Default)]
pub struct Registry(BTreeMap<&'static str, Surface>);

pub fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

impl Registry {
    /// Atomic even when a provider conflicts with a different built-in group.
    pub fn register(&mut self, entries: &[Surface]) -> Result<()> {
        let mut batch = BTreeMap::new();
        for entry in entries {
            ensure!(
                valid_id(entry.id),
                "invalid theme destination {:?}",
                entry.id
            );
            ensure!(
                !self.0.contains_key(entry.id) && batch.insert(entry.id, *entry).is_none(),
                "duplicate theme destination {}",
                entry.id
            );
        }
        self.0.append(&mut batch);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<Surface> {
        self.0.get(id).copied()
    }

    pub fn editable(&self) -> impl Iterator<Item = Surface> + '_ {
        self.0.values().copied().filter(|s| s.template().is_some())
    }
}

/// No default arm. A new enum variant must choose its policy at its owner.
#[macro_export]
macro_rules! theme_destinations {
    ($ty:ident { $($pattern:pat => $id:literal : $policy:ident $(($kind:ident))?;)+ }) => {
        impl $crate::surfaces::Destination for $ty {
            const SURFACES: &'static [$crate::surfaces::Surface] = &[
                $($crate::theme_destinations!(@entry $id, $policy $(($kind))?)),+
            ];

            fn theme_surface(&self) -> $crate::surfaces::Surface {
                match self {
                    $($pattern => $crate::theme_destinations!(@entry $id, $policy $(($kind))?)),+
                }
            }
        }
    };
    (@entry $id:literal, $policy:ident $(($kind:ident))?) => {
        $crate::surfaces::Surface {
            id: $id,
            policy: $crate::theme_destinations!(@policy $policy $(($kind))?),
        }
    };
    (@policy Inherit) => { $crate::surfaces::Policy::Inherit };
    (@policy Protected($kind:ident)) => {
        $crate::surfaces::Policy::Protected($crate::surfaces::Protection::$kind)
    };
    (@policy Editable($kind:ident)) => {
        $crate::surfaces::Policy::Editable($crate::surfaces::Template::$kind)
    };
}

/// Native entry points, including separate windows that have no Route.
#[derive(Clone, Copy)]
pub enum Host {
    Desktop,
    Navigation,
    QuickLaunch,
    Dialog,
    Alert,
    Sheet,
}

crate::theme_destinations! {
    Host {
        Self::Desktop => "window.desktop": Inherit;
        Self::Navigation => "desktop.navigation": Editable(Navigation);
        Self::QuickLaunch => "window.quick-launch": Inherit;
        Self::Dialog => "native.dialog": Protected(Confirmation);
        Self::Alert => "native.alert": Protected(Confirmation);
        Self::Sheet => "native.sheet": Protected(Confirmation);
    }
}

#[cfg(test)]
mod tests;
