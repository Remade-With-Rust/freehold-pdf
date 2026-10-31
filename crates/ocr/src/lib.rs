//! pdfcraft-ocr — Scan & OCR ▸ Recognize text (L4).
//!
//! Recognition runs FFai Carmenta (`ffai-carmenta`, MIT/Apache-2.0, Remade With Rust) with its
//! document engine `mobiledet-svtr`: PP-OCRv5 mobile text detection and SVTR recognition
//! (Apache-2.0 weights, installed by `cargo xtask models` from the FFai model cache; see
//! ATTRIBUTION.toml), pure Rust on candle. The caller renders a page to pixels;
//! [`Ocr::recognize`] turns a sideways or upside-down scan upright and has Carmenta straighten a
//! skewed one, find the lines and box each word, and [`text_layer`] turns words placed in user
//! space into page content: invisible text (rendering mode 3) over each word, so
//! the page becomes a searchable image (Acrobat's "Searchable Image (Exact)": the image is left
//! untouched).
//!
//! The recogniser's alphabet is multilingual (18,383 classes), but the text layer is Helvetica in
//! WinAnsiEncoding, so recognition is restricted to [`ALPHABET`]: the characters both have.
//! [`LANGUAGES`] lists the languages measured to read well with it.
//!
//! The web build has no model files and leaves the engine out: [`Ocr::load`] reports
//! [`OcrError::NoModels`] there.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::path::{Path, PathBuf};

pub use pdfcraft_fonts::helvetica_width;

/// The model files, as named in ATTRIBUTION.toml: paths under the models folder, laid out the way
/// Carmenta's offline loader reads them (`<model>/<file>`).
pub const DETECTION_MODEL: &str = "ppocrv5-mobile-det/det-fused.safetensors";
pub const RECOGNITION_MODEL: &str = "ppocrv5-mobile-rec/rec.safetensors";
/// The recogniser's classes, one per line (class 0, the CTC blank, is implicit).
pub const RECOGNITION_CHARSET: &str = "ppocrv5-mobile-rec/charset.txt";

/// What recognition may emit: every character of the recogniser's charset that the text layer's
/// font (Helvetica, WinAnsiEncoding) can hold. Restricting the decoder to these keeps a stray
/// ideograph or a full-width digit out of a Latin page, and keeps every character the reader finds
/// from being saved as `?`. The charset has no `À Â Ê Î Ô Ù Û Ñ Œ œ î ï ÿ « » ¿ ¡ ‘`, so neither
/// does this (see [`LANGUAGES`]).
pub const ALPHABET: &str = concat!(
    " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~",
    "€ƒ…†ŠŽ’“”•–—šž¢£¤¥©ª¬®°±²³´·¹º½ÁÃÄÅÇÈÉÍÓÖ×Üßàáâãäåæçèéêëìíðñòóôõö÷øùúûüý",
);

/// The languages the models read well (ISO 639-1), measured on rendered pages (0.0-0.1 % CER in
/// English, 0.7-1.2 % in German: bench/results/pdfcraft-ocr-2026-10-30). The recogniser reads one
/// alphabet whatever is chosen. French and Spanish read well in lowercase (0-2 % CER) but not
/// their capitals `À Â Ê Î Ô Ù Û Ñ Ú`, `î ï œ` or `« » ¿ ¡`, which the charset lacks.
pub const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("de", "German")];

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    /// Shown to end users (release packages ship the models; a source build fetches them with
    /// `cargo xtask models`). The UI catalogs key this exact text.
    #[error("the text recognition models are not installed (reinstall PdfCraft, or set PDFCRAFT_MODELS to the folder that holds them)")]
    NoModels,
    #[error("loading {0}: {1}")]
    Load(String, String),
    #[error("text recognition failed: {0}")]
    Recognize(String),
    #[error("the image is empty")]
    EmptyImage,
}

/// Where the model files are.
#[derive(Clone, Debug, PartialEq)]
pub struct Models {
    /// The models folder: the files below are under it.
    pub dir: PathBuf,
    pub detection: PathBuf,
    pub recognition: PathBuf,
    pub charset: PathBuf,
}

impl Models {
    /// The models in `dir`, if all their files are there.
    pub fn in_dir(dir: &Path) -> Option<Models> {
        let m = Models {
            dir: dir.to_path_buf(),
            detection: dir.join(DETECTION_MODEL),
            recognition: dir.join(RECOGNITION_MODEL),
            charset: dir.join(RECOGNITION_CHARSET),
        };
        (m.detection.is_file() && m.recognition.is_file() && m.charset.is_file()).then_some(m)
    }

    /// Look for the models: `$PDFCRAFT_MODELS`, then where the release packages install them
    /// beside the executable ([`Models::dirs_beside_exe`]), then the source tree's `assets/models/`.
    pub fn find() -> Option<Models> {
        Self::search_dirs().iter().find_map(|d| Self::in_dir(d))
    }

