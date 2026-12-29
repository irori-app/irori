//! Without a compositor a 32-bit visual still displays transparent black
//! pixels as black. SHAPE clips both the drawable and its input footprint.
use gpui::WindowSurface;
use x11rb::{
    connection::Connection,
    errors::ConnectionError,
    protocol::{
        shape::{self, SK, SO},
        xproto::{ClipOrdering, Rectangle, Window},
    },
    xcb_ffi::XCBConnection,
};

#[derive(Default)]
pub(super) struct BoundingShape {
    applied: Vec<WindowSurface>,
    strips: Vec<Rectangle>,
}

impl BoundingShape {
    pub(super) fn apply(
        &mut self,
        conn: &XCBConnection,
        window: Window,
        surfaces: &[WindowSurface],
    ) -> Result<(), ConnectionError> {
        if surfaces == self.applied {
            return Ok(());
        }
        self.strips.clear();
        for surface in surfaces {
            append_strips(surface, &mut self.strips);
        }
        if self.strips.is_empty() {
            shape::mask(conn, SO::SET, SK::BOUNDING, window, 0, 0, x11rb::NONE)?;
        } else {
            shape::rectangles(
                conn,
                SO::SET,
                SK::BOUNDING,
                ClipOrdering::UNSORTED,
                window,
                0,
                0,
                &self.strips,
            )?;
        }
        conn.flush()?;
        self.applied.clear();
        self.applied.extend_from_slice(surfaces);
        Ok(())
    }
}

// Scan at pixel centers. Coalesce equal rows so the entire middle of a
// resizable panel costs just one rectangle. Only geometry changes reach here.
fn append_strips(surface: &WindowSurface, strips: &mut Vec<Rectangle>) {
    let bounds = surface.bounds;
    let x = bounds.left().0 as i32;
    let y = bounds.top().0 as i32;
    let w = bounds.size.width.0 as i32;
    let h = bounds.size.height.0 as i32;
    let r = surface.radii;
    for row in 0..h {
        let top = row as f32 + 0.5;
        let bottom = h as f32 - top;
        let left = inset(r.top_left.0, top).max(inset(r.bottom_left.0, bottom));
        let right = inset(r.top_right.0, top).max(inset(r.bottom_right.0, bottom));
        let width = w - left - right;
        if width <= 0 {
            continue;
        }
        let rect = Rectangle {
            x: (x + left) as i16,
            y: (y + row) as i16,
            width: width as u16,
            height: 1,
        };
        if let Some(last) = strips.last_mut()
            && last.x == rect.x
            && last.width == rect.width
            && i32::from(last.y) + i32::from(last.height) == i32::from(rect.y)
            && last.height < u16::MAX
        {
            last.height += 1;
        } else {
            strips.push(rect);
        }
    }
}

fn inset(radius: f32, distance: f32) -> i32 {
    if distance >= radius {
        return 0;
    }
    let dy = radius - distance;
    (radius - (radius * radius - dy * dy).max(0.).sqrt()).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, Corners, ScaledPixels as Px, point, size};

    #[test]
    fn shape_follows_the_circle_and_protruding_badge() {
        let mut strips = Vec::new();
        for (x, y, d) in [(4., 4., 56.), (44., 0., 20.)] {
            append_strips(
                &WindowSurface {
                    bounds: Bounds::new(point(Px(x), Px(y)), size(Px(d), Px(d))),
                    radii: Corners::all(Px(d / 2.)),
                },
                &mut strips,
            );
        }
        for y in 0..64 {
            for x in 0..64 {
                let inside = strips.iter().any(|r| {
                    (r.x..r.x + r.width as i16).contains(&x)
                        && (r.y..r.y + r.height as i16).contains(&y)
                });
                let circle = |cx: f32, cy: f32, radius: f32| {
                    let dx = f32::from(x) + 0.5 - cx;
                    let dy = f32::from(y) + 0.5 - cy;
                    dx * dx + dy * dy <= radius * radius
                };
                assert_eq!(inside, circle(32., 32., 28.) || circle(54., 10., 10.));
            }
        }
    }

    #[test]
    fn square_edges_and_full_width_rows_are_preserved() {
        let mut strips = Vec::new();
        append_strips(
            &WindowSurface {
                bounds: Bounds::new(point(Px(0.), Px(0.)), size(Px(352.), Px(596.))),
                radii: Corners {
                    top_left: Px(18.),
                    ..Default::default()
                },
            },
            &mut strips,
        );
        assert!(strips.len() <= 19);
        assert!(strips[0].x > 0);
        assert!(strips.iter().all(|r| r.x as u16 + r.width == 352));
        let last = strips.last().unwrap();
        assert_eq!(last.x, 0);
        assert_eq!(last.y as u16 + last.height, 596);
    }
}
