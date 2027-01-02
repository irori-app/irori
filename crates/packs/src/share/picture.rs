//! One-shot, offline illustration of a fictional library. No system fonts,
//! screenshots, network, app database, account names or selected artwork.
use crate::{PackManifest, contrast::parse_hex_rgba};
use anyhow::{Context as _, Result};
use image::{ImageFormat, Rgb, RgbImage};
use std::io::Cursor;
use swash::{
    FontRef,
    scale::{Render, ScaleContext, Source},
};

type Color = Rgb<u8>;
struct Paint<'a> {
    pixels: RgbImage,
    font: Option<FontRef<'a>>,
    scale: ScaleContext,
}

#[derive(Clone, Copy)]
struct Rect(i32, i32, i32, i32);

fn mix(a: Color, b: Color, t: u32) -> Color {
    let [r, g, b0] = a.0;
    let [x, y, z] = b.0;
    let t = t.min(255);
    let blend = |a: u8, b: u8| ((u32::from(a) * (255 - t) + u32::from(b) * t) / 255) as u8;
    Rgb([blend(r, x), blend(g, y), blend(b0, z)])
}

impl Paint<'_> {
    fn block(&mut self, rect: Rect, radius: i32, paint: impl Fn(i32, i32) -> Color) {
        let Rect(left, top, w, h) = rect;
        let r = radius.min(w / 2).min(h / 2);
        let stride = self.pixels.width() as usize * 3;
        let start = left as usize * 3;
        let end = start + w as usize * 3;
        for (y, row) in self
            .pixels
            .as_mut()
            .chunks_exact_mut(stride)
            .skip(top as usize)
            .take(h as usize)
            .enumerate()
        {
            let y = y as i32;
            let dy = (r - y).max(y - h + 1 + r).max(0);
            let inset = if dy == 0 {
                0
            } else {
                r - ((r * r - dy * dy) as f32).sqrt() as i32
            };
            let trim = inset as usize * 3;
            if let Some(span) = row.get_mut(start + trim..end - trim) {
                for (x, pixel) in span.chunks_exact_mut(3).enumerate() {
                    pixel.copy_from_slice(&paint(x as i32 + inset, y).0);
                }
            }
        }
    }

    fn text(&mut self, x: i32, y: i32, size: f32, ink: Color, text: &str) {
        let Some(font) = self.font else {
            let width = ((text.chars().count() as f32 * size * 0.52) as i32).clamp(16, 260);
            let height = (size * 0.55).max(4.0) as i32;
            self.block(Rect(x, y - height, width, height), height / 2, |_, _| ink);
            return;
        };
        let cm = font.charmap();
        let metrics = font.glyph_metrics(&[]).scale(size);
        let mut scaler = self.scale.builder(font).size(size).build();
        let mut pen = x as f32;
        for c in text.chars() {
            let id = cm.map(c);
            if let Some(g) = Render::new(&[Source::Outline]).render(&mut scaler, id) {
                let p = g.placement;
                for (line, row) in g.data.chunks(p.width.max(1) as usize).enumerate() {
                    for (column, &a) in row.iter().enumerate() {
                        let px = pen.round() as i32 + p.left + column as i32;
                        let py = y - p.top + line as i32;
                        if let Some(pixel) = self.pixels.get_pixel_mut_checked(px as u32, py as u32)
                        {
                            *pixel = mix(*pixel, ink, u32::from(a));
                        }
                    }
                }
            }
            pen += metrics.advance_width(id);
        }
    }

    fn scene(&mut self, rect: Rect, n: i32, r: i32, hero: bool) {
        let Rect(_, _, w, h) = rect;
        let (sky, horizon, base) = match n % 6 {
            0 => ([38, 35, 99], [253, 139, 95], [25, 18, 53]),
            1 => ([2, 62, 90], [99, 230, 197], [7, 23, 55]),
            2 => ([140, 41, 66], [255, 201, 117], [61, 14, 49]),
            3 => ([23, 55, 143], [197, 162, 245], [35, 17, 73]),
            4 => ([31, 55, 49], [219, 227, 145], [9, 41, 45]),
            _ => ([79, 30, 95], [253, 149, 181], [45, 23, 72]),
        };
        let sun_x = if hero {
            w * 74 / 100
        } else {
            w * (35 + 13 * (n % 4)) / 100
        };
        let sun_y = h * (26 + n % 3 * 6) / 100;
        let rad = w.min(h) / 6;
        let ridge = |x: i32, freq: i32| {
            let u = x * freq / w + n * 91;
            ((u % 200 - 100).abs() * 26
                + (u * 3 % 160 - 80).abs() * 8
                + (u * 5 % 116 - 58).abs() * 6)
                * h
                / 10000
        };
        // Ridge height depends on the column only. Bound the scratch buffer to the panel.
        let layers: Vec<_> = (0..w)
            .map(|x| {
                [(0, 327), (1, 512), (2, 236)].map(|(j, f)| {
                    let e = h * (65 + j * 14) / 100 - ridge(x + j * w / 3, f);
                    if n == 4 {
                        h * (42 + j * 18) / 100 + (x / (8 + j * 5) * 59 + j * 13) % (h / 6)
                    } else {
                        e
                    }
                })
            })
            .collect();
        self.block(rect, r, |x, y| {
            let t = (y * 370 / h).min(255) as u32;
            let mut tone = mix(Rgb(sky), Rgb(horizon), t);
            let dx = x - sun_x;
            let dy = y - sun_y;
            if dx * dx + dy * dy <= rad * rad {
                tone = mix(
                    Rgb([255, 250, 208]),
                    Rgb(horizon),
                    ((dy + rad) * 85 / rad.max(1)) as u32,
                );
            } else if (x * 1247 + y * 5323 + x * y + 13 * n) % 991 < 2 && y < h / 3 {
                tone = mix(tone, Rgb([255, 255, 255]), 190);
            }
            if let Some(&[far, middle, near]) = layers.get(x as usize) {
                let depth = if y > near {
                    Some((235, near))
                } else if y > middle {
                    Some((160, middle))
                } else if y > far {
                    Some((85, far))
                } else {
                    None
                };
                if let Some((shade, edge)) = depth {
                    tone = mix(
                        Rgb(horizon),
                        Rgb(base),
                        (shade + (y - edge) * 70 / h) as u32,
                    );
                    if n == 4 && y > edge + 4 && x % 7 < 2 && y % 9 < 3 && (x / 7 + y / 9) % 3 != 0
                    {
                        tone = mix(tone, Rgb(horizon), 145);
                    }
                }
            }
            if hero {
                tone = mix(tone, Rgb(base), (240 - x * 308 / w).max(0) as u32);
            }
            tone
        });
    }

    fn page(
        &mut self,
        x: i32,
        w: i32,
        page: crate::regions::Page,
        colors: [Color; 4],
        radius: i32,
    ) {
        use crate::regions::{Align, Block, Header};
        let [bg, panel, fg, accent] = colors;
        let (wide, side) = page.tracks(w as f32 / 16.);
        let split = wide && page.header == Header::Compact;
        let lead = if split { (side * 16.) as i32 } else { w - 56 };
        let left = x + 28;
        let top = 88;
        let height = if split { 660 } else { 200 };
        if page.banner {
            self.scene(Rect(left, top, lead, height), 0, 16, true);
        } else {
            self.block(Rect(left, top, lead, height), 16, |_, _| panel);
        }
        if split {
            self.scene(Rect(left + 30, top + 30, lead - 60, 310), 0, radius, false);
        }
        let line = if split { top + 390 } else { top + 119 };
        let anchor = match page.align {
            Align::Start => left + 26,
            Align::Center => left + lead / 2 - 85,
            Align::End => left + lead - 194,
        };
        let ink = if page.banner {
            Rgb([255, 255, 255])
        } else {
            fg
        };
        if page.banner {
            self.block(Rect(anchor - 12, line - 48, 189, 67), 10, |_, _| {
                Rgb([28, 23, 44])
            });
        }
        self.text(anchor, line, 39., ink, "Solstice");
        self.block(Rect(anchor, line + 32, 135, 34), 17, |_, _| accent);
        let offset = if split { lead + 18 } else { 0 };
        let width = w - 56 - offset;
        let col = left + offset;
        for (i, item) in page.regions.iter().filter(|r| !r.hidden).enumerate() {
            let y = if split { top } else { 308 } + i as i32 * 111;
            self.block(Rect(col, y, width, 98), radius, |_, _| panel);
            let (title, note) = match item.block {
                Block::Information => ("Overview", "Studio North   /   Adventure   /   2026"),
                Block::Media => ("Media", ""),
                Block::Achievements => ("Achievements", "12 / 24"),
                Block::Extensions => ("Extras", "Summit routes   /   3 trails"),
            };
            self.text(col + 24, y + 40, 22., fg, title);
            self.text(col + 24, y + 73, 18., mix(bg, fg, 216), note);
            if item.block == Block::Media {
                let tile = (width - 176) / 4;
                for j in 0..4 {
                    self.scene(
                        Rect(col + 150 + j * tile, y + 12, tile - 9, 74),
                        j + 1,
                        radius,
                        false,
                    );
                }
            }
        }
    }

    fn panel(&mut self, x: i32, w: i32, m: &PackManifest, tv: bool) -> Result<()> {
        let s = super::Sample::resolve(m, tv)?;
        let color = |raw: &str| -> Result<Color> {
            let (r, g, b, _) = parse_hex_rgba(raw)?;
            Ok(Rgb([r, g, b]))
        };
        let (bg, panel, fg, accent) = (
            color(&s.bg)?,
            color(&s.panel)?,
            color(&s.text)?,
            color(&s.accent)?,
        );
        let muted = mix(bg, fg, 178);
        let d = m.desktop.as_ref();
        let b = m.bigpicture.as_ref();
        let covers = b.and_then(|b| b.covers.as_ref());
        let radius = s.radius as i32;
        let stride = self.pixels.width() as usize * 3;
        for row in self.pixels.as_mut().chunks_exact_mut(stride) {
            if let Some(area) = row.get_mut(x as usize * 3..(x + w) as usize * 3) {
                if let Some(first) = area.first_chunk_mut::<3>() {
                    *first = bg.0;
                }
                let mut used = 3;
                while used < area.len() {
                    let count = used.min(area.len() - used);
                    area.copy_within(..count, used);
                    used += count;
                }
            }
        }
        self.block(Rect(x + 28, 30, 16, 22), 8, |_, _| accent);
        self.text(x + 56, 49, 24., fg, "Irori");
        self.text(
            x + 124,
            48,
            17.,
            muted,
            if tv { "Big Screen" } else { "Desktop" },
        );
        for (i, c) in [panel, fg, accent].into_iter().enumerate() {
            self.block(Rect(x + w - 110 + 30 * i as i32, 31, 21, 21), 11, |_, _| c);
        }
        if !tv && let Some(page) = d.and_then(|d| crate::regions::Page::read(d).ok().flatten()) {
            self.page(x, w, page, [bg, panel, fg, accent], radius);
            return Ok(());
        }
        let home = tv
            .then(|| b.and_then(|b| crate::regions::Home::read(b).ok().flatten()))
            .flatten();
        let rail = if tv {
            0
        } else {
            match d.and_then(|d| d.sidebar.as_ref()?.style.as_deref()) {
                Some("compact") => 56,
                Some("wide") => 88,
                _ => 68,
            }
        };
        let left = x + 28 + rail;
        let width = w - 56 - rail;
        if !tv {
            self.block(Rect(x + 16, 88, rail - 14, 672), 14, |_, _| panel);
            for i in 0..5 {
                let y = 118 + i * 60;
                let mid = x + 9 + rail / 2;
                let tone = if i == 0 { accent } else { muted };
                for j in 0..4 {
                    self.block(
                        Rect(mid - 10 + 12 * (j % 2), y + 12 * (j / 2), 8, 8),
                        2,
                        |_, _| tone,
                    );
                }
            }
        }
        let compact = tv
            && b.and_then(|b| b.layout_preset.as_deref())
                .is_some_and(|l| matches!(l, "compact" | "tiles" | "wall"));
        let hero = if tv && !compact {
            match home.map(|h| h.hero) {
                Some(crate::home::Step::Small) => 260,
                Some(crate::home::Step::Large) => 380,
                _ => 340,
            }
        } else {
            226
        };
        self.scene(Rect(left, 88, width, hero), 0, 16, true);
        let white = Rgb([255, 255, 255]);
        self.text(left + 26, hero + 37, 42., white, "Solstice");
        self.text(
            left + 28,
            hero - 26,
            16.,
            Rgb([251, 226, 218]),
            "01   /   ORBIT",
        );
        self.block(Rect(left + 28, hero + 48, 78, 4), 2, |_, _| accent);
        let list = hero + 153;
        let row = home.and_then(|h| h.rows.into_iter().find(|r| !r.hidden));
        use crate::regions::Shelf;
        let label = match row.map(|r| r.shelf) {
            Some(Shelf::Installed) => "Installed",
            Some(Shelf::Collections) => "Collections",
            Some(Shelf::Extensions) => "Extras",
            _ if tv => "Continue",
            _ => "Library",
        };
        self.text(left, list, 26., fg, label);
        let cols = if w > 700 {
            if tv { 7 } else { 6 }
        } else if tv {
            4
        } else {
            3
        };
        let cols = match home.map(|h| h.density) {
            Some(crate::home::Step::Large) => cols - 1,
            Some(crate::home::Step::Small) => (cols + 1).min(7),
            _ => cols,
        };
        let gap = 14;
        let cw = (width + gap) / cols - gap;
        let ch = if tv {
            match covers.and_then(|c| c.shape.as_deref()) {
                Some("landscape") => cw * 9 / 16,
                Some("square") => cw,
                _ => cw * 3 / 2,
            }
            .min(692 - list)
        } else {
            (cw * 3 / 2).min(280)
        };
        let titles = ["Tide", "Cinder", "Iris", "Vale", "Rose", "Dusk", "Echo"];
        for (i, title) in titles.into_iter().take(cols as usize).enumerate() {
            let l = left + (cw + gap) * i as i32;
            let top = list + 25;
            if i == 0 {
                self.block(
                    Rect(l - 5, top - 5, cw + 10, ch + 10),
                    radius + 5,
                    |_, _| accent,
                );
                self.block(Rect(l - 2, top - 2, cw + 4, ch + 4), radius + 2, |_, _| bg);
            }
            self.scene(Rect(l, top, cw, ch), i as i32 + 1, radius, false);
            self.text(l, top + ch + 31, 18. * s.scale, fg, title);
            self.block(Rect(l, top + ch + 48, cw, 4), 2, |_, _| panel);
            self.block(
                Rect(l, top + ch + 48, cw * (2 + i as i32) / 10, 4),
                2,
                |_, _| accent,
            );
        }
        Ok(())
    }
}

pub(super) fn draw(m: &PackManifest, font_bytes: Option<&[u8]>) -> Result<Vec<u8>> {
    let font = font_bytes
        .map(|bytes| FontRef::from_index(bytes, 0).context("parse preview font bytes"))
        .transpose()?;
    let mut p = Paint {
        pixels: RgbImage::new(1280, 800),
        font,
        scale: ScaleContext::new(),
    };
    let width = if m.desktop.is_some() && m.bigpicture.is_some() {
        640
    } else {
        1280
    };
    if m.desktop.is_some() {
        p.panel(0, width, m, false)?;
    }
    if m.bigpicture.is_some() {
        p.panel(1280 - width, width, m, true)?;
    }
    let mut buf = Cursor::new(Vec::new());
    p.pixels.write_to(&mut buf, ImageFormat::Png)?;
    Ok(buf.into_inner())
}