    /// The directories [`Models::find`] looks in, in order.
    pub fn search_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(d) = std::env::var_os("PDFCRAFT_MODELS") {
            dirs.push(PathBuf::from(d));
        }
        if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            dirs.extend(Self::dirs_beside_exe(&exe));
        }
        dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models"));
        dirs
    }

    /// Where the release packages put the models, relative to the directory holding the
    /// executable (packaging/*):
    /// - `models/` beside it: the Windows MSI and portable zip;
    /// - `../Resources/models`: the macOS app bundle (`Contents/MacOS` → `Contents/Resources`);
    /// - `../share/pdfcraft/models`: the FHS-style trees (`bin/` → `share/`) of the Linux
    ///   deb/rpm/tar.gz/AppImage/Flatpak and the FreeBSD tarball, wherever they are installed.
    pub fn dirs_beside_exe(exe_dir: &Path) -> Vec<PathBuf> {
        vec![exe_dir.join("models"), exe_dir.join("../Resources/models"), exe_dir.join("../share/pdfcraft/models")]
    }
}

/// A recognised word: its text, its box in image pixels `[left, top, right, bottom]`, and the
/// word's own frame in the image: the start and the end of its baseline (the bottom edge, in
/// reading order) and the top of its start. An upright word's frame is its box's bottom-left,
/// bottom-right and top-left corners; a word on a skewed or sideways scan has a turned one.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub rect: [f32; 4],
    pub frame: [[f32; 2]; 3],
}

impl Word {
    /// A word reading left to right across the image in the box `[l, t, r, b]`.
    pub fn upright(text: impl Into<String>, rect: [f32; 4]) -> Word {
        let [l, t, r, b] = rect;
        Word { text: text.into(), rect, frame: [[l, b], [r, b], [l, t]] }
    }

    /// A word Carmenta boxed in `b`. On a page it straightened (`tilt`: degrees clockwise, and the
    /// quarter turns it read the page upright by) the box is the bounds of the word's turned
    /// rectangle, and the frame is that rectangle's.
    #[cfg(not(target_arch = "wasm32"))]
    fn in_box(text: impl Into<String>, b: ffai_core::types::BoundingBox, tilt: Option<(f32, u8)>) -> Word {
        let rect = [b.x, b.y, b.x + b.width, b.y + b.height];
        match tilt {
            Some((degrees, turns)) => {
                // Top-left, top-right, bottom-right, bottom-left of the turned rectangle.
                let [tl, _, br, bl] = ffai_carmenta::deskew::rotated_corners(b, degrees, turns).map(|(x, y)| [x, y]);
                Word { text: text.into(), rect, frame: [bl, br, tl] }
            }
            None => Word::upright(text, rect),
        }
    }

    /// The word with its frame mapped through `f` (from the image it was read in to another), and
    /// its box the bounds of the mapped box's corners.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn mapped(self, f: impl Fn([f32; 2]) -> [f32; 2]) -> Word {
        let [o, a, u] = self.frame.map(&f);
        // The fourth corner: the end of the baseline, raised like the start.
        let corners = [o, a, u, [a[0] + u[0] - o[0], a[1] + u[1] - o[1]]];
        let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for [x, y] in corners {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        }
        Word { text: self.text, rect: [l, t, r, b], frame: [o, a, u] }
    }
}

/// A recognised line of words, in reading order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub words: Vec<Word>,
}

impl Line {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// How lines were boxed into words since the recogniser was loaded ([`Ocr::stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplitStats {
    /// Lines boxed word by word (Carmenta's `OcrLine::words`).
    pub words: usize,
    /// Lines that came without word boxes, placed as one word over the line's box.
    pub lines: usize,
    /// Lines whose words, joined by single spaces, are not the line's text.
    pub text_mismatch: usize,
}

/// A page read with less recognition confidence than this (the mean over its lines, weighted by
/// length; 0 when nothing was read) is checked for being sideways or upside down. Measured on the
/// corpus in bench/results/pdfcraft-ocr-2026-10-30: upright pages read 0.97-1.00 (0.81 for a page
/// of capitals the charset lacks), pages turned 90/180/270° 0.00-0.47, a blank page 0.
#[cfg(not(target_arch = "wasm32"))]
const ORIENT_BELOW: f32 = 0.7;

/// Engine choices for measurements; the defaults are what PdfCraft ships.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct Tuning {
    /// Read lines with Carmenta's English CRNN (`mobiledet-crnn`) instead of SVTR.
    pub crnn: bool,
    /// Decode freely over the whole charset instead of [`ALPHABET`].
    pub unrestricted: bool,
    /// Read every page the way it is stored, without first finding which way up it is.
    pub no_auto_orient: bool,
    /// Read a skewed page as it is, without straightening it.
    pub no_deskew: bool,
    /// Print each page's confidence.
    pub diagnostics: bool,
    /// Run the engine in a rayon pool sized to the CPUs the process may use (`Some(true)`), in
    /// rayon's global pool (`Some(false)`), or as PdfCraft ships ([`AFFINITY_POOL`], `None`).
    pub thread_pool: Option<bool>,
}

