//! Images of resource models, retextures and entity textures as clients load them (ADR 0074): decoded from PNG or JPEG,
//! with every mip level, block-compressed, one image file each. The format of that file is in
//! docs/protocol/resources.md §Image files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use tracing::warn;
use zune_jpeg::JpegDecoder;

use crate::protocol::MAX_CLIENT_RESOURCE_SIZE;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// Up to this many pixels on each side of an image.
pub(crate) const MAX_IMAGE_SIDE: u32 = 2048;
/// The image data of one model's images together, as clients hold it.
pub(crate) const MAX_MODEL_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"DLMI";
const VERSION: u32 = 1;
const HEADER: usize = 20;
const FORMAT_BC7: u8 = 1;
const FORMAT_BC5: u8 = 2;
const FLAG_SRGB: u8 = 1;
/// Both formats store a 4 x 4 block of pixels in 16 bytes.
const BLOCK_BYTES: u64 = 16;
/// Part of the cache key: a change to how images compile makes the old entries miss.
const CACHE_KEY: &[u8] = b"DLMI cache 2";
pub(crate) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// How an image is sampled, which decides its format and how its mips are built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageKind {
    /// Color in sRGB with alpha: BC7.
    Color,
    /// Color in sRGB drawn opaque: BC7, alpha dropped.
    Opaque,
    /// Linear data in red, green and blue: BC7.
    Data,
    /// A tangent-space normal map, X in red and Y in green: BC5, mips renormalized.
    Normal,
}

/// An image file a model, a texture or an image names: its SHA-256 and the image data clients hold for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageRef {
    pub sha256: [u8; 32],
    pub data_bytes: u64,
}

/// A compiled image file.
#[derive(Debug, Clone)]
pub(crate) struct ImageFile {
    pub sha256: [u8; 32],
    pub bytes: Vec<u8>,
}

/// Compiles the images of one resource start, each distinct file once, reading and filling the cache when there is one.
/// The same pixels of the same kind compile once a start, whichever file and encoding they came from.
#[derive(Default)]
pub(crate) struct ImageCompiler {
    cache: Option<PathBuf>,
    /// The images compiled so far, by cache key.
    compiled: HashMap<[u8; 32], ImageRef>,
    files: Vec<ImageFile>,
    /// The bytes of `files` together.
    total: u64,
}

impl ImageCompiler {
    /// A compiler that keeps compiled images in `cache`, or none.
    pub(crate) fn new(cache: Option<PathBuf>) -> Self {
        Self {
            cache,
            ..Self::default()
        }
    }

    /// Decodes the PNG or JPEG `bytes` (`what` in errors) and compiles it as `kind`.
    pub(crate) fn compile_encoded(&mut self, bytes: &[u8], kind: ImageKind, what: &str) -> Result<ImageRef, String> {
        let (rgba, w, h) = decode_image(bytes, what)?;
        self.compile_pixels(&rgba, w, h, kind)
    }

    /// Compiles RGBA pixels, 8 bits a channel, rows from the top, of an image within the size limits. Fails once the
    /// distinct files would pass the client files a resource may have, so a resource over the limit is not held whole
    /// in memory first.
    pub(crate) fn compile_pixels(&mut self, rgba: &[u8], w: u32, h: u32, kind: ImageKind) -> Result<ImageRef, String> {
        // A color image without a transparent pixel compiles to the opaque one's file: one key, one compile.
        let kind = if kind == ImageKind::Color && rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
            ImageKind::Opaque
        } else {
            kind
        };
        let mut key = Sha256::new();
        key.update(CACHE_KEY);
        key.update([kind as u8]);
        key.update(w.to_le_bytes());
        key.update(h.to_le_bytes());
        key.update(rgba);
        let key: [u8; 32] = key.finalize().into();
        if let Some(image) = self.compiled.get(&key) {
            return Ok(*image);
        }
        let cached = self.cache.as_deref().and_then(|dir| read_cached(dir, &key, w, h));
        let bytes = cached.unwrap_or_else(|| {
            let bytes = encode(rgba, w, h, kind);
            if let Some(dir) = &self.cache {
                write_cached(dir, &key, &bytes);
            }
            bytes
        });
        let sha256: [u8; 32] = Sha256::digest(&bytes).into();
        if !self.files.iter().any(|f| f.sha256 == sha256) {
            self.total += bytes.len() as u64;
            if self.total > MAX_CLIENT_RESOURCE_SIZE {
                return Err(format!(
                    "the compiled images come to over {MAX_CLIENT_RESOURCE_SIZE} bytes, the client files of a resource"
                ));
            }
            self.files.push(ImageFile { sha256, bytes });
        }
        let image = ImageRef {
            sha256,
            data_bytes: data_bytes(w, h),
        };
        self.compiled.insert(key, image);
        Ok(image)
    }

    /// Every distinct image file compiled so far, in the order of their first use.
    pub(crate) fn into_files(self) -> Vec<ImageFile> {
        self.files
    }

    #[cfg(test)]
    pub(crate) fn file(&self, sha256: &[u8; 32]) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|f| f.sha256 == *sha256)
            .map(|f| f.bytes.as_slice())
    }
}

