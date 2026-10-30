//! Straighten a slightly rotated scan before reading it.
//!
//! Carmenta's detector cuts each text line out as an axis-aligned box. On a page scanned a couple
//! of degrees off square, a long line climbs or falls by more than its own height across the
//! page, so its box takes in the lines above and below and the recogniser reads noise: measured on
//! a rendered page, 0.07 % CER square, 0.7 % at 1°, 93 % at 2° (bench/results/pdfcraft-ocr-*).
//! So the page's skew is measured first, from the ink of a small copy (the angle at which the ink's
//! row profile is sharpest), and a page more than [`MIN_DEGREES`] off is turned back before it is
//! read. Words found on the straightened page are mapped onto the page as given by [`Skew::back`].

/// Below this the page is read as it is: no resampling, so a square scan reads exactly as before.
pub const MIN_DEGREES: f32 = 0.2;
/// The widest skew looked for, either way.
const MAX_DEGREES: f32 = 8.0;
/// The small copy the angle is measured on: about this many pixels across.
const THUMB: usize = 1000;

/// A rotation about the image centres: a point `q` of the straightened image is the point
/// `centre + M (q - straight_centre)` of the original, `M` the rotation by `angle` (radians,
/// clockwise on screen, y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skew {
    pub angle: f32,
    pub centre: [f32; 2],
    pub straight_centre: [f32; 2],
}

impl Skew {
    /// The point of the original image that `q` of the straightened image shows.
    pub fn back(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.sin_cos();
        let (dx, dy) = (x - self.straight_centre[0], y - self.straight_centre[1]);
        [self.centre[0] + c * dx - s * dy, self.centre[1] + s * dx + c * dy]
    }
}

/// The page's skew in radians (positive when its lines fall to the right), when it is at least
/// [`MIN_DEGREES`] and the ink says so clearly; `None` for a square, blank or unclear page.
pub fn measure(pixels: &[u8], width: usize, height: usize, bpp: usize) -> Option<f32> {
    if width == 0 || height == 0 || bpp == 0 || pixels.len() < width * height * bpp {
        return None;
    }
    // A small grey copy, each cell the most distant-from-paper luma of its block (thin strokes
    // survive the shrinking; light-on-dark pages work too).
    let f = width.div_ceil(THUMB).max(1);
    let (tw, th) = (width.div_ceil(f), height.div_ceil(f));
    let luma = |i: usize| -> i32 {
        match pixels.get(i * bpp..i * bpp + bpp) {
            Some([g]) => i32::from(*g),
            Some([r, g, b, ..]) => (i32::from(*r) * 77 + i32::from(*g) * 150 + i32::from(*b) * 29) >> 8,
            _ => 255,
        }
    };
    // Paper level: the median of a sparse sample.
    let mut sample: Vec<i32> = (0..width * height).step_by(97).map(luma).collect();
    sample.sort_unstable();
    let paper = sample.get(sample.len() / 2).copied().unwrap_or(255);
    let mut dev = vec![0u8; tw * th];
    for y in 0..height {
        let row = (y / f) * tw;
        for x in 0..width {
            let d = (luma(y * width + x) - paper).unsigned_abs().min(255) as u8;
            if let Some(cell) = dev.get_mut(row + x / f)
                && d > *cell
            {
                *cell = d;
            }
        }
    }
    let mut sorted = dev.clone();
    sorted.sort_unstable();
    let top = u32::from(sorted.get(sorted.len() - sorted.len() / 200 - 1).copied().unwrap_or(0));
    let thr = (top / 2).max(32);
    let ink: Vec<(f32, f32)> =
        dev.iter().enumerate().filter(|(_, d)| u32::from(**d) >= thr).map(|(i, _)| ((i % tw) as f32, (i / tw) as f32)).collect();
    // Too little ink to tell (a blank page, a page number), or so much it is a picture.
    if ink.len() < 200 || ink.len() * 3 > tw * th {
        return None;
    }
    let score = |deg: f32| -> f64 {
        let t = deg.to_radians().tan();
        let span = th as f32 + tw as f32 * t.abs() + 2.0;
        let off = tw as f32 * t.abs() + 1.0;
        let mut rows = vec![0u32; span as usize + 1];
        for &(x, y) in &ink {
            if let Some(r) = rows.get_mut((y - x * t + off) as usize) {
                *r += 1;
            }
        }
        rows.iter().map(|&n| f64::from(n) * f64::from(n)).sum()
    };
    let best = |from: f32, to: f32, step: f32| -> (f32, f64) {
        let n = ((to - from) / step).round() as i32;
        (0..=n).map(|i| from + i as f32 * step).map(|a| (a, score(a))).fold((0.0, f64::MIN), |b, c| if c.1 > b.1 { c } else { b })
    };
    let (coarse, _) = best(-MAX_DEGREES, MAX_DEGREES, 0.2);
    let (deg, peak) = best(coarse - 0.2, coarse + 0.2, 0.02);
    // The sharpest profile must stand out from the square one, or the page has no clear lines.
    if deg.abs() < MIN_DEGREES || peak < score(0.0) * 1.05 {
        return None;
    }
    Some(deg.to_radians())
}