/// Whether the engine runs in its own rayon pool sized to the CPUs the process may use
/// (`ffai_core::threads::affinity_pool`) when [`Tuning::thread_pool`] does not say.
///
/// It differs from rayon's global pool only when the process may use fewer CPUs than the machine
/// has (rayon counts every CPU on Windows). Pinned to 8 of 24 CPUs, it read a 20-page batch in
/// 0.953x the time (10/10 rounds) with peak memory 3.76 -> 2.23 GB; on all CPUs the two are the
/// same pool.
pub const AFFINITY_POOL: bool = true;

/// A loaded recogniser. Loading takes a moment; keep one and reuse it.
pub struct Ocr {
    #[cfg(not(target_arch = "wasm32"))]
    engine: ffai_carmenta::engine::CraftCrnn,
    #[cfg(not(target_arch = "wasm32"))]
    options: ffai_core::engine::OcrOptions,
    #[cfg(not(target_arch = "wasm32"))]
    pool: Option<rayon::ThreadPool>,
    tuning: Tuning,
    stats: std::sync::Mutex<SplitStats>,
}

impl Ocr {
    pub fn load(models: &Models) -> Result<Ocr, OcrError> {
        Self::load_tuned(models, Tuning::default())
    }

    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_tuned(models: &Models, tuning: Tuning) -> Result<Ocr, OcrError> {
        use ffai_carmenta::engine::{CraftCrnn, DetStage, RecStage};
        let load_err = |p: &Path, e: &dyn std::fmt::Display| OcrError::Load(p.display().to_string(), e.to_string());
        let charset = (!tuning.crnn && !tuning.unrestricted).then(|| ALPHABET.to_string());
        if charset.is_some() {
            // Every ALPHABET character must be a class of this charset, or the first page would
            // fail; check it here so a mismatched charset file fails at load.
            let classes = std::fs::read_to_string(&models.charset).map_err(|e| load_err(&models.charset, &e))?;
            let classes: std::collections::HashSet<&str> = classes.lines().collect();
            let mut buf = [0u8; 4];
            if let Some(c) = ALPHABET.chars().find(|c| !classes.contains(&*c.encode_utf8(&mut buf))) {
                return Err(load_err(&models.charset, &format!("the recogniser cannot read {c:?}")));
            }
        }
        let rec = if tuning.crnn { RecStage::Crnn } else { RecStage::Svtr };
        // Weights only from `dir/<model>/<file>`: no cache, no network.
        let engine = CraftCrnn::offline(rec, DetStage::MobileDet, &models.dir);
        engine.preload().map_err(|e| load_err(&models.dir, &e))?;
        // Carmenta straightens a page 0.3° or more off square itself (`deskew`): its axis-aligned
        // line boxes would otherwise take in the neighbouring lines of a skewed page (2° read 93 %
        // CER without it). Orientation is PdfCraft's gate below, not `auto_orient`: the output does
        // not say which way a turned page was read, and a word's frame needs it.
        let options = ffai_core::engine::OcrOptions { charset, deskew: !tuning.no_deskew, ..Default::default() };
        let pool = if tuning.thread_pool.unwrap_or(AFFINITY_POOL) {
            Some(ffai_core::threads::affinity_pool().map_err(|e| load_err(&models.dir, &e))?)
        } else {
            None
        };
        Ok(Ocr { engine, options, pool, tuning, stats: Default::default() })
    }

    #[doc(hidden)]
    #[cfg(target_arch = "wasm32")]
    pub fn load_tuned(_: &Models, _: Tuning) -> Result<Ocr, OcrError> {
        Err(OcrError::NoModels)
    }

    /// Load the models found by [`Models::find`].
    pub fn find() -> Result<Ocr, OcrError> {
        Self::load(&Models::find().ok_or(OcrError::NoModels)?)
    }

    /// How lines have been boxed into words so far.
    pub fn stats(&self) -> SplitStats {
        *self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Recognise the text in an RGBA (or RGB, or grey) image, `width` × `height` pixels.
    #[cfg(target_arch = "wasm32")]
    pub fn recognize(&self, _: &[u8], _: u32, _: u32) -> Result<Vec<Line>, OcrError> {
        let _ = (&self.tuning, &self.stats);
        Err(OcrError::NoModels)
    }

    /// Recognise the text in an RGBA (or RGB, or grey) image, `width` × `height` pixels.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn recognize(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Line>, OcrError> {
        use ffai_core::types::{ImageBuffer, PixelFormat};
        if width == 0 || height == 0 || pixels.is_empty() {
            return Err(OcrError::EmptyImage);
        }
        let area = (width as usize).checked_mul(height as usize).ok_or(OcrError::EmptyImage)?;
        let (format, bpp) = match pixels.len().checked_div(area) {
            Some(4) => (PixelFormat::Rgba8, 4),
            Some(3) => (PixelFormat::Rgb8, 3),
            Some(1) => (PixelFormat::Gray8, 1),
            _ => return Err(OcrError::Recognize(format!("{} bytes is not a {width} × {height} image", pixels.len()))),
        };
        if pixels.len() != area * bpp {
            return Err(OcrError::Recognize(format!("{} bytes is not a {width} × {height} image", pixels.len())));
        }
        let image = ImageBuffer { width, height, format, data: pixels.to_vec() };
        let (lines, stats) = match &self.pool {
            Some(pool) => pool.install(|| self.read_upright(&image)),
            None => self.read_upright(&image),
        }?;
        let mut total = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        total.words += stats.words;
        total.lines += stats.lines;
        total.text_mismatch += stats.text_mismatch;
        Ok(lines)
    }

