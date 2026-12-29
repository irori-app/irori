//! A transient index over the current (possibly filtered) shelf. No titles,
//! game objects or artwork are copied. Invalidate on every shelf replacement.

use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug)]
pub struct Index {
    pub row: usize,
    pub origin: usize,
    pub groups: Vec<(char, Vec<usize>)>,
    pub letter: usize,
    pub item: Option<usize>,
}

pub(super) fn visible(cursor: usize, total: usize, slots: usize) -> Range<usize> {
    let size = slots.max(1).min(total);
    let first = cursor.saturating_sub(size / 2).min(total - size);
    first..first + size
}

fn initial(title: &str) -> char {
    let Some(c) = title
        .trim_start()
        .chars()
        .next()
        .filter(|c| c.is_alphabetic())
    else {
        return '#';
    };
    // Match Portuguese precomposed and decomposed initials. Keep non-Latin
    // scripts searchable without transliterating or changing displayed text.
    match c.to_uppercase().next().unwrap_or(c) {
        'Á' | 'À' | 'Â' | 'Ã' => 'A',
        'Ç' => 'C',
        'É' | 'Ê' => 'E',
        'Í' => 'I',
        'Ó' | 'Ô' | 'Õ' => 'O',
        'Ú' | 'Ü' => 'U',
        other => other,
    }
}

impl Index {
    pub fn new<'a>(
        row: usize,
        origin: usize,
        titles: impl Iterator<Item = &'a str>,
    ) -> Option<Self> {
        let mut map = BTreeMap::<char, Vec<usize>>::new();
        let mut active = None;
        for (col, title) in titles.enumerate() {
            let letter = initial(title);
            if col == origin {
                active = Some(letter);
            }
            map.entry(letter).or_default().push(col);
        }
        let active = active?;
        let letter = map.keys().position(|k| *k == active)?;
        Some(Self {
            row,
            origin,
            groups: map.into_iter().collect(),
            letter,
            item: None,
        })
    }

    /// Keep the focused edition even in groups with repeated titles.
    pub fn resume(mut self) -> Self {
        self.item = self.columns().binary_search(&self.origin).ok();
        self
    }

    pub fn columns(&self) -> &[usize] {
        self.groups
            .get(self.letter)
            .map_or(&[], |(_, cols)| cols.as_slice())
    }

    /// Accept an absolute pointer target only if the same initial and row
    /// still exist. Failed clicks leave selection and the return point intact.
    pub fn seek(&mut self, letter: usize, initial: char, item: usize) -> Option<(usize, usize)> {
        let (key, group) = self.groups.get(letter)?;
        if *key != initial {
            return None;
        }
        let col = *group.get(item)?;
        self.letter = letter;
        self.item = Some(item);
        Some((self.row, col))
    }

    pub fn shift(&mut self, forward: bool) {
        self.item = None;
        self.letter = if forward {
            (self.letter + 1) % self.groups.len()
        } else {
            self.letter.checked_sub(1).unwrap_or(self.groups.len() - 1)
        };
    }

    pub fn step(&mut self, forward: bool) -> Option<usize> {
        let next = match (self.item, forward) {
            (None, true) => 0,
            (Some(ix), true) => (ix + 1).min(self.columns().len().saturating_sub(1)),
            (Some(ix), false) if ix > 0 => ix - 1,
            _ => {
                self.item = None;
                return None;
            }
        };
        self.item = Some(next);
        self.columns().get(next).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_selects_exact_edition_and_keeps_return_point() {
        let mut idx = Index::new(2, 8765, std::iter::repeat_n("Âmbar", 10_000))
            .unwrap()
            .resume();
        assert_eq!(idx.item, Some(8765));
        assert_eq!(idx.step(false), Some(8764));
        idx.shift(true);
        assert_eq!(idx.item, None);
        assert_eq!((idx.row, idx.origin), (2, 8765));
    }

    #[test]
    fn grouped_navigation_preserves_duplicate_editions_and_original_positions() {
        let names = ["Maré", "  água", "maré", "海", "42", "", "Z", "Mapa"];
        let mut idx = Index::new(3, 2, names.into_iter()).unwrap();
        assert_eq!(idx.columns(), &[0, 2, 7]);
        assert_eq!(idx.step(true), Some(0));
        assert_eq!(idx.step(true), Some(2));
        assert_eq!(idx.step(false), Some(0));
        assert_eq!(idx.step(false), None);
        assert_eq!((idx.row, idx.origin), (3, 2));
        idx.shift(false);
        assert_eq!(idx.columns(), &[1]);
        idx.shift(false);
        assert_eq!(idx.columns(), &[4, 5]);
        idx.shift(false);
        assert_eq!(idx.columns(), &[3]);
        idx.shift(true);
        assert_eq!(idx.columns(), &[4, 5]);
        assert!(Index::new(0, 0, std::iter::empty()).is_none());
    }

    #[test]
    fn accented_initials_are_reachable_from_the_same_letter() {
        let titles = ["Água", "  Aventura", "A\u{301}gua", "Éter", "海", "çapa"];
        let mut idx = Index::new(0, 0, titles.into_iter()).unwrap();
        assert_eq!(idx.columns(), &[0, 1, 2]);
        idx.shift(true);
        assert_eq!(idx.columns(), &[5]);
        idx.shift(true);
        assert_eq!(idx.columns(), &[3]);
        idx.shift(true);
        assert_eq!(idx.columns(), &[4]);
    }

    #[test]
    fn index_of_ten_thousand_never_requires_ten_thousand_widgets() {
        let mut idx = Index::new(0, 0, std::iter::repeat_n("Maré", 10_000)).unwrap();
        for i in 0..10_000 {
            assert_eq!(idx.step(true), Some(i));
            let window = visible(i, 10_000, 6);
            assert!(window.contains(&i));
            assert_eq!(window.len(), 6);
        }
        assert_eq!(idx.step(true), Some(9_999));
    }

    #[test]
    fn pointer_paging_does_not_lose_an_edition_or_change_the_return_point() {
        let mut idx =
            Index::new(3, 2, ["A", "Beta", "Bêta", "Beta", "Beta", "C"].into_iter()).unwrap();
        assert_eq!(idx.seek(1, 'B', 3), Some((3, 4)));
        assert_eq!(idx.seek(1, 'B', 4), None);
        assert_eq!(idx.seek(1, 'A', 0), None);
        assert_eq!(idx.item, Some(3));
        assert_eq!(idx.step(false), Some(3));
        assert_eq!(idx.origin, 2);
    }

    #[test]
    fn windows_stay_inside_empty_short_and_long_shelves() {
        for total in [0_usize, 1, 2, 8, 10_000] {
            for slots in [1, 2, 5, 9, 12] {
                for focus in [0, total / 2, total.saturating_sub(1)] {
                    let range = visible(focus, total, slots);
                    assert_eq!(range.len(), slots.min(total));
                    assert!(total == 0 || range.contains(&focus));
                    assert!(range.end <= total);
                }
            }
        }
    }
}
