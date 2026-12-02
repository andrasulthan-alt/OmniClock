//! Dot-matrix drawing for the home-screen widgets: the time in the Doto font and the
//! analog dial with a ring of dots. The result is a plain pixel buffer that Android
//! turns into a bitmap, so it also works on launchers that ignore app fonts.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

/// Doto (SIL Open Font License 1.1), weight 800 with round dots.
pub static DOTO: &[u8] = include_bytes!("../../assets/doto.ttf");

/// Pixels as 0xAARRGGBB (not premultiplied), row by row, the format of
/// Android's `Bitmap.createBitmap(int[], w, h, ARGB_8888)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub argb: Vec<u32>,
}

/// Premultiplied float canvas used while drawing.
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![[0.0; 4]; w * h],
        }
    }

    /// Paint `color` (0xAARRGGBB) at (x, y) with coverage 0..1, source-over.
    fn blend(&mut self, x: usize, y: usize, color: u32, coverage: f32) {
        if x >= self.w || y >= self.h || coverage <= 0.0 {
            return;
        }
        let a = ((color >> 24) & 0xff) as f32 / 255.0 * coverage.min(1.0);
        let r = ((color >> 16) & 0xff) as f32 / 255.0 * a;
        let g = ((color >> 8) & 0xff) as f32 / 255.0 * a;
        let b = (color & 0xff) as f32 / 255.0 * a;
        let p = &mut self.px[y * self.w + x];
        let k = 1.0 - a;
        *p = [r + p[0] * k, g + p[1] * k, b + p[2] * k, a + p[3] * k];
    }

    fn into_image(self) -> Image {
        let argb = self
            .px
            .iter()
            .map(|p| {
                let a = p[3].clamp(0.0, 1.0);
                if a <= 0.0 {
                    return 0;
                }
                let c = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                ((a * 255.0 + 0.5) as u32) << 24 | c(p[0]) << 16 | c(p[1]) << 8 | c(p[2])
            })
            .collect();
        Image {
            width: self.w as u32,
            height: self.h as u32,
            argb,
        }
    }
}

/// Draw `text` in dot-matrix digits, `height_px` tall (the height of a digit).
/// `color` is used up to character index `accent_from`, `accent` after it
/// (pass `text.chars().count()` for one color).
pub fn render_text(
    text: &str,
    height_px: f32,
    color: u32,
    accent_from: usize,
    accent: u32,
) -> Image {
    let font = FontRef::try_from_slice(DOTO).expect("Doto font is valid");
    let height_px = height_px.clamp(8.0, 600.0);
    // Scale so that the digit "0" is height_px tall.
    let unit = font.as_scaled(PxScale::from(100.0));
    let zero = unit
        .outline_glyph(unit.scaled_glyph('0'))
        .map(|g| g.px_bounds().height())
        .unwrap_or(70.0);
    let scale = PxScale::from(100.0 * height_px / zero.max(1.0));
    let sf = font.as_scaled(scale);

    let pad = (height_px * 0.06).ceil();
    let mut x = pad;
    let mut placed = Vec::new();
    let mut prev = None;
    for (i, ch) in text.chars().enumerate() {
        let id = sf.glyph_id(ch);
        if let Some(p) = prev {
            x += sf.kern(p, id);
        }
        placed.push((i, id, x));
        x += sf.h_advance(id);
        prev = Some(id);
    }
    // Vertical extent of what is drawn (some glyphs, like the colon, reach below the digits).
    let (mut top, mut bottom) = (-height_px, 0.0f32);
    for &(_, id, gx) in &placed {
        if let Some(o) =
            font.outline_glyph(id.with_scale_and_position(scale, ab_glyph::point(gx, 0.0)))
        {
            let b = o.px_bounds();
            top = top.min(b.min.y);
            bottom = bottom.max(b.max.y);
        }
    }
    let width = (x + pad).ceil().max(1.0) as usize;
    let height = (bottom - top + pad * 2.0).ceil() as usize;
    let baseline = (pad - top).round();
    let mut canvas = Canvas::new(width, height);
    for (i, id, gx) in placed {
        let c = if i < accent_from { color } else { accent };
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(gx, baseline));
        if let Some(outline) = font.outline_glyph(glyph) {
            let b = outline.px_bounds();
            outline.draw(|px, py, cov| {
                let (xx, yy) = (b.min.x as i32 + px as i32, b.min.y as i32 + py as i32);
                if xx >= 0 && yy >= 0 {
                    canvas.blend(xx as usize, yy as usize, c, cov);
                }
            });
        }
    }
    canvas.into_image()
}