    /// Read `image` whichever way up it was stored.
    #[cfg(not(target_arch = "wasm32"))]
    fn read_upright(&self, image: &ffai_core::types::ImageBuffer) -> Result<(Vec<Line>, SplitStats), OcrError> {
        let err = |e: &dyn std::fmt::Display| OcrError::Recognize(e.to_string());
        let (mut lines, mut stats, confidence) = self.read(image, 0)?;
        // Which way up. A scan stored sideways reads as nothing and one upside down as
        // low-confidence noise, so only a page read with little confidence (or none) is checked
        // with Carmenta's `detect_orientation` (a detection pass on a small copy, then the largest
        // boxes read both ways) and, when turned, read again upright; the better-read version
        // is kept. An upright page reads exactly once. (Carmenta's `auto_orient` makes the same
        // decision and reads the same text and boxes, but does not report the turn, which the
        // words' frames need.)
        if !self.tuning.no_auto_orient && confidence < ORIENT_BELOW {
            let turns = self.engine.detect_orientation(image).map_err(|e| err(&e))?.turns % 4;
            if turns != 0 {
                let (turned, turned_stats, turned_confidence) = self.read(&ffai_carmenta::orient::rotate(image, turns), turns)?;
                if turned_confidence > confidence {
                    (lines, stats) = (turned, turned_stats);
                }
            }
        }
        if self.tuning.diagnostics {
            eprintln!("page confidence {confidence:.4}");
        }
        Ok((lines, stats))
    }

    /// Read `image`, which is the caller's image turned `turns` quarter turns clockwise, and map
    /// its words back onto the caller's image. Also returns the word counts and the page's
    /// recognition confidence (the mean of the lines', weighted by their length; 0 when nothing
    /// was read).
    #[cfg(not(target_arch = "wasm32"))]
    fn read(&self, image: &ffai_core::types::ImageBuffer, turns: u8) -> Result<(Vec<Line>, SplitStats, f32), OcrError> {
        use ffai_core::engine::OcrEngine;
        use ffai_core::types::BoundingBox;
        let err = |e: &dyn std::fmt::Display| OcrError::Recognize(e.to_string());
        let (uw, uh) = (image.width as f32, image.height as f32);
        let out = self.engine.recognize(image, &self.options).map_err(|e| err(&e))?;
        // Set when Carmenta straightened the page: every box is the bounds of a rectangle turned by
        // this angle, which `Word::in_box` recovers as the word's frame. `turns` stays 0 while
        // PdfCraft turns pages itself (`auto_orient` off).
        let tilt = out.skew_degrees.map(|d| (d, out.turns));
        let mut stats = SplitStats::default();
        let mut lines = Vec::new();
        let (mut weight, mut sum) = (0f32, 0f32);
        let finite = |b: &BoundingBox| b.x.is_finite() && b.y.is_finite() && b.width.is_finite() && b.height.is_finite();
        let single_spaced = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        for line in out.blocks.iter().flat_map(|b| &b.lines) {
            let Some(b) = line.bbox else { continue };
            if line.text.trim().is_empty() || !finite(&b) {
                continue;
            }
            let chars = line.text.chars().filter(|c| !c.is_whitespace()).count() as f32;
            weight += chars;
            sum += chars * line.confidence.filter(|c| c.is_finite()).unwrap_or(0.0);
            // Carmenta boxes each word from the decoder's frames and the ink (`OcrLine::words`); a
            // line without word boxes is one word over the line's box.
            let mut words: Vec<Word> = line
                .words
                .iter()
                .filter_map(|w| Some((w.text.trim(), w.bbox.filter(finite)?)))
                .filter(|(t, _)| !t.is_empty())
                .map(|(t, b)| Word::in_box(t, b, tilt))
                .collect();
            if words.is_empty() {
                stats.lines += 1;
                words.push(Word::in_box(single_spaced(&line.text), b, tilt));
            } else {
                stats.words += 1;
            }
            if words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ") != single_spaced(&line.text) {
                stats.text_mismatch += 1;
            }
            if turns != 0 {
                words = words.into_iter().map(|w| w.mapped(|p| unturn(p, turns, uw, uh))).collect();
            }
            lines.push(Line { words });
        }
        let confidence = if weight > 0.0 { sum / weight } else { 0.0 };
        Ok((lines, stats, confidence))
    }
}