/// A stand-in image file told apart by `seed`, for tests of what names image files.
#[cfg(test)]
pub(crate) fn test_image(seed: u8) -> (ImageRef, ImageFile) {
    let bytes = vec![seed; 8];
    let sha256: [u8; 32] = Sha256::digest(&bytes).into();
    (ImageRef { sha256, data_bytes: 16 }, ImageFile { sha256, bytes })
}

/// The image data of a compiled image of `w` x `h`: every level, from the sides rounded up to multiples of 4.
pub(crate) fn data_bytes(w: u32, h: u32) -> u64 {
    let (mut w, mut h) = (u64::from(w.div_ceil(4) * 4), u64::from(h.div_ceil(4) * 4));
    let mut total = 0;
    loop {
        total += w.div_ceil(4) * h.div_ceil(4) * BLOCK_BYTES;
        if w == 1 && h == 1 {
            return total;
        }
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
}

fn path_of(dir: &Path, key: &[u8; 32]) -> PathBuf {
    let name: String = key.iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{name}.image"))
}

/// A cached file of an image of `w` x `h`, when it is there and whole.
fn read_cached(dir: &Path, key: &[u8; 32], w: u32, h: u32) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path_of(dir, key)).ok()?;
    let whole = bytes.len() as u64 == HEADER as u64 + data_bytes(w, h)
        && bytes.starts_with(MAGIC)
        && bytes[4..8] == VERSION.to_le_bytes();
    whole.then_some(bytes)
}

/// Writes a cache entry through a temporary file: a reader sees the whole file or none. A cache that cannot be written
/// costs time only.
fn write_cached(dir: &Path, key: &[u8; 32], bytes: &[u8]) {
    // Starts that run at once may write the same entry: each through a file of its own.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let path = path_of(dir, key);
    let temp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&temp, bytes))
        .and_then(|()| std::fs::rename(&temp, &path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        warn!("image cache {}: {e}", dir.display());
    }
}

// ---- decoding ----

/// The size of PNG or JPEG image `bytes`, `what` in errors, within the limits.
pub(crate) fn checked_image_size(bytes: &[u8], what: &str) -> Result<(u32, u32), String> {
    let (w, h) = image_size(bytes).ok_or_else(|| format!("{what} is not a PNG or a JPEG"))?;
    if w == 0 || h == 0 || w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
        return Err(format!("{what} is {w} x {h}, over {MAX_IMAGE_SIDE} pixels on a side"));
    }
    Ok((w, h))
}

/// The pixels of a PNG or a JPEG within the limits as RGBA, 8 bits a channel, with its size. The whole file is read, so
/// a broken one fails.
pub(crate) fn decode_image(bytes: &[u8], what: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let (w, h) = checked_image_size(bytes, what)?;
    let rgba = if bytes.starts_with(PNG_SIGNATURE) {
        decode_png(bytes, what)?
    } else {
        decode_jpeg(bytes, what)?
    };
    if rgba.len() as u64 != u64::from(w) * u64::from(h) * 4 {
        return Err(format!("{what} decodes to another size than its header gives"));
    }
    Ok((rgba, w, h))
}

