//! Make the widget preview pictures shown in the launcher's widget list.
//! Usage: omniclock-previews <android res/drawable-nodpi folder>

use omniclock_core::dots::{render_analog, render_text, Image};

const INK: u32 = 0xffffffff;
const RED: u32 = 0xffe8302e;
const CARD: u32 = 0xff1b1b1d;

fn save(img: &Image, path: &std::path::Path) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("png header");
    let bytes: Vec<u8> = img
        .argb
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8])
        .collect();
    w.write_image_data(&bytes).expect("png data");
}

/// Put `top` over `bottom` at (x, y), source-over.
fn paste(bottom: &mut Image, top: &Image, x: u32, y: u32) {
    for ty in 0..top.height {
        for tx in 0..top.width {
            let (bx, by) = (x + tx, y + ty);
            if bx >= bottom.width || by >= bottom.height {
                continue;
            }
            let s = top.argb[(ty * top.width + tx) as usize];
            let sa = (s >> 24) as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let d = &mut bottom.argb[(by * bottom.width + bx) as usize];
            let da = (*d >> 24) as f32 / 255.0;
            let oa = sa + da * (1.0 - sa);
            let ch = |shift: u32| {
                let sc = ((s >> shift) & 0xff) as f32;
                let dc = ((*d >> shift) & 0xff) as f32;
                (((sc * sa + dc * da * (1.0 - sa)) / oa.max(1e-6)).round() as u32).min(255)
            };
            *d = ((oa * 255.0).round() as u32) << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
        }
    }
}

fn rounded_card(w: u32, h: u32, r: f32, color: u32) -> Image {
    let mut argb = vec![0u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = px.clamp(r, w as f32 - r);
            let cy = py.clamp(r, h as f32 - r);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let cov = (r - d + 0.5).clamp(0.0, 1.0);
            if cov > 0.0 {
                argb[(y * w + x) as usize] = (((cov * 255.0) as u32) << 24) | (color & 0xffffff);
            }
        }
    }
    Image {
        width: w,
        height: h,
        argb,
    }
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).expect("out dir");

    // Digital: dark backdrop so white digits show in the widget picker.
    let time = render_text("14:49", 150.0, INK, 3, RED);
    let mut card = rounded_card(time.width + 80, time.height + 80, 40.0, 0xff111113);
    paste(&mut card, &time, 40, 40);
    save(&card, &out.join("preview_digital.png"));

    // Vertical
    let h = render_text("14", 130.0, INK, 2, INK);
    let m = render_text("49", 130.0, RED, 0, RED);
    let w = h.width.max(m.width) + 120;
    let mut card = rounded_card(w, h.height + m.height + 90, 56.0, CARD);
    paste(&mut card, &h, (w - h.width) / 2, 45);
    paste(&mut card, &m, (w - m.width) / 2, 45 + h.height);
    save(&card, &out.join("preview_vertical.png"));

    // Analog
    let dial = render_analog(360, 10, 9, INK, RED);
    let mut card = rounded_card(400, 400, 200.0, 0xff111113);
    paste(&mut card, &dial, 20, 20);
    save(&card, &out.join("preview_analog.png"));
}