/// A point of an image turned `turns` quarter turns clockwise (`w` × `h` pixels after the turn), in
/// the image before the turn.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn unturn([x, y]: [f32; 2], turns: u8, w: f32, h: f32) -> [f32; 2] {
    match turns % 4 {
        // One clockwise turn took (x, y) of the original (height w here) to (w - y, x).
        1 => [y, w - x],
        2 => [w - x, h - y],
        3 => [h - y, x],
        _ => [x, y],
    }
}

/// A word placed on a page, in PDF user space: the bottom-left corner of its box, and the
/// vectors along its bottom edge (`across`, left → right as read) and its left edge (`up`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedWord {
    pub text: String,
    pub origin: [f64; 2],
    pub across: [f64; 2],
    pub up: [f64; 2],
}

impl PlacedWord {
    /// Place a pixel-space word with `to_user`, which maps an image pixel (x right, y down) to
    /// user space.
    pub fn place(word: &Word, to_user: impl Fn(f32, f32) -> [f64; 2]) -> PlacedWord {
        let [[ox, oy], [ax, ay], [ux, uy]] = word.frame;
        let o = to_user(ox, oy);
        let br = to_user(ax, ay);
        let tl = to_user(ux, uy);
        PlacedWord { text: word.text.clone(), origin: o, across: [br[0] - o[0], br[1] - o[1]], up: [tl[0] - o[0], tl[1] - o[1]] }
    }
}

/// Helvetica's ascender and descender (em fractions): a word box spans about this much.
const BOX_EM: f64 = 0.93;
const DESCENT: f64 = 0.21;
/// Helvetica's cap height and x-height (em fractions).
const CAP_HEIGHT: f64 = 0.718;
const X_HEIGHT: f64 = 0.523;

/// How far `text`'s ink reaches above and below the baseline, in em fractions: a word box is
/// tight around the ink, so "DT" spans the cap height only, "sun" the x-height, and "gap" reaches
/// down to the descender. Text without letters or digits keeps the full ascender-descender span.
fn ink_extent(text: &str) -> (f64, f64) {
    if !text.chars().any(char::is_alphanumeric) {
        return (BOX_EM - DESCENT, -DESCENT);
    }
    let tall = text
        .chars()
        .any(|c| c.is_uppercase() || c.is_ascii_digit() || "bdfhijklt!?/\\()[]{}|'\"#$%&@".contains(c) || (c.is_alphabetic() && !c.is_ascii()));
    let low = text.chars().any(|c| "gjpqy()[]{}|_".contains(c));
    (if tall { CAP_HEIGHT } else { X_HEIGHT }, if low { -DESCENT } else { 0.0 })
}