/// The pixels of a PNG as RGBA, 8 bits a channel, row after row; a 16-bit PNG comes down to 8 bits. Every chunk is read
/// to the end. Its size was checked against the limits first.
fn decode_png(bytes: &[u8], what: &str) -> Result<Vec<u8>, String> {
    let broken = |e: png::DecodingError| format!("{what} is a broken PNG: {e}");
    let mut options = png::DecodeOptions::default();
    options.set_skip_ancillary_crc_failures(false);
    let mut decoder = png::Decoder::new_with_options(std::io::Cursor::new(bytes), options);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| format!("{what} is too large"))?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(broken)?;
    reader.finish().map_err(broken)?;
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(format!("{what} is a PNG of a kind that is not supported")),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for row in buf.chunks(info.line_size).take(h) {
        for p in row[..w * channels].chunks_exact(channels) {
            out.extend_from_slice(&match p {
                [v] => [*v, *v, *v, 255],
                [v, a] => [*v, *v, *v, *a],
                [r, g, b] => [*r, *g, *b, 255],
                [r, g, b, a] => [*r, *g, *b, *a],
                _ => unreachable!("chunks of 1..4"),
            });
        }
    }
    Ok(out)
}

/// RGBA pixels, 8 bits a channel, `w` x `h` of them, as a PNG.
pub(crate) fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(rgba).expect("pixels");
    writer.finish().expect("end");
    out
}

fn decode_jpeg(bytes: &[u8], what: &str) -> Result<Vec<u8>, String> {
    let options = DecoderOptions::new_safe()
        .set_max_width(MAX_IMAGE_SIDE as usize)
        .set_max_height(MAX_IMAGE_SIDE as usize)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    JpegDecoder::new_with_options(ZCursor::new(bytes), options)
        .decode()
        .map_err(|e| format!("{what} is a broken JPEG: {e:?}"))
}

/// The width and height of a PNG or a baseline or progressive JPEG.
pub(crate) fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(PNG_SIGNATURE) && b.get(12..16) == Some(b"IHDR") {
        let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
        return Some((w, h));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        while at + 4 <= b.len() {
            if b[at] != 0xFF {
                return None;
            }
            let marker = b[at + 1];
            let len = usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
            if matches!(marker, 0xC0..=0xC2) {
                let h = u16::from_be_bytes(b.get(at + 5..at + 7)?.try_into().ok()?);
                let w = u16::from_be_bytes(b.get(at + 7..at + 9)?.try_into().ok()?);
                return Some((u32::from(w), u32::from(h)));
            }
            at += 2 + len;
        }
    }
    None
}

// ---- mips and compression ----

