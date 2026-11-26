//! JPEG (`DCTDecode`, ISO 32000-2 §7.4.8) headers and samples for the code that reads a JPEG's
//! samples itself (Create PDF's image export, Optimize's resampling), through Remade With Rust's
//! `rusty_jpeg`. The renderer decodes JPEGs on its own.
//!
//! What colour space a JPEG's components are in is read as these callers have always read it: a
//! single component is grey; an Adobe marker's transform 0, 1 or 2 says CMYK (or, for three
//! components, RGB as stored), YCbCr or YCCK, and another value is refused; four components without
//! one are CMYK; three components named `R`, `G`, `B` are RGB; anything else is YCbCr.

/// The colour space a JPEG's components are coded in ([`JpegHeader::space`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegSpace {
    Gray,
    YCbCr,
    /// Three components as stored: named `R`, `G`, `B`, or an Adobe marker's transform 0.
    Rgb,
    /// Four components, as stored (an Adobe marker's transform 0, or none).
    Cmyk,
    /// Four components, Y, Cb, Cr and K (an Adobe marker's transform 2).
    Ycck,
}

/// What a JPEG's header says, read without decoding any of its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpegHeader {
    pub width: usize,
    pub height: usize,
    pub components: u8,
    pub space: JpegSpace,
}

/// The markers before the first scan: the Adobe marker's transform, if any, and the frame's
/// component identifiers (`None` without a frame).
fn markers(data: &[u8]) -> Option<(Option<u8>, Vec<u8>)> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let (mut at, mut adobe, mut ids) = (2usize, None, None);
    loop {
        // Fill bytes before a marker.
        while data.get(at)? == &0xFF && data.get(at + 1)? == &0xFF {
            at += 1;
        }
        if data.get(at)? != &0xFF {
            return None;
        }
        let marker = *data.get(at + 1)?;
        if marker == 0xDA {
            break;
        }
        if matches!(marker, 0x01 | 0xD0..=0xD7) {
            at += 2;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        let body = data.get(at + 4..(at + 2).checked_add(length)?)?;
        match marker {
            0xEE if body.starts_with(b"Adobe") && body.len() >= 12 => adobe = Some(body[11]),
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let n = usize::from(*body.get(5)?);
                ids = Some((0..n).map(|i| body.get(6 + 3 * i).copied()).collect::<Option<Vec<u8>>>()?);
            }
            _ => {}
        }
        at = (at + 2).checked_add(length)?;
    }
    Some((adobe, ids?))
}

/// The size, components and colour space a JPEG's header gives, which is what decoding it goes by,
/// whatever an image dictionary says. `None` for data that isn't a JPEG with a frame before its
/// first scan, or an Adobe marker with a transform other than 0, 1 or 2.
pub fn jpeg_header(data: &[u8]) -> Option<JpegHeader> {
    let (adobe, ids) = markers(data)?;
    let mut decoder = rusty_jpeg::Decoder::new(data);
    decoder.read_info().ok()?;
    let frame = decoder.frame_header()?;
    let components = frame.components;
    if usize::from(components) != ids.len() {
        return None;
    }
    let space = match (components, adobe) {
        (1, _) => JpegSpace::Gray,
        (_, Some(t)) if t > 2 => return None,
        (3, _) if ids == b"RGB" => JpegSpace::Rgb,
        (3, Some(0)) => JpegSpace::Rgb,
        (3, Some(2)) => return None,
        (3, _) => JpegSpace::YCbCr,
        (4, Some(2)) => JpegSpace::Ycck,
        (4, _) => JpegSpace::Cmyk,
        _ => return None,
    };
    Some(JpegHeader { width: usize::from(frame.width), height: usize::from(frame.height), components, space })
}

/// A JPEG's 8-bit samples, interleaved: YCbCr converted to RGB with `to_rgb` (for a JPEG
/// [`jpeg_header`] reads as [`JpegSpace::YCbCr`] only), otherwise as stored, CMYK and YCCK
/// included. Damaged data gives what the decoder recovers of it, as viewers show it. `None` for
/// data that doesn't decode, samples of more than 8 bits, or `to_rgb` for a JPEG that isn't YCbCr.
pub fn jpeg_samples(data: &[u8], to_rgb: bool) -> Option<Vec<u8>> {
    let header = jpeg_header(data)?;
    if to_rgb && header.space != JpegSpace::YCbCr {
        return None;
    }
    let mut decoder = rusty_jpeg::Decoder::new(data);
    decoder.read_info().ok()?;
    if decoder.frame_header()?.precision != 8 {
        return None;
    }
    if header.components != 1 {
        decoder.set_color_transform(if to_rgb { rusty_jpeg::ColorTransform::YCbCr } else { rusty_jpeg::ColorTransform::None });
    }
    let px = decoder.decode().ok()?;
    let len = header.width.checked_mul(header.height)?.checked_mul(usize::from(header.components))?;
    (px.len() == len).then_some(px)
}
