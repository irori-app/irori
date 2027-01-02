//! Pure packing, measured in cells. Only the visible page gets GPUI views.
use super::*;
use std::collections::{HashMap, HashSet};

pub const CELLS: usize = 18;
pub const SIZES: [(usize, usize); 5] = [(1, 1), (2, 1), (1, 2), (2, 2), (3, 2)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Game(usize, Option<Source>),
    Widget(usize),
    Personal,
    Empty,
}
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub kind: Kind,
    pub saved: Option<usize>,
    pub cell: usize,
    pub w: usize,
    pub h: usize,
}
impl Card {
    pub fn origin(self, cols: usize) -> (usize, usize) {
        let n = self.cell % (cols * 3);
        (n % cols, n / cols)
    }
    pub fn center(self, cols: usize) -> (isize, isize) {
        let (x, y) = self.origin(cols);
        ((2 * x + self.w) as isize, (2 * y + self.h) as isize)
    }
    pub fn key(self, cols: usize) -> usize {
        let (x, y) = self.origin(cols);
        self.cell / (cols * 3) * CELLS + y * 6 + x
    }
    pub fn direction(self, other: Self, cols: usize, (dx, dy): (isize, isize)) -> Option<isize> {
        let (x, y) = self.center(cols);
        let (u, v) = other.center(cols);
        let ahead = (u - x) * dx + (v - y) * dy;
        let side = ((u - x) * dy + (v - y) * dx).abs();
        let cross = if dx == 0 {
            self.w + other.w
        } else {
            self.h + other.h
        };
        (ahead > 0).then_some(ahead + side + if side >= cross as isize { 24 } else { 0 })
    }
}

#[derive(Default)]
pub struct Map {
    pub pages: Vec<Vec<Card>>,
    pub cols: usize,
    pub targets: HashMap<String, usize>,
}
struct Grid {
    result: Map,
    occupied: Vec<bool>,
    cursor: usize,
}
impl Grid {
    // Keep the last cell available as a drop target even in edit mode.
    // Explicit widgets and personal placements take priority.
    fn banner_space(&mut self, panel: &Panel) {
        let cols = self.result.cols;
        if self.occupied.get(3 * cols - 1) != Some(&false) {
            return;
        }
        let banner = self.result.pages[0]
            .iter()
            .find(|c| c.cell == 2 * cols && c.w == cols - 1);
        if let Some(Card {
            kind: Kind::Widget(i),
            ..
        }) = banner
            && panel.tiles[*i]
                .parts
                .first()
                .is_some_and(|p| p.source == Source::Selection)
        {
            self.put(Kind::Empty, None, Some(12 + cols - 1), (1, 1));
        }
    }

    fn widgets(
        &mut self,
        panel: &Panel,
        custom: &HashSet<usize>,
        compact: bool,
        user: &crate::host::models::UserData,
    ) {
        let social = social_index(panel);
        for (i, t) in panel.tiles.iter().enumerate() {
            if compact
                && t.parts.iter().all(|p| p.source == Source::Activity)
                && !user.playtime.values().any(|stat| stat.total_minutes > 0)
            {
                continue;
            }
            if visible_widget(t) && !custom.contains(&i) {
                let cols = self.result.cols;
                let mut width = usize::from(t.span);
                let mut cell = anchor(t);
                // Preserve paired half-width panels and thirds on compact screens.
                if let Some(n) = cell
                    && width > 1
                    && n % 6 % width == 0
                    && cols >= 6 / width
                    && cols < 6
                {
                    let left = n % 6 * cols / 6;
                    width = (n % 6 + width) * cols / 6 - left;
                    cell = Some(n / 6 * 6 + left);
                }
                if let Some(style) = panel.desk.shelf.console
                    && t.parts.len() == 1
                {
                    if social == Some(i) {
                        continue;
                    }
                    if style.banner_span > 0 && t.parts[0].source == Source::Selection {
                        width = usize::from(style.banner_span).min(cols);
                    }
                }
                self.put(
                    Kind::Widget(i),
                    None,
                    cell,
                    (width, usize::from(t.layout.height)),
                );
            }
        }
    }

