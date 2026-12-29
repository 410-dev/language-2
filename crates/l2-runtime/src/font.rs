//! Text rendering with TrueType / OpenType fonts for the `game` library (spec 14.18).
//!
//! Glyphs are read from the font file when they are first drawn, so that fonts with tens of
//! thousands of glyphs (Chinese, Japanese, Korean) open at once.

use crate::sys::{handle, tuple, Args, Resource, SysOp};
use crate::value::*;
use std::collections::HashMap;
use std::sync::Arc;

/// A font and the fonts asked for the characters it lacks.
pub struct FontData {
    files: Vec<Arc<Vec<u8>>>,
    /// Drawn glyphs by character and size.
    glyphs: HashMap<(char, u32), Glyph>,
}

#[derive(Clone)]
struct Glyph {
    advance: f32,
    left: i64,
    /// Rows from the baseline up to the top edge.
    top: i64,
    width: usize,
    coverage: Arc<Vec<u8>>,
}

/// Drawn glyphs kept per font.
const CACHE: usize = 8192;

pub(crate) fn call<H: Host>(op: SysOp, a: &Args, h: &mut H) -> Result<Value, H::Err> {
    if op == SysOp::fontNew {
        let bytes = a.bytes(0, h)?;
        if let Err(e) = ttf_parser::Face::parse(&bytes, 0) {
            return Err(h.throw(ExcKind::IllegalArgument, format!("cannot read the font: {}", e)));
        }
        let mut files = vec![Arc::new(bytes)];
        if !a.v(1).is_null() {
            let x = a.handle(1, h)?;
            let r = x.res.borrow();
            if let Resource::Font(f) = &*r {
                files.extend(f.files.iter().cloned());
            }
        }
        return Ok(handle("Font", Resource::Font(Box::new(FontData { files, glyphs: HashMap::new() }))));
    }
    let size = a.v(2).as_f64() as f32;
    if !(1.0..=1000.0).contains(&size) {
        return Err(h.throw(ExcKind::IllegalArgument, format!("font size {} is out of range", size)));
    }
    let x = a.handle(0, h)?;
    let mut r = x.res.borrow_mut();
    let Resource::Font(font) = &mut *r else { return Err(h.throw(ExcKind::IllegalState, "font is closed".into())) };
    let text = a.str(1);
    if op == SysOp::fontMeasure {
        return Ok(Value::Float(FloatTy::F64, font.measure(&text, size) as f64));
    }
    let (w, ht, px) = font.render(&text, size);
    Ok(tuple(vec![Value::i64(w as i64), Value::i64(ht as i64), Value::bytes(px)]))
}

impl FontData {
    /// Makes sure that every character of `text` is in the cache.
    fn load(&mut self, text: &str, size: f32) {
        if self.glyphs.len() > CACHE {
            self.glyphs.clear();
        }
        let key = size.to_bits();
        let missing: Vec<char> = text.chars().filter(|c| *c != '\n' && !self.glyphs.contains_key(&(*c, key))).collect();
        if missing.is_empty() {
            return;
        }
        let faces: Vec<ttf_parser::Face> = self.files.iter().filter_map(|f| ttf_parser::Face::parse(f, 0).ok()).collect();
        for c in missing {
            let found = faces.iter().find_map(|f| f.glyph_index(c).filter(|g| g.0 != 0).map(|g| (f, g)));
            let (face, id) = found.unwrap_or((&faces[0], ttf_parser::GlyphId(0)));
            self.glyphs.insert((c, key), draw_glyph(face, id, size));
        }
    }

    fn measure(&mut self, text: &str, size: f32) -> f32 {
        self.load(text, size);
        let key = size.to_bits();
        text.split('\n').map(|l| l.chars().map(|c| self.glyphs[&(c, key)].advance).sum::<f32>()).fold(0.0, f32::max)
    }

    /// White text on a transparent background: width, height and RGBA pixels.
    fn render(&mut self, text: &str, size: f32) -> (usize, usize, Vec<u8>) {
        self.load(text, size);
        // the lines are as high as the main font's, whatever fonts the characters come from
        let (ascent, line) = match ttf_parser::Face::parse(&self.files[0], 0) {
            Ok(f) => {
                let k = size / f.units_per_em() as f32;
                (f.ascender() as f32 * k, ((f.ascender() as f32 - f.descender() as f32 + f.line_gap() as f32) * k).max(1.0))
            }
            Err(_) => (size, size * 1.2),
        };
        let key = size.to_bits();
        let mut placed = Vec::new();
        let mut width = 1f32;
        let mut rows = 0;
        for (row, l) in text.split('\n').enumerate() {
            rows = row + 1;
            let mut x = 0f32;
            for c in l.chars() {
                let g = &self.glyphs[&(c, key)];
                let gx = x.round() as i64 + g.left;
                let gy = (row as f32 * line + ascent).round() as i64 - g.top;
                x += g.advance;
                width = width.max((gx + g.width as i64) as f32).max(x);
                if g.width > 0 {
                    placed.push((gx, gy, g.width, g.coverage.clone()));
                }
            }
        }
        let (w, h) = (width.ceil() as usize + 1, (rows as f32 * line).ceil() as usize);
        let mut px = vec![0u8; w * h * 4];
        px.chunks_exact_mut(4).for_each(|p| p[..3].fill(255));
        for (gx, gy, gw, coverage) in placed {
            for (i, &cov) in coverage.iter().enumerate() {
                let (x, y) = (gx + (i % gw) as i64, gy + (i / gw) as i64);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    let p = &mut px[(y as usize * w + x as usize) * 4 + 3];
                    *p = (*p).max(cov);
                }
            }
        }
        (w, h, px)
    }
}

