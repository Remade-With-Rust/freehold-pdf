//! Word boxes inside a recognised line.
//!
//! Carmenta's document engine reads whole LINES: it returns each line's text and the box its
//! detector cut out, which DBNet's unclip has grown well past the ink (a line's box reaches into
//! the lines above and below it). Search and selection need a box per word, tight around its ink,
//! so this module finds them in the page's own pixels:
//!
//! 1. the line's ink band: the run of inked rows through the middle of the detector's box, with
//!    the small gaps above an `i`'s dot or under an accent bridged;
//! 2. the words: the ink columns of that band, split at the `n - 1` widest gaps for a line read as
//!    `n` words, when those gaps are clearly wider than the gaps between letters;
//! 3. each word's own ink rows, so a box is as tall as its letters ([`crate::text_layer`] relies
//!    on that).
//!
//! When the gaps can't be matched to the words (touching letters, a ragged scan), the whole line
//! becomes one word stretched over the band's ink: search still finds it on the right line and
//! selection covers the right line, only not word by word.

/// How a line's words were boxed (counted by [`crate::Ocr::stats`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// One box per word, from the ink gaps.
    Words,
    /// The words could not be told apart: one box for the whole line.
    Line,
    /// No ink found in the detector's box: the box itself, as one word.
    Box,
}