    fn put(
        &mut self,
        kind: Kind,
        saved: Option<usize>,
        anchor: Option<usize>,
        (w, h): (usize, usize),
    ) {
        let cols = self.result.cols;
        let w = w.clamp(1, cols);
        let h = h.clamp(1, 3);
        let mut cell = anchor.map_or(self.cursor, |n| n / 6 * cols + (n % 6).min(cols - w));
        loop {
            if cell % cols + w <= cols
                && cell / cols % 3 + h <= 3
                && (0..h).all(|j| {
                    (0..w).all(|i| {
                        !self
                            .occupied
                            .get(cell + j * cols + i)
                            .copied()
                            .unwrap_or(false)
                    })
                })
            {
                break;
            }
            cell += 1;
        }
        let page = cell / (3 * cols);
        if page >= self.result.pages.len() {
            self.result.pages.resize_with(page + 1, Vec::new);
            self.occupied.resize((page + 1) * 3 * cols, false);
        }
        for j in 0..h {
            for i in 0..w {
                self.occupied[cell + j * cols + i] = true
            }
        }
        self.result.pages[page].push(Card {
            kind,
            saved,
            cell,
            w,
            h,
        });
        while self.occupied.get(self.cursor) == Some(&true) {
            self.cursor += 1
        }
    }
}