/// Collects a glyph's outline as straight lines in pixels, y downwards.
struct Outline {
    k: f32,
    dx: f32,
    dy: f32,
    start: (f32, f32),
    at: (f32, f32),
    lines: Vec<((f32, f32), (f32, f32))>,
}

impl Outline {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.k + self.dx, self.dy - y * self.k)
    }
    fn to(&mut self, p: (f32, f32)) {
        self.lines.push((self.at, p));
        self.at = p;
    }
    /// The curve `f` (t from 0 to 1) whose control polygon is `length` pixels long.
    fn curve(&mut self, length: f32, f: impl Fn(f32) -> (f32, f32)) {
        let n = (length.sqrt() * 1.5).ceil().clamp(2.0, 40.0) as usize;
        for i in 1..=n {
            self.to(f(i as f32 / n as f32));
        }
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.start = self.at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to(self.point(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at, self.point(x1, y1), self.point(x, y));
        self.curve(dist(a, b) + dist(b, c), |t| {
            let u = 1.0 - t;
            let m = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
            (m(a.0, b.0, c.0), m(a.1, b.1, c.1))
        });
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.at, self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.curve(dist(a, b) + dist(b, c) + dist(c, d), |t| {
            let u = 1.0 - t;
            let m = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            (m(a.0, b.0, c.0, d.0), m(a.1, b.1, c.1, d.1))
        });
    }
    fn close(&mut self) {
        if self.at != self.start {
            self.to(self.start);
        }
    }
}

fn draw_glyph(face: &ttf_parser::Face, id: ttf_parser::GlyphId, size: f32) -> Glyph {
    let k = size / face.units_per_em() as f32;
    let advance = face.glyph_hor_advance(id).unwrap_or(0) as f32 * k;
    let empty = Glyph { advance, left: 0, top: 0, width: 0, coverage: Arc::new(Vec::new()) };
    let mut o = Outline { k, dx: 0.0, dy: 0.0, start: (0.0, 0.0), at: (0.0, 0.0), lines: Vec::new() };
    if face.outline_glyph(id, &mut o).is_none() || o.lines.is_empty() {
        return empty;
    }
    let ends = || o.lines.iter().flat_map(|l| [l.0, l.1]);
    let (x0, x1) = ends().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.0), m.1.max(p.0)));
    let (y0, y1) = ends().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
    let (left, top) = (x0.floor(), y0.floor());
    let (w, h) = ((x1.ceil() - left) as usize, (y1.ceil() - top) as usize);
    if w == 0 || h == 0 || w * h > 16_000_000 {
        return empty;
    }
    let mut cells = vec![0f32; w * h + 2];
    for ((ax, ay), (bx, by)) in o.lines {
        add_line(&mut cells, w, h, (ax - left, ay - top), (bx - left, by - top));
    }
    let mut sum = 0f32;
    let coverage = cells[..w * h]
        .iter()
        .map(|c| {
            sum += c;
            (sum.abs().min(1.0) * 255.0).round() as u8
        })
        .collect();
    Glyph { advance, left: left as i64, top: -top as i64, width: w, coverage: Arc::new(coverage) }
}

/// Adds the signed area to the right of a line: the running sum over a row is the coverage.
fn add_line(cells: &mut [f32], w: usize, h: usize, a: (f32, f32), b: (f32, f32)) {
    if a.1 == b.1 {
        return;
    }
    let (dir, a, b) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (b.0 - a.0) / (b.1 - a.1);
    let mut x = a.0;
    for y in a.1.max(0.0) as usize..h.min(b.1.ceil() as usize) {
        let row = y * w;
        let dy = ((y + 1) as f32).min(b.1) - (y as f32).max(a.1);
        let next = x + slope * dy;
        let d = dy * dir;
        let (l, r) = if x < next { (x, next) } else { (next, x) };
        let (l, r) = (l.clamp(0.0, w as f32), r.clamp(0.0, w as f32));
        let first = l.floor();
        let i = first as usize;
        let end = r.ceil();
        if end as usize <= i + 1 {
            let mid = 0.5 * (l + r) - first;
            cells[row + i] += d - d * mid;
            cells[row + i + 1] += d * mid;
        } else {
            let s = 1.0 / (r - l);
            let f0 = l - first;
            let a0 = 0.5 * s * (1.0 - f0) * (1.0 - f0);
            let f1 = r - end + 1.0;
            let am = 0.5 * s * f1 * f1;
            let n = end as usize;
            cells[row + i] += d * a0;
            if n == i + 2 {
                cells[row + i + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - f0);
                cells[row + i + 1] += d * (a1 - a0);
                for c in &mut cells[row + i + 2..row + n - 1] {
                    *c += d * s;
                }
                let a2 = a1 + (n - i - 3) as f32 * s;
                cells[row + n - 1] += d * (1.0 - a2 - am);
            }
            cells[row + n] += d * am;
        }
        x = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_a_square() {
        // 1.5 x 2 pixels from (0.5, 0)
        let mut cells = vec![0f32; 3 * 2 + 2];
        for (a, b) in [((0.5, 0.0), (0.5, 2.0)), ((0.5, 2.0), (2.0, 2.0)), ((2.0, 2.0), (2.0, 0.0)), ((2.0, 0.0), (0.5, 0.0))] {
            add_line(&mut cells, 3, 2, a, b);
        }
        let mut sum = 0f32;
        let rows: Vec<f32> = cells[..6].iter().map(|c| {
            sum += c;
            sum.abs()
        }).collect();
        assert_eq!(rows, [0.5, 1.0, 0.0, 0.5, 1.0, 0.0]);
    }
}