fn num(v: f64) -> String {
    let s = format!("{:.4}", if v.abs() < 1e-9 { 0.0 } else { v });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Page content that writes `words` as invisible text in `/PCHelv` (standard Helvetica,
/// WinAnsiEncoding), each word stretched to its box so selection and search highlight the
/// right place. Marked content `/OCR` so it can be told apart from the page's own text.
pub fn text_layer(words: &[PlacedWord]) -> Vec<u8> {
    // `3 Tr` and the font are graphics state, which `ET` doesn't reset: without `q … Q` they
    // would stay set for every later content stream on the page, so text added after OCR (a
    // header or footer) drew invisibly (#3029).
    let mut out = b"/OCR BMC\nq\nBT\n3 Tr\n/PCHelv 1 Tf\n".to_vec();
    for w in words {
        let width = helvetica_width(&w.text, 1.0);
        let height = w.up[0].hypot(w.up[1]);
        if width <= 0.0 || height <= 0.0 {
            continue;
        }
        // The em square: the word's own ink (cap height or x-height, descenders or not) spans the
        // box, so the text is as tall as the scanned word; its width is stretched to fit the word.
        let (top, bottom) = ink_extent(&w.text);
        let em = [w.up[0] / (top - bottom), w.up[1] / (top - bottom)];
        let ax = [w.across[0] / width, w.across[1] / width];
        let o = [w.origin[0] - em[0] * bottom, w.origin[1] - em[1] * bottom];
        let m = [ax[0], ax[1], em[0], em[1], o[0], o[1]];
        let nums: Vec<String> = m.iter().map(|v| num(*v)).collect();
        out.extend_from_slice(nums.join(" ").as_bytes());
        out.extend_from_slice(b" Tm ");
        out.extend(pdfcraft_fonts::literal(&pdfcraft_fonts::win_ansi(&w.text)));
        out.extend_from_slice(b" Tj\n");
    }
    out.extend_from_slice(b"ET\nQ\nEMC\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_words_through_the_mapping() {
        // 2 pixels per point, page 612 × 792, y flipped.
        let to_user = |x: f32, y: f32| [x as f64 / 2.0, 792.0 - y as f64 / 2.0];
        let w = PlacedWord::place(&Word::upright("Hello", [100.0, 200.0, 300.0, 240.0]), to_user);
        assert_eq!(w.origin, [50.0, 672.0]);
        assert_eq!(w.across, [100.0, 0.0]);
        assert_eq!(w.up, [0.0, 20.0]);
    }

    /// The text layer is Helvetica in WinAnsiEncoding: every character recognition may emit must
    /// be one it can hold, or recognised text would be saved as `?`. Reading a wider alphabet
    /// (Chinese, for example) needs a text layer in another font first.
    #[test]
    fn the_model_alphabet_fits_the_text_layer_font() {
        assert_eq!(pdfcraft_fonts::first_undrawable(ALPHABET), None);
    }

    #[test]
    fn text_layer_is_invisible_text_fitted_to_each_box() {
        let w = PlacedWord { text: "Hi".into(), origin: [10.0, 20.0], across: [30.0, 0.0], up: [0.0, 9.3] };
        let s = String::from_utf8(text_layer(&[w])).unwrap();
        assert!(s.contains("3 Tr") && s.contains("/PCHelv 1 Tf"), "{s}");
        let width = helvetica_width("Hi", 1.0);
        // "Hi" has no descender: its box spans the cap height, from the baseline up.
        assert!(s.contains(&format!("{} 0 0 {} 10 20 Tm (Hi) Tj", num(30.0 / width), num(9.3 / CAP_HEIGHT))), "{s}");
        assert!(s.starts_with("/OCR BMC") && s.ends_with("EMC\n"));
    }

    /// #3029: the layer's invisible rendering mode and font end with the layer. Every operator
    /// that sets them sits inside a `q … Q` pair that the layer closes itself, so content drawn
    /// after it on the page starts from the graphics state it had before.
    #[test]
    fn the_layer_restores_the_graphics_state_it_changes() {
        let w = PlacedWord { text: "Hi".into(), origin: [10.0, 20.0], across: [30.0, 0.0], up: [0.0, 9.3] };
        let s = String::from_utf8(text_layer(&[w])).unwrap();
        let mut depth = 0_i32;
        for token in s.split_ascii_whitespace() {
            match token {
                "q" => depth += 1,
                "Q" => depth -= 1,
                "Tr" | "Tf" | "Tm" => assert!(depth > 0, "`{token}` outside q … Q in {s:?}"),
                _ => {}
            }
            assert!(depth >= 0, "unbalanced Q in {s:?}");
        }
        assert_eq!(depth, 0, "the layer leaves a q open: {s:?}");
    }

    /// A word box is tight around the ink, so the text's size and baseline come from the letters:
    /// capitals, lowercase without ascenders, descenders.
    #[test]
    fn the_text_is_as_tall_as_the_scanned_word() {
        assert_eq!(ink_extent("DT"), (CAP_HEIGHT, 0.0));
        assert_eq!(ink_extent("402337"), (CAP_HEIGHT, 0.0));
        assert_eq!(ink_extent("sun"), (X_HEIGHT, 0.0));
        assert_eq!(ink_extent("gap"), (X_HEIGHT, -DESCENT));
        assert_eq!(ink_extent("Gallus.Ze@camtel.cm"), (CAP_HEIGHT, 0.0));
        assert_eq!(ink_extent("Corporation"), (CAP_HEIGHT, -DESCENT));
        assert_eq!(ink_extent("--"), (BOX_EM - DESCENT, -DESCENT));
        let w = PlacedWord { text: "gap".into(), origin: [0.0, 100.0], across: [20.0, 0.0], up: [0.0, 7.3] };
        let s = String::from_utf8(text_layer(&[w])).unwrap();
        let em = 7.3 / (X_HEIGHT + DESCENT);
        assert!(s.contains(&format!(" 0 0 {} 0 {} Tm (gap) Tj", num(em), num(100.0 + em * DESCENT))), "{s}");
    }

    #[test]
    fn rotated_pages_keep_the_reading_direction() {
        // A page turned 90°: image x runs up the page.
        let to_user = |x: f32, y: f32| [y as f64, x as f64];
        let w = PlacedWord::place(&Word::upright("Up", [0.0, 0.0, 50.0, 10.0]), to_user);
        assert_eq!(w.across, [0.0, 50.0]);
        assert_eq!(w.up, [-10.0, 0.0]);
    }

    /// A scan stored sideways: the word reads up the image (one clockwise turn makes it upright),
    /// so its baseline runs along the box's right edge, bottom to top.
    #[test]
    fn words_read_sideways_are_placed_along_their_reading_direction() {
        // Upright copy 100 × 60 (the image is 60 × 100); the word at x 10..60, y 20..30 there.
        let word = Word::upright("Up", [10.0, 20.0, 60.0, 30.0]).mapped(|p| unturn(p, 1, 100.0, 60.0));
        assert_eq!(word.rect, [20.0, 40.0, 30.0, 90.0]);
        assert_eq!(word.frame, [[30.0, 90.0], [30.0, 40.0], [20.0, 90.0]]);
        let w = PlacedWord::place(&word, |x, y| [x as f64, 1000.0 - y as f64]);
        assert_eq!((w.origin, w.across, w.up), ([30.0, 910.0], [0.0, 50.0], [-10.0, 0.0]));
    }

    /// A point found in the upright copy is the same pixel of the image as given.
    #[test]
    fn unturned_points_are_the_same_pixels() {
        // Image 40 × 30; upright copies are 30 × 40 (odd turns) or 40 × 30. The pixel centre
        // (5.5, 7.5) is at (30 - 7.5, 5.5) after one turn, (40 - 5.5, 30 - 7.5) after two and
        // (7.5, 40 - 5.5) after three.
        assert_eq!(unturn([22.5, 5.5], 1, 30.0, 40.0), [5.5, 7.5]);
        assert_eq!(unturn([34.5, 22.5], 2, 40.0, 30.0), [5.5, 7.5]);
        assert_eq!(unturn([7.5, 34.5], 3, 30.0, 40.0), [5.5, 7.5]);
        assert_eq!(unturn([5.5, 7.5], 0, 40.0, 30.0), [5.5, 7.5]);
    }

    /// A word Carmenta read on a page it straightened lies along the page's slope: its frame is the
    /// turned rectangle inside the box it reports, baseline first.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn words_on_a_skewed_scan_follow_its_slope() {
        // A 100 x 10 word turned 2 degrees clockwise about (50, 5), as Carmenta reports it: the
        // axis-aligned bounds of the turned rectangle.
        let (s, c) = 2f32.to_radians().sin_cos();
        let (w, h) = (100.0 * c + 10.0 * s, 100.0 * s + 10.0 * c);
        let b = ffai_core::types::BoundingBox { x: 50.0 - w / 2.0, y: 5.0 - h / 2.0, width: w, height: h };
        let word = Word::in_box("slope", b, Some((2.0, 0)));
        let [o, a, u] = word.frame;
        assert!(((a[1] - o[1]) / (a[0] - o[0]) - 2f32.to_radians().tan()).abs() < 1e-4, "{:?}", word.frame);
        assert!(((a[0] - o[0]).hypot(a[1] - o[1]) - 100.0).abs() < 0.01 && ((u[0] - o[0]).hypot(u[1] - o[1]) - 10.0).abs() < 0.01);
        // The baseline is the bottom edge (y down), so the frame's "up" points up the page.
        assert!(u[1] < o[1], "{:?}", word.frame);
        assert_eq!(word.rect, [b.x, b.y, b.x + w, b.y + h]);
        // Square pages keep the box as it is.
        assert_eq!(Word::in_box("flat", b, None), Word::upright("flat", word.rect));
    }

    /// #103: every release package's layout puts the models where the installed app looks.
    /// Mirrors packaging/{windows/package.ps1,macos/package.sh,linux/package.sh,freebsd/package.sh}.
    #[test]
    fn finds_the_models_in_every_release_package_layout() {
        let base = std::env::temp_dir().join(format!("pdfcraft-ocr-layouts-{}", std::process::id()));
        let layouts = [
            ("windows", "PdfCraft", "PdfCraft/models"),
            ("macos", "PdfCraft.app/Contents/MacOS", "PdfCraft.app/Contents/Resources/models"),
            ("linux-deb-rpm", "usr/bin", "usr/share/pdfcraft/models"),
            ("linux-tar", "pdfcraft-1.0.0-linux-x86_64/bin", "pdfcraft-1.0.0-linux-x86_64/share/pdfcraft/models"),
            ("appimage", "PdfCraft.AppDir/usr/bin", "PdfCraft.AppDir/usr/share/pdfcraft/models"),
            ("flatpak", "app/bin", "app/share/pdfcraft/models"),
            ("freebsd", "usr/local/bin", "usr/local/share/pdfcraft/models"),
        ];
        for (name, exe_dir, models_dir) in layouts {
            let root = base.join(name);
            let (exe_dir, models_dir) = (root.join(exe_dir), root.join(models_dir));
            std::fs::create_dir_all(&exe_dir).unwrap();
            std::fs::create_dir_all(&models_dir).unwrap();
            let found = || Models::dirs_beside_exe(&exe_dir).iter().find_map(|d| Models::in_dir(d));
            assert_eq!(found(), None, "{name}: no models yet");
            for file in [DETECTION_MODEL, RECOGNITION_MODEL, RECOGNITION_CHARSET] {
                let path = models_dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"model").unwrap();
            }
            let models = found().unwrap_or_else(|| panic!("{name}: models in {} not found", models_dir.display()));
            assert_eq!(models.detection.canonicalize().unwrap(), models_dir.join(DETECTION_MODEL).canonicalize().unwrap(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The euro sign and accented letters are read (ocrs's alphabet once had a second `E` where
    /// its training had `€`, so "€250" read as "E250").
    #[test]
    fn the_alphabet_has_currency_and_accents() {
        for c in "€£$¥éèàçüöäßñáíóúÉÄÖÜ".chars() {
            assert!(ALPHABET.contains(c), "{c}");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(ALPHABET.chars().all(|c| seen.insert(c)), "a character is listed twice");
    }

    /// Every ALPHABET character is a class of the recogniser, when the models are installed.
    #[test]
    fn the_alphabet_is_in_the_recogniser_charset() {
        let Some(models) = Models::find() else {
            eprintln!("skipped: OCR models not installed");
            return;
        };
        let charset = std::fs::read_to_string(&models.charset).unwrap();
        let classes: std::collections::HashSet<&str> = charset.lines().collect();
        assert_eq!(charset.lines().count(), 18_384, "PP-OCRv5's charset: 18,383 characters and the space");
        for c in ALPHABET.chars() {
            assert!(classes.contains(c.to_string().as_str()), "{c:?}");
        }
    }

    /// The message tells end users what to do; release builds have no cargo.
    #[test]
    fn missing_models_message_is_for_end_users() {
        let message = OcrError::NoModels.to_string();
        assert!(!message.contains("cargo") && message.contains("PDFCRAFT_MODELS"), "{message}");
    }

    /// End to end on rendered text, when the models are installed (`cargo xtask models`).
    #[test]
    fn reads_rendered_text() {
        let Some(models) = Models::find() else {
            eprintln!("skipped: OCR models not installed");
            return;
        };
        let ocr = Ocr::load(&models).unwrap();
        let (w, h, px) = test_image::hello();
        let lines = ocr.recognize(&px, w, h).unwrap();
        let text: Vec<String> = lines.iter().map(Line::text).collect();
        // Carmenta's detector finds the two words as two line boxes; they still read in order.
        let page = text.join(" ");
        assert!(page.contains("HELL") && page.contains("WOR") && page.find("HELL") < page.find("WOR"), "{text:?}");
        let word = lines.iter().flat_map(|l| &l.words).find(|w| w.text.contains("HELL")).unwrap();
        assert!(word.rect[0] >= 10.0 && word.rect[0] < 60.0, "{word:?}");
        // Word by word: "WORLD" starts at x = 40 + 6 × 6 × 4 = 184 and ends at 40 + 11 × 24 - 4.
        let world = lines.iter().flat_map(|l| &l.words).find(|w| w.text.contains("WOR")).unwrap();
        assert!((world.rect[0] - 184.0).abs() <= 2.0 && (world.rect[2] - 300.0).abs() <= 2.0, "{world:?}");
        assert!((world.rect[1] - 40.0).abs() <= 1.0 && (world.rect[3] - 68.0).abs() <= 1.0, "{world:?}");
    }

    mod test_image {
        /// "HELLO WORLD" drawn with blocky 5×7 letters, 4 pixels per dot, black on white.
        pub fn hello() -> (u32, u32, Vec<u8>) {
            const GLYPHS: &[(char, [&str; 7])] = &[
                ('H', ["X...X", "X...X", "X...X", "XXXXX", "X...X", "X...X", "X...X"]),
                ('E', ["XXXXX", "X....", "X....", "XXXX.", "X....", "X....", "XXXXX"]),
                ('L', ["X....", "X....", "X....", "X....", "X....", "X....", "XXXXX"]),
                ('O', [".XXX.", "X...X", "X...X", "X...X", "X...X", "X...X", ".XXX."]),
                ('W', ["X...X", "X...X", "X...X", "X.X.X", "X.X.X", "XX.XX", "X...X"]),
                ('R', ["XXXX.", "X...X", "X...X", "XXXX.", "X.X..", "X..X.", "X...X"]),
                ('D', ["XXXX.", "X...X", "X...X", "X...X", "X...X", "X...X", "XXXX."]),
            ];
            let text = "HELLO WORLD";
            let (dot, x0, y0) = (4u32, 40u32, 40u32);
            let (w, h) = (x0 * 2 + text.len() as u32 * 6 * dot, y0 * 2 + 7 * dot);
            let mut px = vec![255u8; (w * h * 4) as usize];
            for (i, c) in text.chars().enumerate() {
                let Some((_, rows)) = GLYPHS.iter().find(|g| g.0 == c) else { continue };
                for (ry, row) in rows.iter().enumerate() {
                    for (rx, b) in row.bytes().enumerate() {
                        if b != b'X' {
                            continue;
                        }
                        for dy in 0..dot {
                            for dx in 0..dot {
                                let x = x0 + (i as u32 * 6 + rx as u32) * dot + dx;
                                let y = y0 + ry as u32 * dot + dy;
                                let o = ((y * w + x) * 4) as usize;
                                px[o..o + 3].copy_from_slice(&[0, 0, 0]);
                            }
                        }
                    }
                }
            }
            (w, h, px)
        }
    }
}