/// The page turned back by `angle` (from [`measure`]) on a canvas large enough to keep every
/// corner, the uncovered corners filled with the paper's colour; and the mapping back.
pub fn straighten(pixels: &[u8], width: usize, height: usize, bpp: usize, angle: f32) -> (Vec<u8>, usize, usize, Skew) {
    let (s, c) = angle.sin_cos();
    let (w, h) = (width as f32, height as f32);
    let nw = (w * c.abs() + h * s.abs()).ceil() as usize;
    let nh = (w * s.abs() + h * c.abs()).ceil() as usize;
    let skew = Skew { angle, centre: [w / 2.0, h / 2.0], straight_centre: [nw as f32 / 2.0, nh as f32 / 2.0] };
    // Paper: the colour of the top-left pixel (a scan's margin).
    let mut fill = vec![255u8; bpp];
    if let Some(px) = pixels.get(..bpp) {
        fill.copy_from_slice(px);
    }
    if bpp == 4
        && let Some(a) = fill.get_mut(3)
    {
        *a = 255;
    }
    let mut out = vec![0u8; nw * nh * bpp];
    let at = |x: usize, y: usize| pixels.get((y * width + x) * bpp..(y * width + x + 1) * bpp);
    for (oy, row) in out.chunks_exact_mut(nw * bpp).enumerate() {
        for (ox, px) in row.chunks_exact_mut(bpp).enumerate() {
            let [sx, sy] = skew.back([ox as f32 + 0.5, oy as f32 + 0.5]);
            let (fx, fy) = (sx - 0.5, sy - 0.5);
            if !(fx >= 0.0 && fy >= 0.0 && fx <= w - 1.0 && fy <= h - 1.0) {
                px.copy_from_slice(&fill);
                continue;
            }
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
            let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
            let (Some(p00), Some(p10), Some(p01), Some(p11)) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)) else {
                px.copy_from_slice(&fill);
                continue;
            };
            for (i, v) in px.iter_mut().enumerate() {
                let g = |p: &[u8]| f32::from(p.get(i).copied().unwrap_or(255));
                let top = g(p00) + (g(p10) - g(p00)) * ax;
                let bottom = g(p01) + (g(p11) - g(p01)) * ax;
                *v = (top + (bottom - top) * ay + 0.5) as u8;
            }
        }
    }
    (out, nw, nh, skew)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grey page with dark horizontal bars ("lines of text") turned by `deg`.
    fn page(deg: f32) -> (Vec<u8>, usize, usize) {
        let (w, h) = (1200usize, 1600usize);
        let t = deg.to_radians().tan();
        let mut px = vec![250u8; w * h];
        for y in 0..h {
            for x in 100..1100 {
                // Lines 30 px tall every 70 px, the text broken into "words".
                let yy = y as f32 - (x as f32 - 600.0) * t;
                if yy > 100.0 && yy < 1500.0 && (yy as usize % 70) < 30 && (x / 40) % 4 != 3 {
                    px[y * w + x] = 20;
                }
            }
        }
        (px, w, h)
    }

    #[test]
    fn measures_the_skew_both_ways() {
        for deg in [2.0f32, -2.0, 1.0, 5.0, -0.5] {
            let (px, w, h) = page(deg);
            let got = measure(&px, w, h, 1).map(f32::to_degrees);
            assert!(got.is_some_and(|g| (g - deg).abs() < 0.1), "{deg}: {got:?}");
        }
    }

    #[test]
    fn a_square_or_blank_page_is_left_alone() {
        let (px, w, h) = page(0.0);
        assert_eq!(measure(&px, w, h, 1), None);
        assert_eq!(measure(&vec![255u8; 500 * 700], 500, 700, 1), None);
        assert_eq!(measure(&[], 0, 0, 4), None);
        assert_eq!(measure(&[0, 0], 10, 10, 1), None);
    }

    #[test]
    fn straightening_makes_the_page_square_and_maps_back() {
        let (px, w, h) = page(3.0);
        let angle = measure(&px, w, h, 1).unwrap();
        let (out, nw, nh, skew) = straighten(&px, w, h, 1, angle);
        assert!(nw > w && nh > h);
        let again = measure(&out, nw, nh, 1).map(f32::to_degrees).unwrap_or(0.0);
        assert!(again.abs() < 0.25, "{again}");
        // The centres correspond, and a point maps back to where it came from.
        assert_eq!(skew.back(skew.straight_centre), skew.centre);
        let q = [skew.straight_centre[0] + 100.0, skew.straight_centre[1]];
        let p = skew.back(q);
        assert!((p[1] - skew.centre[1] - 100.0 * angle.sin()).abs() < 1e-3, "{p:?}");
    }
}