/// A grey copy of part of the page: `w` × `h` luma values, row-major.
pub struct Region {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Region {
    /// Rows `y0..y1` and columns `x0..x1` of a `width`-pixel-wide image with `bpp` bytes per pixel
    /// (1 grey, 3 RGB, 4 RGBA), as luma. Out-of-range parts are cut off.
    pub fn cut(pixels: &[u8], width: usize, bpp: usize, [x0, y0, x1, y1]: [usize; 4]) -> Region {
        let height = if width == 0 || bpp == 0 { 0 } else { pixels.len() / (width * bpp) };
        let (x1, y1) = (x1.min(width), y1.min(height));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let mut px = Vec::with_capacity(w * h);
        for y in y0..y1 {
            let row = pixels.get((y * width + x0) * bpp..(y * width + x1) * bpp).unwrap_or(&[]);
            px.extend(row.chunks_exact(bpp).map(|p| match p {
                [g] => *g,
                [r, g, b, ..] => ((u32::from(*r) * 77 + u32::from(*g) * 150 + u32::from(*b) * 29) >> 8) as u8,
                _ => 255,
            }));
        }
        if px.len() != w * h {
            return Region { w: 0, h: 0, px: Vec::new() };
        }
        Region { w, h, px }
    }
}

/// Ink: pixels far enough from the region's background (its median), dark on light or light on
/// dark. The threshold follows the region's contrast, so grey text on a grey page still counts.
fn ink_mask(r: &Region) -> Vec<bool> {
    let mut hist = [0usize; 256];
    for &v in &r.px {
        hist[usize::from(v)] += 1;
    }
    let n = r.px.len();
    let mut acc = 0;
    let bg = hist
        .iter()
        .position(|&c| {
            acc += c;
            acc * 2 >= n
        })
        .unwrap_or(255) as i32;
    let mut dev = [0usize; 256];
    for &v in &r.px {
        dev[(i32::from(v) - bg).unsigned_abs() as usize] += 1;
    }
    // The 99.9th percentile of the deviation: the contrast of the ink itself, not of noise.
    let mut acc = 0;
    let top = n - n / 1000;
    let p999 = dev
        .iter()
        .position(|&c| {
            acc += c;
            acc >= top.max(1)
        })
        .unwrap_or(255);
    let thr = (p999 * 45 / 100).max(24) as i32;
    r.px.iter().map(|&v| (i32::from(v) - bg).abs() >= thr).collect()
}

/// Runs of `true` in `on`, as half-open ranges.
fn runs(on: impl Iterator<Item = bool>) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    let mut i = 0;
    for v in on {
        match (v, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start {
        out.push((s, i));
    }
    out
}

/// The line's rows: the run of inked rows nearest the middle of the box, joined with runs across
/// gaps under a fifth of its height (an `i`'s dot, an accent, a comma's tail).
fn band(r: &Region, ink: &[bool]) -> Option<(usize, usize)> {
    let min = (r.w / 300).max(2);
    let rows = runs((0..r.h).map(|y| ink.get(y * r.w..(y + 1) * r.w).is_some_and(|row| row.iter().filter(|&&v| v).count() >= min)));
    let mid = r.h / 2;
    let dist = |&(a, b): &(usize, usize)| if mid < a { a - mid } else { mid.saturating_sub(b - 1) };
    let core = rows.iter().enumerate().min_by_key(|(_, run)| dist(run))?.0;
    let (mut a, mut b) = rows.get(core).copied()?;
    let bridge = ((b - a) / 5).max(1);
    let mut i = core;
    while i > 0 {
        let Some(&(pa, pb)) = rows.get(i - 1) else { break };
        if a - pb > bridge || pb - pa > b - a {
            break;
        }
        a = pa;
        i -= 1;
    }
    for &(na, nb) in rows.iter().skip(core + 1) {
        if na - b > bridge || nb - na > b - a {
            break;
        }
        b = nb;
    }
    Some((a, b))
}

/// The rows of the line in `r` (see [`split`]), if it has any ink.
pub fn line_band(r: &Region) -> Option<(usize, usize)> {
    band(r, &ink_mask(r))
}

/// The ink rows of columns `x0..x1` within rows `y0..y1`.
fn rows_of(r: &Region, ink: &[bool], (x0, x1): (usize, usize), (y0, y1): (usize, usize)) -> (usize, usize) {
    let has = |y: usize| ink.get(y * r.w + x0..y * r.w + x1).is_some_and(|row| row.iter().any(|&v| v));
    let top = (y0..y1).find(|&y| has(y)).unwrap_or(y0);
    let bottom = (y0..y1).rev().find(|&y| has(y)).map_or(y1, |y| y + 1);
    (top, bottom.max(top + 1))
}

/// The words of `text` in the line whose detector box is `region`, as boxes `[l, t, r, b]` in the
/// region's pixels, one per word of `text` (split at whitespace), with how they were found.
pub fn split(region: &Region, text: &str) -> (Vec<(String, [usize; 4])>, Split) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let whole = |rect: [usize; 4]| vec![(words.join(" "), rect)];
    if region.w == 0 || region.h == 0 {
        return (whole([0, 0, region.w, region.h]), Split::Box);
    }
    let ink = ink_mask(region);
    let Some((y0, y1)) = band(region, &ink) else {
        return (whole([0, 0, region.w, region.h]), Split::Box);
    };
    let cols: Vec<bool> = (0..region.w).map(|x| (y0..y1).any(|y| ink.get(y * region.w + x).copied().unwrap_or(false))).collect();
    let pieces = runs(cols.iter().copied());
    let (Some(&(left, _)), Some(&(_, right))) = (pieces.first(), pieces.last()) else {
        return (whole([0, 0, region.w, region.h]), Split::Box);
    };
    let line = || {
        let (t, b) = rows_of(region, &ink, (left, right), (y0, y1));
        (whole([left, t, right, b]), Split::Line)
    };
    if words.len() <= 1 {
        let (out, _) = line();
        return (out, Split::Words);
    }
    // Gaps between ink runs; the n - 1 widest are the word spaces when they stand out from the
    // rest (the spaces between letters) and are at least a sixth of the line's height.
    let gaps: Vec<(usize, usize)> = pieces.windows(2).filter_map(|p| Some(((p.first()?.1), p.get(1)?.0))).collect();
    let need = words.len() - 1;
    if gaps.len() < need {
        return line();
    }
    let mut widths: Vec<usize> = gaps.iter().map(|(a, b)| b - a).collect();
    widths.sort_unstable_by(|a, b| b.cmp(a));
    let cut = widths.get(need - 1).copied().unwrap_or(0);
    let next = widths.get(need).copied().unwrap_or(0);
    if cut <= next || cut * 6 < y1 - y0 {
        return line();
    }
    let mut spaces: Vec<(usize, usize)> = gaps.into_iter().filter(|(a, b)| b - a >= cut).collect();
    spaces.sort_unstable();
    if spaces.len() != need {
        return line();
    }
    let mut out = Vec::with_capacity(words.len());
    let mut start = left;
    for (i, word) in words.iter().enumerate() {
        let end = spaces.get(i).map_or(right, |s| s.0);
        let (t, b) = rows_of(region, &ink, (start, end), (y0, y1));
        out.push(((*word).to_string(), [start, t, end, b]));
        start = spaces.get(i).map_or(right, |s| s.1);
    }
    (out, Split::Words)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white region with black blocks at the given column ranges, rows `t..b`.
    fn blocks(w: usize, h: usize, t: usize, b: usize, xs: &[(usize, usize)]) -> Region {
        let mut px = vec![255u8; w * h];
        for y in t..b {
            for &(a, z) in xs {
                for x in a..z {
                    px[y * w + x] = 0;
                }
            }
        }
        Region { w, h, px }
    }

    #[test]
    fn splits_at_the_widest_gaps() {
        // Two words of two letters each: letter gaps 3 px, the word gap 15 px.
        let r = blocks(200, 60, 20, 40, &[(10, 30), (33, 50), (65, 80), (83, 100)]);
        let (words, how) = split(&r, "ab cd");
        assert_eq!(how, Split::Words);
        assert_eq!(words, vec![("ab".into(), [10, 20, 50, 40]), ("cd".into(), [65, 20, 100, 40])]);
    }

    #[test]
    fn falls_back_to_the_line_when_the_gaps_do_not_stand_out() {
        let r = blocks(200, 60, 20, 40, &[(10, 30), (33, 50), (53, 80)]);
        let (words, how) = split(&r, "ab cd");
        assert_eq!(how, Split::Line);
        assert_eq!(words, vec![("ab cd".into(), [10, 20, 80, 40])]);
    }

    #[test]
    fn the_band_is_the_middle_line_not_its_neighbours() {
        // A neighbour's descenders at the top and ascenders at the bottom of the box.
        let mut r = blocks(200, 90, 35, 55, &[(10, 60), (80, 120)]);
        for y in (0..8).chain(82..90) {
            for x in 10..150 {
                r.px[y * 200 + x] = 0;
            }
        }
        let (words, how) = split(&r, "one two");
        assert_eq!(how, Split::Words);
        assert_eq!(words[0].1, [10, 35, 60, 55]);
    }

    #[test]
    fn grey_on_grey_is_ink() {
        let mut r = blocks(100, 40, 10, 30, &[(10, 40)]);
        for v in &mut r.px {
            *v = if *v == 0 { 120 } else { 200 };
        }
        let (words, _) = split(&r, "x");
        assert_eq!(words[0].1, [10, 10, 40, 30]);
    }

    #[test]
    fn empty_and_blank_regions_keep_the_box() {
        assert_eq!(split(&Region { w: 0, h: 0, px: Vec::new() }, "a").1, Split::Box);
        let blank = blocks(50, 20, 0, 0, &[]);
        assert_eq!(split(&blank, "a b"), (vec![("a b".into(), [0, 0, 50, 20])], Split::Box));
    }

    #[test]
    fn cuts_rgba_as_luma_and_clips_to_the_image() {
        let px = [255u8, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 10, 10, 10, 255];
        let r = Region::cut(&px, 2, 4, [0, 0, 5, 5]);
        assert_eq!((r.w, r.h), (2, 2));
        assert_eq!(r.px, vec![76, 28, 149, 10]);
    }
}