fn disc(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32) {
    let (x0, x1) = (
        (cx - r - 1.0).floor().max(0.0) as usize,
        (cx + r + 1.0).ceil() as usize,
    );
    let (y0, y1) = (
        (cy - r - 1.0).floor().max(0.0) as usize,
        (cy + r + 1.0).ceil() as usize,
    );
    for y in y0..=y1.min(c.h.saturating_sub(1)) {
        for x in x0..=x1.min(c.w.saturating_sub(1)) {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            c.blend(x, y, color, (r - d + 0.5).clamp(0.0, 1.0));
        }
    }
}

fn line(c: &mut Canvas, (ax, ay): (f32, f32), (bx, by): (f32, f32), width: f32, color: u32) {
    let r = width / 2.0;
    let (x0, x1) = (
        (ax.min(bx) - r - 1.0).max(0.0) as usize,
        (ax.max(bx) + r + 1.0) as usize,
    );
    let (y0, y1) = (
        (ay.min(by) - r - 1.0).max(0.0) as usize,
        (ay.max(by) + r + 1.0) as usize,
    );
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for y in y0..=y1.min(c.h.saturating_sub(1)) {
        for x in x0..=x1.min(c.w.saturating_sub(1)) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            let d = ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt();
            c.blend(x, y, color, (r - d + 0.5).clamp(0.0, 1.0));
        }
    }
}

/// The analog widget: a ring of 60 dots (bigger at 12, 3, 6, 9; brighter every 5
/// minutes) with the hour and minute hands in `hand`.
pub fn render_analog(size_px: u32, hour: u32, minute: u32, dots: u32, hand: u32) -> Image {
    let size = size_px.clamp(48, 1024) as usize;
    let mut c = Canvas::new(size, size);
    let s = size as f32 / 108.0; // drawn on the same 108-unit grid as the app icon
    let (cx, cy) = (size as f32 / 2.0, size as f32 / 2.0);
    let ring = 44.0 * s;
    let dim = (dots & 0x00ff_ffff) | ((((dots >> 24) & 0xff) * 140 / 255) << 24);
    for i in 0..60 {
        let a = i as f32 * std::f32::consts::TAU / 60.0;
        let (x, y) = (cx + ring * a.sin(), cy - ring * a.cos());
        let (r, col) = if i % 15 == 0 {
            (3.4 * s, dots)
        } else if i % 5 == 0 {
            (2.2 * s, dots)
        } else {
            (1.5 * s, dim)
        };
        disc(&mut c, x, y, r, col);
    }
    let hand_at = |deg: f32, len: f32| {
        let a = deg.to_radians();
        (cx + len * s * a.sin(), cy - len * s * a.cos())
    };
    let (h, m) = ((hour % 12) as f32, (minute % 60) as f32);
    line(
        &mut c,
        (cx, cy),
        hand_at(h * 30.0 + m * 0.5, 22.0),
        4.2 * s,
        hand,
    );
    line(&mut c, (cx, cy), hand_at(m * 6.0, 34.0), 2.8 * s, hand);
    disc(&mut c, cx, cy, 3.6 * s, hand);
    c.into_image()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_has_both_colors() {
        let img = render_text("13:41", 60.0, 0xffffffff, 3, 0xffe8302e);
        assert!(img.width > img.height);
        assert_eq!(img.argb.len(), (img.width * img.height) as usize);
        let opaque: Vec<u32> = img
            .argb
            .iter()
            .copied()
            .filter(|p| p >> 24 == 0xff)
            .collect();
        assert!(opaque.contains(&0xffffffff));
        assert!(opaque.contains(&0xffe8302e));
        // Left half is white digits, right side has red ones.
        let left_red =
            (0..img.height as usize).any(|y| img.argb[y * img.width as usize + 2] == 0xffe8302e);
        assert!(!left_red);
    }

    #[test]
    fn analog_draws_hands_in_red() {
        let img = render_analog(216, 3, 0, 0xffffffff, 0xffe8302e);
        let w = img.width as usize;
        // Minute hand at 12 o'clock: straight up from the center.
        assert_eq!(img.argb[(108 - 40) * w + 108] >> 24, 0xff);
        assert_eq!(img.argb[(108 - 40) * w + 108] & 0xffffff, 0xe8302e);
        // Hour hand at 3 o'clock: to the right.
        assert_eq!(img.argb[108 * w + 108 + 30] & 0xffffff, 0xe8302e);
        // Corner stays transparent.
        assert_eq!(img.argb[0], 0);
    }
}
