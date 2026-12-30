//! Bounded geometry for a representative row of virtualized covers.
use irori_settings_schema::settings::{CoverCaption, Density, ListRowSize};
/// Room under the cover for the title and status lines, in rem.
pub const CAPTION_REM: f32 = 2.75;
/// Room under the cover for the title alone, in rem.
pub const TITLE_ONLY_REM: f32 = 1.75;

/// Room under each cover for what `caption` writes there, in rem.
pub fn caption_rem(caption: CoverCaption) -> f32 {
    match caption {
        CoverCaption::Full => CAPTION_REM,
        CoverCaption::Title => TITLE_ONLY_REM,
        CoverCaption::Hover | CoverCaption::None => 0.0,
    }
}

/// Height of one list-layout row, in rem.
pub const LIST_ROW_REM: f32 = 2.5;
pub fn list_row_rem(size: ListRowSize, density: Density) -> f32 {
    let base = match size {
        ListRowSize::Compact => LIST_ROW_REM,
        ListRowSize::Medium => 3.6,
        ListRowSize::Large => 4.9,
    };
    base * density.row_scale()
}

/// Resting cover positions before fitting the row inside a Studio panel.
/// All lengths are measured in rem on the destination, including focus room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardRow {
    pub slots: usize,
    pub first: f32,
    pub pitch: f32,
    pub width: f32,
    pub height: f32,
}

impl CardRow {
    pub fn measured(slots: usize, first: f32, pitch: f32, width: f32, height: f32) -> Option<Self> {
        if slots == 0
            || first < 0.
            || pitch < width
            || width <= 0.
            || height <= 0.
            || ![first, pitch, width, height]
                .into_iter()
                .all(f32::is_finite)
        {
            return None;
        }
        Some(Self {
            slots,
            first,
            pitch,
            width,
            height,
        })
    }

    /// Account for parent insets once, then crop only at the content edge.
    pub fn positions(self, available: f32, inset: f32) -> impl Iterator<Item = f32> {
        let left = (self.first - inset).max(0.);
        (0..self.slots.min(64))
            .map(move |i| left + i as f32 * self.pitch)
            .take_while(move |&x| x + self.width <= available + 0.001)
    }
}

pub fn density(gap: f32) -> Density {
    if gap < 0.6 {
        Density::Compact
    } else if gap > 1. {
        Density::Spacious
    } else {
        Density::Comfortable
    }
}

/// Common Home wheel projection in rem. Returns centre, scale and alpha.
/// Visible neighbours share the native cache and never allocate a new surface.
pub fn orbit(distance: f32, width: f32, height: f32, tile_h: f32, depth: u8) -> [f32; 4] {
    let d = distance.clamp(-5., 5.);
    let z = f32::from(depth.min(100)) / 100.;
    let (sn, cs) = (d * 0.30).sin_cos();
    let scale = 1. - 0.56 * z * sn * sn;
    let x = width * (0.5 + 0.42 * (sn * z + (1. - z) * d / 3.4));
    let y = height * 0.5 + tile_h * (1. - scale) * 0.5 - height * 0.22 * (1. - cs) * z;
    let alpha = (1. - (d.abs() - 4.).max(0.) * 0.75) * (1. - 0.42 * z * sn * sn);
    [x, y, scale, alpha]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_clips_real_columns_without_charging_insets_twice() {
        let row = CardRow::measured(6, 4., 10., 8., 12.).unwrap();
        assert_eq!(
            row.positions(30., 2.).collect::<Vec<_>>(),
            vec![2., 12., 22.]
        );
        assert_eq!(row.positions(29., 2.).count(), 2);
        assert_eq!(row.positions(5., 0.).count(), 0);
        assert!(CardRow::measured(3, 1., 0., 8., 12.).is_none());
        assert!(CardRow::measured(3, 1., 10., f32::NAN, 12.).is_none());
    }
}

#[test]
fn wheel_depth_is_home_only_and_never_changes_the_focused_card() {
    use crate::scenes::*;
    let mut scene = Preset::Blank.scene(Template::Home);
    for depth in [0, 35, 65, 100] {
        scene.options.carousel_depth = Some(depth);
        assert!(scene.prepare("screen.home").is_ok());
        assert!(scene.options.check(Template::Game).is_err());
        let project = |n| cards::orbit(n, 100., 30., 22., depth);
        assert_eq!(project(0.), [50., 15., 1., 1.]);
        let [x, y, s, a] = project(2.);
        let [xx, yy, ss, aa] = project(-2.);
        assert!((x + xx - 100.).abs() < 0.001);
        assert_eq!([y, s, a], [yy, ss, aa]);
        assert_eq!(s < 1., depth > 0);
        assert!(a > 0. && a <= 1.);
    }
    scene.options.carousel_depth = Some(101);
    assert!(scene.prepare("screen.home").is_err());
}