fn srgb_to_linear_table() -> [f32; 256] {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn unit(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn normalized([x, y, z]: [f32; 3]) -> [f32; 3] {
    let len = (x * x + y * y + z * z).sqrt();
    if len > 1e-6 {
        [x / len, y / len, z / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Pixels in the space their mips average in: linear light for color, the unit vector for a normal map.
fn to_working(rgba: &[u8], kind: ImageKind) -> Vec<[f32; 4]> {
    let table = srgb_to_linear_table();
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| match kind {
            ImageKind::Color => [
                table[r as usize],
                table[g as usize],
                table[b as usize],
                f32::from(a) / 255.0,
            ],
            ImageKind::Opaque => [table[r as usize], table[g as usize], table[b as usize], 1.0],
            ImageKind::Data => [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0],
            ImageKind::Normal => {
                let n = normalized([r, g, b].map(|c| f32::from(c) / 255.0 * 2.0 - 1.0));
                [n[0], n[1], n[2], 1.0]
            }
        })
        .collect()
}

fn from_working(level: &[[f32; 4]], kind: ImageKind) -> Vec<u8> {
    let mut out = Vec::with_capacity(level.len() * 4);
    for p in level {
        out.extend_from_slice(&match kind {
            ImageKind::Color | ImageKind::Opaque => [
                linear_to_srgb(p[0]),
                linear_to_srgb(p[1]),
                linear_to_srgb(p[2]),
                unit(p[3]),
            ],
            ImageKind::Data => [unit(p[0]), unit(p[1]), unit(p[2]), 255],
            ImageKind::Normal => [
                unit(p[0] * 0.5 + 0.5),
                unit(p[1] * 0.5 + 0.5),
                unit(p[2] * 0.5 + 0.5),
                255,
            ],
        });
    }
    out
}

/// `level` of `w` x `h` resampled to `to_w` x `to_h` by bilinear filtering. Color is weighted by its alpha, as in
/// `downsample`.
fn resample(level: &[[f32; 4]], w: u32, h: u32, to_w: u32, to_h: u32, kind: ImageKind) -> Vec<[f32; 4]> {
    let at = |x: usize, y: usize| level[y * w as usize + x];
    let axis = |i: u32, from: u32, to: u32| {
        let s = ((i as f32 + 0.5) * from as f32 / to as f32 - 0.5).clamp(0.0, (from - 1) as f32);
        let lo = s.floor() as usize;
        (lo, (lo + 1).min(from as usize - 1), s - lo as f32)
    };
    let mut out = Vec::with_capacity(to_w as usize * to_h as usize);
    for y in 0..to_h {
        let (y0, y1, fy) = axis(y, h, to_h);
        for x in 0..to_w {
            let (x0, x1, fx) = axis(x, w, to_w);
            let taps = [
                (at(x0, y0), (1.0 - fx) * (1.0 - fy)),
                (at(x1, y0), fx * (1.0 - fy)),
                (at(x0, y1), (1.0 - fx) * fy),
                (at(x1, y1), fx * fy),
            ];
            let mut mean = [0.0f32; 4];
            let (mut weighted, mut alpha) = ([0.0f32; 3], 0.0f32);
            for (p, t) in taps {
                mean.iter_mut().zip(p).for_each(|(m, v)| *m += v * t);
                weighted.iter_mut().zip(p).for_each(|(m, v)| *m += v * p[3] * t);
                alpha += p[3] * t;
            }
            if kind == ImageKind::Color && alpha > 0.0 {
                mean[..3].iter_mut().zip(weighted).for_each(|(m, v)| *m = v / alpha);
            }
            out.push(mean);
        }
    }
    out
}

/// The next mip of `level` of `w` x `h`: each pixel the mean of the pixels above it, 2 x 2 or, on an odd side, 3 along
/// it, so no row or column drops out. Color is weighted by its alpha: a transparent pixel's color does not bleed in.
fn downsample(level: &[[f32; 4]], w: u32, h: u32, kind: ImageKind) -> Vec<[f32; 4]> {
    let (to_w, to_h) = ((w / 2).max(1), (h / 2).max(1));
    // The source pixels [first, last) above pixel `i` of `to`.
    let span = |i: u32, from: u32, to: u32| (i * from / to, ((i + 1) * from).div_ceil(to));
    let mut out = Vec::with_capacity(to_w as usize * to_h as usize);
    for y in 0..to_h {
        let (y0, y1) = span(y, h, to_h);
        for x in 0..to_w {
            let (x0, x1) = span(x, w, to_w);
            let (mut sum, mut weighted, mut alpha) = ([0.0f32; 4], [0.0f32; 3], 0.0f32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = level[sy as usize * w as usize + sx as usize];
                    sum.iter_mut().zip(p).for_each(|(s, v)| *s += v);
                    weighted.iter_mut().zip(p).for_each(|(s, v)| *s += v * p[3]);
                    alpha += p[3];
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f32;
            let mut mean = sum.map(|v| v / n);
            match kind {
                ImageKind::Normal => {
                    let n = normalized([mean[0], mean[1], mean[2]]);
                    mean = [n[0], n[1], n[2], 1.0];
                }
                ImageKind::Color if alpha > 0.0 => {
                    mean[..3].iter_mut().zip(weighted).for_each(|(m, v)| *m = v / alpha);
                }
                _ => {}
            }
            out.push(mean);
        }
    }
    out
}

/// The image file of `rgba` of `w` x `h` compiled as `kind`.
fn encode(rgba: &[u8], w: u32, h: u32, kind: ImageKind) -> Vec<u8> {
    let (bw, bh) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
    let mut level = to_working(rgba, kind);
    // The top level as given, so its pixels do not pass through the working space; only its alpha may go.
    let mut pixels = if (bw, bh) == (w, h) {
        let mut top = rgba.to_vec();
        if matches!(kind, ImageKind::Opaque | ImageKind::Data) {
            top.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        }
        Some(top)
    } else {
        level = resample(&level, w, h, bw, bh, kind);
        if kind == ImageKind::Normal {
            level.iter_mut().for_each(|p| {
                let n = normalized([p[0], p[1], p[2]]);
                *p = [n[0], n[1], n[2], 1.0];
            });
        }
        None
    };
    let alpha = kind == ImageKind::Color && rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
    let (format, flags) = match kind {
        ImageKind::Color | ImageKind::Opaque => (FORMAT_BC7, FLAG_SRGB),
        ImageKind::Data => (FORMAT_BC7, 0),
        ImageKind::Normal => (FORMAT_BC5, 0),
    };
    let mips = 32 - bw.max(bh).leading_zeros();
    let mut out = Vec::with_capacity(HEADER + data_bytes(w, h) as usize);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&[format, flags, mips as u8, 0]);
    // Sides are within MAX_IMAGE_SIDE.
    out.extend_from_slice(&(bw as u16).to_le_bytes());
    out.extend_from_slice(&(bh as u16).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let (mut lw, mut lh) = (bw, bh);
    loop {
        let bytes = pixels.take().unwrap_or_else(|| from_working(&level, kind));
        compress(&bytes, lw, lh, kind, alpha, &mut out);
        if lw == 1 && lh == 1 {
            return out;
        }
        level = downsample(&level, lw, lh, kind);
        (lw, lh) = ((lw / 2).max(1), (lh / 2).max(1));
    }
}

/// Appends the blocks of one level: its pixels padded to whole blocks by repeating the last row and column, compressed
/// in strips of block rows on every core.
fn compress(rgba: &[u8], w: u32, h: u32, kind: ImageKind, alpha: bool, out: &mut Vec<u8>) {
    let (pw, ph) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
    let channels: usize = if kind == ImageKind::Normal { 2 } else { 4 };
    let mut padded = Vec::with_capacity(pw as usize * ph as usize * channels);
    for y in 0..ph {
        let sy = y.min(h - 1) as usize;
        for x in 0..pw {
            let at = (sy * w as usize + x.min(w - 1) as usize) * 4;
            padded.extend_from_slice(&rgba[at..at + channels]);
        }
    }
    let block_rows = (ph / 4) as usize;
    let row_bytes = (pw / 4) as usize * BLOCK_BYTES as usize;
    let start = out.len();
    out.resize(start + block_rows * row_bytes, 0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(block_rows);
    let per = block_rows.div_ceil(threads);
    let settings = if alpha {
        intel_tex_2::bc7::alpha_basic_settings()
    } else {
        intel_tex_2::bc7::opaque_basic_settings()
    };
    let stride = pw as usize * channels;
    std::thread::scope(|s| {
        for (i, blocks) in out[start..].chunks_mut(per * row_bytes).enumerate() {
            let rows = blocks.len() / row_bytes * 4;
            let data = &padded[i * per * 4 * stride..][..rows * stride];
            let settings = &settings;
            s.spawn(move || {
                if kind == ImageKind::Normal {
                    let surface = intel_tex_2::RgSurface {
                        data,
                        width: pw,
                        height: rows as u32,
                        stride: stride as u32,
                    };
                    intel_tex_2::bc5::compress_blocks_into(&surface, blocks);
                } else {
                    let surface = intel_tex_2::RgbaSurface {
                        data,
                        width: pw,
                        height: rows as u32,
                        stride: stride as u32,
                    };
                    intel_tex_2::bc7::compress_blocks_into(settings, &surface, blocks);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(file: &[u8]) -> (u8, u8, u8, u16, u16) {
        (
            file[8],
            file[9],
            file[10],
            u16::from_le_bytes([file[12], file[13]]),
            u16::from_le_bytes([file[14], file[15]]),
        )
    }

    #[test]
    fn an_image_has_every_mip_down_to_one_pixel_in_its_kinds_format() {
        let mut c = ImageCompiler::default();
        let rgba: Vec<u8> = (0..64 * 32).flat_map(|i| [i as u8, 0x80, 0x40, 0xFF]).collect();
        for (kind, format, flags) in [
            (ImageKind::Color, FORMAT_BC7, FLAG_SRGB),
            (ImageKind::Opaque, FORMAT_BC7, FLAG_SRGB),
            (ImageKind::Data, FORMAT_BC7, 0),
            (ImageKind::Normal, FORMAT_BC5, 0),
        ] {
            let r = c.compile_pixels(&rgba, 64, 32, kind).unwrap();
            let file = c.file(&r.sha256).unwrap();
            assert_eq!(&file[..4], MAGIC);
            assert_eq!(header(file), (format, flags, 7, 64, 32));
            // 64x32 .. 1x1: 128 + 32 + 8 + 2 + 1 + 1 + 1 blocks.
            assert_eq!(r.data_bytes, 173 * 16);
            assert_eq!(file.len(), HEADER + 173 * 16);
        }
    }

    #[test]
    fn a_side_off_a_multiple_of_four_is_resampled_up_to_one() {
        let mut c = ImageCompiler::default();
        let r = c.compile_pixels(&[0xFF; 5 * 3 * 4], 5, 3, ImageKind::Color).unwrap();
        let file = c.file(&r.sha256).unwrap();
        // 8x4, 4x2, 2x1, 1x1: one block row each.
        assert_eq!(header(file), (FORMAT_BC7, FLAG_SRGB, 4, 8, 4));
        assert_eq!(file.len(), HEADER + (2 + 1 + 1 + 1) * 16);
        assert_eq!(r.data_bytes, data_bytes(5, 3));
    }

    #[test]
    fn the_same_pixels_and_kind_are_one_file_and_srgb_and_linear_two() {
        let mut c = ImageCompiler::default();
        let a = c.compile_pixels(&[0x10; 16 * 4], 4, 4, ImageKind::Color).unwrap();
        let b = c.compile_pixels(&[0x10; 16 * 4], 4, 4, ImageKind::Color).unwrap();
        let linear = c.compile_pixels(&[0x10; 16 * 4], 4, 4, ImageKind::Data).unwrap();
        assert_eq!(a, b);
        assert_ne!(a.sha256, linear.sha256);
        assert_eq!(header(c.file(&a.sha256).unwrap()).1, FLAG_SRGB);
        assert_eq!(header(c.file(&linear.sha256).unwrap()).1, 0);
        assert_eq!(c.into_files().len(), 2);
    }

    #[test]
    fn a_color_image_without_transparent_pixels_is_the_file_of_an_opaque_one() {
        let rgba: Vec<u8> = (0..12 * 8).flat_map(|i| [i as u8, 255 - i as u8, 40, 255]).collect();
        let mut c = ImageCompiler::default();
        let color = c.compile_pixels(&rgba, 12, 8, ImageKind::Color).unwrap();
        let opaque = c.compile_pixels(&rgba, 12, 8, ImageKind::Opaque).unwrap();
        assert_eq!(color, opaque);
        assert_eq!(c.compiled.len(), 1, "compiled once");
        assert_eq!(c.into_files().len(), 1);
    }

    #[test]
    fn color_mips_average_in_linear_light() {
        // Black and white columns: the 1x1 mip is half the light, sRGB 188, not 128.
        let rgba: Vec<u8> = (0..16)
            .flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] })
            .collect();
        let level = to_working(&rgba, ImageKind::Color);
        let half = downsample(&downsample(&level, 4, 4, ImageKind::Color), 2, 2, ImageKind::Color);
        assert_eq!(from_working(&half, ImageKind::Color)[..4], [188, 188, 188, 255]);
    }

    #[test]
    fn an_odd_side_keeps_its_last_column_and_transparent_color_does_not_bleed() {
        // 3 x 1 to 1 x 1: the last column counts.
        let level = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [0.9, 0.9, 0.9, 1.0]];
        let mip = downsample(&level, 3, 1, ImageKind::Data);
        assert!((mip[0][0] - 0.3).abs() < 1e-6);
        // Opaque white beside transparent black: the color stays white, the alpha halves.
        let level = [[1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 0.0]];
        let mip = downsample(&level, 2, 1, ImageKind::Color);
        assert_eq!(mip[0], [1.0, 1.0, 1.0, 0.5]);
        // The same when a side is resampled to a multiple of 4.
        let level = [[0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 0.0]];
        let wide = resample(&level, 3, 1, 4, 1, ImageKind::Color);
        assert!(wide.iter().filter(|p| p[3] > 0.0).all(|p| p[..3] == [1.0, 1.0, 1.0]));
    }

    #[test]
    fn the_cache_returns_the_file_it_kept() {
        let dir = std::env::temp_dir().join(format!("dlmp-image-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rgba: Vec<u8> = (0..32 * 32 * 4).map(|i| (i * 7) as u8).collect();
        let first = ImageCompiler::new(Some(dir.clone()))
            .compile_pixels(&rgba, 32, 32, ImageKind::Color)
            .unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let again = ImageCompiler::new(Some(dir.clone()))
            .compile_pixels(&rgba, 32, 32, ImageKind::Color)
            .unwrap();
        assert_eq!(first, again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_or_oversized_images_are_refused() {
        let mut c = ImageCompiler::default();
        assert!(c.compile_encoded(b"not an image", ImageKind::Color, "x").is_err());
        let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 4, 0, 4, 0, 0, 0, 0, 0];
        assert!(c.compile_encoded(jpeg, ImageKind::Color, "x").is_err());
        let big: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0x08, 0x01, 0, 4, 0, 0, 0, 0, 0];
        assert!(checked_image_size(big, "x").unwrap_err().contains("over 2048"));
    }
}
