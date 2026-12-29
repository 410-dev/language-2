//! Text rendering with TrueType / OpenType fonts for the `game` library (spec 14.18).

use crate::sys::{handle, tuple, Args, Resource, SysOp};
use crate::value::*;

pub(crate) fn call<H: Host>(op: SysOp, a: &Args, h: &mut H) -> Result<Value, H::Err> {
    if op == SysOp::fontNew {
        let bytes = a.bytes(0, h)?;
        return match fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()) {
            Ok(f) => Ok(handle("Font", Resource::Font(Box::new(f)))),
            Err(e) => Err(h.throw(ExcKind::IllegalArgument, format!("cannot read the font: {}", e))),
        };
    }
    let size = a.v(2).as_f64() as f32;
    if !(1.0..=1000.0).contains(&size) {
        return Err(h.throw(ExcKind::IllegalArgument, format!("font size {} is out of range", size)));
    }
    let x = a.handle(0, h)?;
    let r = x.res.borrow();
    let Resource::Font(font) = &*r else { return Err(h.throw(ExcKind::IllegalState, "font is closed".into())) };
    let (w, ht, px) = render(font, &a.str(1), size);
    Ok(tuple(vec![Value::i64(w as i64), Value::i64(ht as i64), Value::bytes(px)]))
}

/// White text on a transparent background: width, height and RGBA pixels.
fn render(font: &fontdue::Font, text: &str, size: f32) -> (usize, usize, Vec<u8>) {
    let (ascent, line) = match font.horizontal_line_metrics(size) {
        Some(m) => (m.ascent, m.new_line_size.max(1.0)),
        None => (size, size * 1.2),
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let mut glyphs = Vec::new();
    let mut width = 1f32;
    for (row, l) in lines.iter().enumerate() {
        let mut x = 0f32;
        let mut prev = None;
        for c in l.chars() {
            if let Some(p) = prev {
                x += font.horizontal_kern(p, c, size).unwrap_or(0.0);
            }
            prev = Some(c);
            let (m, bitmap) = font.rasterize(c, size);
            let gx = (x + m.xmin as f32).round() as i64;
            let gy = (row as f32 * line + ascent - m.ymin as f32 - m.height as f32).round() as i64;
            width = width.max(x + m.xmin as f32 + m.width as f32).max(x + m.advance_width);
            x += m.advance_width;
            glyphs.push((gx, gy, m.width, bitmap));
        }
    }
    let (w, h) = (width.ceil() as usize + 1, (lines.len() as f32 * line).ceil() as usize);
    let mut px = vec![0u8; w * h * 4];
    px.chunks_exact_mut(4).for_each(|p| p[..3].fill(255));
    for (gx, gy, gw, bitmap) in glyphs {
        for (i, &cov) in bitmap.iter().enumerate() {
            let (x, y) = (gx + (i % gw) as i64, gy + (i / gw) as i64);
            if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                let p = &mut px[(y as usize * w + x as usize) * 4 + 3];
                *p = (*p).max(cov);
            }
        }
    }
    (w, h, px)
}
