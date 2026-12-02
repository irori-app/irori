//! Generic last-writer-wins (LWW) hybrid-clock register primitives for
//! multi-device sync.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Milliseconds since the Unix epoch.
pub type Millis = i64;

/// A value with when and where it was last set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reg<T> {
    pub value: T,
    pub at: Millis,
    /// The device that set it.
    #[serde(default)]
    pub by: String,
    /// The newest time of another device's value this one replaced, on
    /// the device that set it. A value set after ours that never saw ours
    /// was set at about the same time: a conflict.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub over: Millis,
}

fn is_zero(n: &Millis) -> bool {
    *n == 0
}

/// A register's dating, apart from its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen<'a> {
    pub at: Millis,
    pub by: &'a str,
    pub over: Millis,
}

impl<T> Reg<T> {
    /// Whether this was set after `other`; equal times go to the larger
    /// device id, so every computer picks the same one.
    pub fn after<U>(&self, other: &Reg<U>) -> bool {
        (self.at, &self.by) > (other.at, &other.by)
    }

    pub fn seen(&self) -> Seen<'_> {
        Seen {
            at: self.at,
            by: &self.by,
            over: self.over,
        }
    }
}

/// Registers by key; a missing register holds the default value (off, none).
pub type Lww<K, T> = BTreeMap<K, Reg<T>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reg_tie_breaks_by_device_id() {
        let a = Reg {
            value: true,
            at: 100,
            by: "dev-a".into(),
            over: 0,
        };
        let b = Reg {
            value: false,
            at: 100,
            by: "dev-b".into(),
            over: 0,
        };
        assert!(b.after(&a));
        assert!(!a.after(&b));
        assert_eq!(a.seen().by, "dev-a");
    }
}