pub(in crate::widgets) fn widget_key(t: &Tile, i: usize) -> String {
    if t.id.is_empty() {
        format!("#{i}")
    } else {
        t.id.clone()
    }
}
pub(super) fn social_index(panel: &Panel) -> Option<usize> {
    if !panel.desk.shelf.console?.social_header {
        return None;
    }
    panel.tiles.iter().position(|t| {
        visible_widget(t) && t.parts.len() == 1 && t.parts[0].source == Source::Friends
    })
}
pub(in crate::widgets) fn visible_widget(tile: &Tile) -> bool {
    !matches!(tile.layout.zone, Zone::Game | Zone::Sidebar) && tile.mount().is_empty()
}
fn anchor(tile: &Tile) -> Option<usize> {
    tile.layout
        .cell
        .map(|c| usize::from(tile.layout.page) * CELLS + usize::from(c))
        .or_else(|| (tile.layout.page != 0).then_some(usize::from(tile.layout.page) * CELLS))
}
pub fn build(
    panel: &Panel,
    games: &[Arc<GameInfo>],
    user: &crate::host::models::UserData,
    local: &Arrangement,
    folder: &str,
    cols: usize,
    editing: bool,
) -> Map {
    let shelf = panel.desk.shelf;
    let cols = cols.clamp(1, 6);
    let sheet = local.sheet(shelf.recipe);
    let mut g = Grid {
        result: Map {
            cols,
            ..Map::default()
        },
        occupied: vec![],
        cursor: 0,
    };
    let mut wanted = HashSet::new();
    let mut folders = HashSet::new();
    for s in sheet {
        if let Item::Game(k) = &s.item {
            wanted.insert(k.as_str());
        }
        if let Item::Folder(k) = &s.item {
            folders.insert(k.as_str());
        }
        if !s.target.is_empty() {
            wanted.insert(&s.target);
        }
    }
    let mut available = Vec::with_capacity(games.len());
    for (i, game) in games.iter().enumerate() {
        let key = game.key_str();
        if user.hidden.contains(key.as_str()) {
            continue;
        }
        if wanted.contains(key.as_str()) {
            g.result.targets.insert(key.to_string(), i);
        }
        available.push(i);
    }
    let mut excluded = HashSet::new();
    let mut custom = HashSet::new();
    for (i, s) in sheet.iter().enumerate() {
        let here = if folders.contains(s.folder.as_str()) {
            s.folder.as_str()
        } else {
            ""
        };
        let kind = match &s.item {
            Item::Game(k) => {
                let Some(&n) = g.result.targets.get(k) else {
                    continue;
                };
                if !excluded.insert(n) {
                    continue;
                }
                Kind::Game(n, None)
            }
            Item::Widget(k) => {
                let Some(n) = panel
                    .tiles
                    .iter()
                    .enumerate()
                    .position(|(j, t)| visible_widget(t) && widget_key(t, j) == *k)
                else {
                    continue;
                };
                if !custom.insert(n) {
                    continue;
                }
                Kind::Widget(n)
            }
            _ => Kind::Personal,
        };
        if here == folder {
            g.put(
                kind,
                Some(i),
                Some(usize::from(s.cell)),
                SIZES.get(s.size as usize).copied().unwrap_or((1, 1)),
            )
        }
    }
    if folder.is_empty() {
        if shelf.recipe == Recipe::Panel {
            let console = panel.desk.presentation().games_first();
            let widgets = |g: &mut Grid| g.widgets(panel, &custom, console && !editing, user);
            if !console {
                widgets(&mut g);
            }
            if shelf.highlights {
                let mut last = None;
                let mut favourite = None;
                let mut old = None;
                let now = chrono::Utc::now().timestamp();
                for &n in &available {
                    if excluded.contains(&n) {
                        continue;
                    }
                    let k = games[n].key_str();
                    let k = k.as_str();
                    if user.favourites.contains(k) {
                        favourite.get_or_insert(n);
                    }
                    if let Some(stat) = user.playtime.get(k)
                        && let Some(date) = stat.last_played.as_deref()
                        && !user.recent_dismissed.contains(k)
                    {
                        if last.is_none_or(|(d, _)| date > d) {
                            last = Some((date, n))
                        }
                        if data::discover("30", Some(date), stat.total_minutes, None, now)
                            && old.is_none_or(|(d, _)| date < d)
                        {
                            old = Some((date, n))
                        }
                    }
                }
                if console
                    && last.is_none()
                    && favourite.is_none()
                    && let Some(n) = available
                        .iter()
                        .copied()
                        .filter(|n| !excluded.contains(n))
                        .find(|&n| {
                            games[n].wide_cover_art().is_some() || games[n].cover_art().is_some()
                        })
                        .or_else(|| available.iter().copied().find(|n| !excluded.contains(n)))
                {
                    excluded.insert(n);
                    g.put(Kind::Game(n, None), None, None, (3, 2));
                }
                for (idx, label, size) in [
                    (
                        last.map(|v| v.1),
                        Source::Resume,
                        if console { (3, 1) } else { (2, 1) },
                    ),
                    (favourite, Source::Pin, (2, 2)),
                    (old.map(|v| v.1), Source::Rediscover, (2, 1)),
                ] {
                    if let Some(n) = idx
                        && excluded.insert(n)
                    {
                        g.put(Kind::Game(n, Some(label)), None, None, size);
                    }
                }
            }
            if console {
                widgets(&mut g);
            }
        }
        if shelf
            .console
            .is_some_and(|s| usize::from(s.banner_span) + 1 == cols)
        {
            g.banner_space(panel);
        }
        for n in available {
            if !excluded.contains(&n) {
                g.put(Kind::Game(n, None), None, None, shelf.format.cells())
            }
        }
    }
    if g.result.pages.is_empty() || editing && g.cursor >= g.occupied.len() {
        g.result.pages.push(Vec::new());
    }
    if editing {
        for (page, items) in g.result.pages.iter_mut().enumerate() {
            for cell in page * cols * 3..(page + 1) * cols * 3 {
                if !g.occupied.get(cell).copied().unwrap_or(false) {
                    items.push(Card {
                        kind: Kind::Empty,
                        saved: None,
                        cell,
                        w: 1,
                        h: 1,
                    })
                }
            }
        }
    }
    for page in &mut g.result.pages {
        page.sort_by_key(|r| r.cell)
    }
    g.result
}
