//! Reads a TXD file: a RenderWare texture dictionary of PC textures (Direct3D 8 and 9 rasters), each decoded from its
//! first mipmap level to RGBA pixels, 8 bits a channel, rows from the top.

use super::rw::{Chunk, Reader, chunks, file_chunks, find};

const ID_STRUCT: u32 = 0x01;
const ID_STRING: u32 = 0x02;
const ID_TEXTURE_NATIVE: u32 = 0x15;
const ID_TEXTURE_DICTIONARY: u32 = 0x16;

const PLATFORM_D3D8: u32 = 8;
const PLATFORM_D3D9: u32 = 9;

const FORMAT_MASK: u32 = 0x0F00;
const FORMAT_1555: u32 = 0x0100;
const FORMAT_565: u32 = 0x0200;
const FORMAT_4444: u32 = 0x0300;
const FORMAT_LUM8: u32 = 0x0400;
const FORMAT_8888: u32 = 0x0500;
const FORMAT_888: u32 = 0x0600;
const FORMAT_555: u32 = 0x0A00;
const FORMAT_PAL8: u32 = 0x2000;
const FORMAT_PAL4: u32 = 0x4000;

const FOURCC_DXT1: u32 = u32::from_le_bytes(*b"DXT1");
const FOURCC_DXT2: u32 = u32::from_le_bytes(*b"DXT2");
const FOURCC_DXT3: u32 = u32::from_le_bytes(*b"DXT3");
const FOURCC_DXT4: u32 = u32::from_le_bytes(*b"DXT4");
const FOURCC_DXT5: u32 = u32::from_le_bytes(*b"DXT5");
/// Direct3D's 16-bit luminance with alpha, which has no raster format of its own.
const D3DFMT_A8L8: u32 = 51;
/// Direct3D's 24-bit color, three bytes a pixel, where `FORMAT_888` otherwise takes four.
const D3DFMT_R8G8B8: u32 = 20;

/// Textures past this side are refused before their pixels are read.
const MAX_SIDE: u32 = 4096;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The textures of a TXD file that decode, and the name of each one that does not with the reason.
pub(super) struct Dictionary {
    pub textures: Vec<Texture>,
    pub skipped: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Dxt1 { alpha: bool },
    Dxt3,
    Dxt5,
    Raw(u32),
    Rgb24,
    LumAlpha,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Dictionary, String> {
    let top = file_chunks(bytes);
    let dict = top
        .iter()
        .find(|c| c.id == ID_TEXTURE_DICTIONARY)
        .ok_or_else(|| "the file is not a TXD: it has no texture dictionary".to_owned())?;
    let parts = chunks(dict.body)?;
    let _ = find(&parts, ID_STRUCT, "texture dictionary")?;
    let mut out = Dictionary {
        textures: Vec::new(),
        skipped: Vec::new(),
    };
    for native in parts.iter().filter(|c| c.id == ID_TEXTURE_NATIVE) {
        match read_native(native)? {
            Ok(t) => out.textures.push(t),
            Err(skipped) => out.skipped.push(skipped),
        }
    }
    Ok(out)
}

/// A texture, or its name and why it is not decoded; Err for a file that is broken.
fn read_native(c: &Chunk) -> Result<Result<Texture, (String, String)>, String> {
    let parts = chunks(c.body)?;
    let mut r = Reader::new(find(&parts, ID_STRUCT, "texture")?.body);
    let platform = r.u32()?;
    if platform != PLATFORM_D3D8 && platform != PLATFORM_D3D9 {
        // A console texture has a layout of its own: the name is in a string chunk (PS2) or, as on PC, after the
        // filter in the struct (Xbox).
        let name = match parts.iter().find(|c| c.id == ID_STRING) {
            Some(c) => fixed_string(c.body),
            None => r
                .skip(4)
                .and_then(|()| r.bytes(32))
                .map(fixed_string)
                .unwrap_or_default(),
        };
        return Ok(Err((name, "it is built for a console, not for PC".to_owned())));
    }
    let _filter = r.u32()?;
    let name = fixed_string(r.bytes(32)?);
    let _mask = r.bytes(32)?;
    let raster = r.u32()?;
    let alpha_or_format = r.u32()?;
    let width = u32::from(r.u16()?);
    let height = u32::from(r.u16()?);
    let _depth = r.u8()?;
    let levels = r.u8()?;
    let _raster_type = r.u8()?;
    let compression_or_flags = r.u8()?;
    let skip = |why: &str| Ok(Err((name.clone(), why.to_owned())));
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || levels == 0 {
        return skip("its size is broken");
    }
    if raster & FORMAT_PAL4 != 0 {
        return skip("it has a 16-color palette, which the import does not read");
    }
    let palette = if raster & FORMAT_PAL8 != 0 {
        Some(r.bytes(256 * 4)?)
    } else {
        None
    };
    let encoding = if platform == PLATFORM_D3D8 {
        match compression_or_flags {
            0 => Encoding::Raw(raster & FORMAT_MASK),
            1 => Encoding::Dxt1 {
                alpha: alpha_or_format != 0,
            },
            2 | 3 => Encoding::Dxt3,
            4 | 5 => Encoding::Dxt5,
            _ => return skip("its compression is not one of DXT1, DXT3 and DXT5"),
        }
    } else {
        let has_alpha = compression_or_flags & 1 != 0;
        match alpha_or_format {
            FOURCC_DXT1 => Encoding::Dxt1 { alpha: has_alpha },
            FOURCC_DXT2 | FOURCC_DXT3 => Encoding::Dxt3,
            FOURCC_DXT4 | FOURCC_DXT5 => Encoding::Dxt5,
            D3DFMT_A8L8 => Encoding::LumAlpha,
            D3DFMT_R8G8B8 => Encoding::Rgb24,
            _ if compression_or_flags & 8 != 0 => return skip("its compression is not one of DXT1, DXT3 and DXT5"),
            _ => Encoding::Raw(raster & FORMAT_MASK),
        }
    };
    let size = r.u32()? as usize;
    let data = r.bytes(size)?;
    let rgba = match decode(encoding, palette, width, height, data) {
        Some(rgba) => rgba,
        None if matches!(encoding, Encoding::Raw(_)) && palette.is_none() => {
            return skip("its pixel format is not one the import reads");
        }
        None => return Err(format!("texture '{name}' of the TXD is cut short")),
    };
    Ok(Ok(Texture {
        name,
        width,
        height,
        rgba,
    }))
}

fn fixed_string(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// The pixels of the first level; None when `data` is short or the format unknown.
fn decode(encoding: Encoding, palette: Option<&[u8]>, w: u32, h: u32, data: &[u8]) -> Option<Vec<u8>> {
    let (w, h) = (w as usize, h as usize);
    let pixels = w * h;
    let mut out = vec![0u8; pixels * 4];
    if let Some(palette) = palette {
        let indices = data.get(..pixels)?;
        for (p, &i) in out.as_chunks_mut::<4>().0.iter_mut().zip(indices) {
            let i = usize::from(i) * 4;
            p.copy_from_slice(&palette[i..i + 4]);
        }
        return Some(out);
    }
    let block_bytes = match encoding {
        Encoding::Dxt1 { .. } => 8,
        Encoding::Dxt3 | Encoding::Dxt5 => 16,
        Encoding::LumAlpha => {
            for (p, la) in out
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(data.get(..pixels * 2)?.as_chunks::<2>().0)
            {
                p.copy_from_slice(&[la[0], la[0], la[0], la[1]]);
            }
            return Some(out);
        }
        Encoding::Raw(format) => {
            let bytes_per_pixel = match format {
                FORMAT_8888 | FORMAT_888 => 4,
                FORMAT_1555 | FORMAT_565 | FORMAT_4444 | FORMAT_555 => 2,
                FORMAT_LUM8 => 1,
                _ => return None,
            };
            return decode_raw(format, bytes_per_pixel, out, data);
        }
        Encoding::Rgb24 => return decode_raw(FORMAT_888, 3, out, data),
    };
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let blocks = data.get(..bw * bh * block_bytes)?;
    for (k, block) in blocks.chunks_exact(block_bytes).enumerate() {
        let (bx, by) = (k % bw * 4, k / bw * 4);
        let texels = match encoding {
            Encoding::Dxt1 { alpha } => color_block(block, Some(alpha)),
            Encoding::Dxt3 => {
                let mut t = color_block(&block[8..], None);
                for (i, p) in t.iter_mut().enumerate() {
                    let nibble = (block[i / 2] >> (4 * (i % 2))) & 0xF;
                    p[3] = nibble * 17;
                }
                t
            }
            _ => {
                let mut t = color_block(&block[8..], None);
                let alphas = alpha_block(&block[..8]);
                for (p, a) in t.iter_mut().zip(alphas) {
                    p[3] = a;
                }
                t
            }
        };
        for (i, texel) in texels.iter().enumerate() {
            let (x, y) = (bx + i % 4, by + i / 4);
            if x < w && y < h {
                let at = (y * w + x) * 4;
                out[at..at + 4].copy_from_slice(texel);
            }
        }
    }
    Some(out)
}

/// `out` filled with the pixels of `data`, `bytes_per_pixel` each in the raster format `format`.
fn decode_raw(format: u32, bytes_per_pixel: usize, mut out: Vec<u8>, data: &[u8]) -> Option<Vec<u8>> {
    let src = data.get(..out.len() / 4 * bytes_per_pixel)?;
    for (p, s) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.chunks_exact(bytes_per_pixel))
    {
        p.copy_from_slice(&raw_pixel(format, s));
    }
    Some(out)
}

fn raw_pixel(format: u32, s: &[u8]) -> [u8; 4] {
    let word = || u16::from_le_bytes([s[0], s[1]]);
    let bits = |v: u16, shift: u16, width: u16| -> u8 {
        let max = (1u32 << width) - 1;
        ((u32::from((v >> shift) & max as u16) * 255 + max / 2) / max) as u8
    };
    match format {
        FORMAT_8888 => [s[2], s[1], s[0], s[3]],
        FORMAT_888 => [s[2], s[1], s[0], 255],
        FORMAT_565 => {
            let v = word();
            [bits(v, 11, 5), bits(v, 5, 6), bits(v, 0, 5), 255]
        }
        FORMAT_1555 => {
            let v = word();
            [
                bits(v, 10, 5),
                bits(v, 5, 5),
                bits(v, 0, 5),
                if v & 0x8000 != 0 { 255 } else { 0 },
            ]
        }
        FORMAT_555 => {
            let v = word();
            [bits(v, 10, 5), bits(v, 5, 5), bits(v, 0, 5), 255]
        }
        FORMAT_4444 => {
            let v = word();
            [bits(v, 8, 4), bits(v, 4, 4), bits(v, 0, 4), bits(v, 12, 4)]
        }
        _ => [s[0], s[0], s[0], 255],
    }
}

fn rgb565(v: u16) -> [u8; 3] {
    let r = (v >> 11) & 0x1F;
    let g = (v >> 5) & 0x3F;
    let b = v & 0x1F;
    [
        ((r << 3) | (r >> 2)) as u8,
        ((g << 2) | (g >> 4)) as u8,
        ((b << 3) | (b >> 2)) as u8,
    ]
}

/// The 16 texels of a DXT color block, rows from the top. `dxt1` is Some for a DXT1 block, with whether the texture has
/// alpha: such a block whose first color is not above the second has three colors and a transparent fourth, black
/// where the texture has no alpha. The color block of DXT3 and DXT5 (None) always has four colors.
fn color_block(b: &[u8], dxt1: Option<bool>) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let (p0, p1) = (rgb565(c0), rgb565(c1));
    let mix = |a: u8, b: u8, wa: u16, wb: u16| ((u16::from(a) * wa + u16::from(b) * wb) / (wa + wb)) as u8;
    let palette: [[u8; 4]; 4] = if c0 > c1 || dxt1.is_none() {
        [
            opaque(p0),
            opaque(p1),
            opaque([0, 1, 2].map(|k| mix(p0[k], p1[k], 2, 1))),
            opaque([0, 1, 2].map(|k| mix(p0[k], p1[k], 1, 2))),
        ]
    } else {
        [
            opaque(p0),
            opaque(p1),
            opaque([0, 1, 2].map(|k| mix(p0[k], p1[k], 1, 1))),
            [0, 0, 0, if dxt1 == Some(true) { 0 } else { 255 }],
        ]
    };
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    std::array::from_fn(|i| palette[((bits >> (2 * i)) & 3) as usize])
}

fn opaque(c: [u8; 3]) -> [u8; 4] {
    [c[0], c[1], c[2], 255]
}

/// The 16 alphas of a DXT5 alpha block, rows from the top.
fn alpha_block(b: &[u8]) -> [u8; 16] {
    let (a0, a1) = (u16::from(b[0]), u16::from(b[1]));
    let mut palette = [0u8; 8];
    palette[0] = b[0];
    palette[1] = b[1];
    if a0 > a1 {
        for i in 1..7u16 {
            palette[usize::from(i) + 1] = ((a0 * (7 - i) + a1 * i) / 7) as u8;
        }
    } else {
        for i in 1..5u16 {
            palette[usize::from(i) + 1] = ((a0 * (5 - i) + a1 * i) / 5) as u8;
        }
        palette[6] = 0;
        palette[7] = 255;
    }
    let mut bits = 0u64;
    for (k, &byte) in b[2..8].iter().enumerate() {
        bits |= u64::from(byte) << (8 * k);
    }
    std::array::from_fn(|i| palette[((bits >> (3 * i)) & 7) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxt1_palette_and_transparent_color() {
        // c0 = pure red, c1 = pure blue; c0 > c1 so four opaque colors.
        let red = 0xF800u16.to_le_bytes();
        let blue = 0x001Fu16.to_le_bytes();
        let block = [red[0], red[1], blue[0], blue[1], 0b1110_0100, 0, 0, 0];
        let t = color_block(&block, Some(false));
        assert_eq!(t[0], [255, 0, 0, 255]);
        assert_eq!(t[1], [0, 0, 255, 255]);
        assert_eq!(t[2], [170, 0, 85, 255]);
        assert_eq!(t[3], [85, 0, 170, 255]);
        // c0 <= c1: the fourth color is transparent where the texture has alpha.
        let block = [blue[0], blue[1], red[0], red[1], 0b11, 0, 0, 0];
        assert_eq!(color_block(&block, Some(true))[0], [0, 0, 0, 0]);
        assert_eq!(color_block(&block, Some(false))[0], [0, 0, 0, 255]);
        // The color block of DXT3 and DXT5 keeps four colors whatever their order.
        let block = [blue[0], blue[1], red[0], red[1], 0b1110_0100, 0, 0, 0];
        let t = color_block(&block, None);
        assert_eq!(t[2], [85, 0, 170, 255]);
        assert_eq!(t[3], [170, 0, 85, 255]);
    }

    #[test]
    fn skips_a_console_texture_by_its_name() {
        let chunk = |id: u32, body: &[u8]| {
            let mut c = id.to_le_bytes().to_vec();
            c.extend((body.len() as u32).to_le_bytes());
            c.extend(0x1803_FFFFu32.to_le_bytes());
            c.extend(body);
            c
        };
        let mut body = chunk(ID_STRUCT, b"PS2\0\x06\x11\0\0");
        body.extend(chunk(ID_STRING, b"wheel\0\0\0"));
        let native = Chunk {
            id: ID_TEXTURE_NATIVE,
            stamp: 0x1803_FFFF,
            body: &body,
        };
        let (name, why) = read_native(&native).expect("a whole texture").expect_err("skipped");
        assert_eq!(name, "wheel");
        assert!(why.contains("console"), "{why}");
    }

    #[test]
    fn dxt5_alpha_ramp() {
        // a0 = 255, a1 = 0, indices 0, 1, 2 for the first three texels.
        let block = [255, 0, 0b10_001_000, 0, 0, 0, 0, 0];
        let a = alpha_block(&block);
        assert_eq!(&a[..3], &[255, 0, 218]);
    }

    #[test]
    fn raw_formats() {
        assert_eq!(raw_pixel(FORMAT_8888, &[1, 2, 3, 4]), [3, 2, 1, 4]);
        assert_eq!(raw_pixel(FORMAT_565, &0xFFFFu16.to_le_bytes()), [255, 255, 255, 255]);
        assert_eq!(raw_pixel(FORMAT_1555, &0x7C00u16.to_le_bytes()), [255, 0, 0, 0]);
        assert_eq!(raw_pixel(FORMAT_4444, &0xF00Fu16.to_le_bytes()), [0, 0, 255, 255]);
        let packed = decode(Encoding::Rgb24, None, 2, 1, &[1, 2, 3, 4, 5, 6]).expect("two pixels");
        assert_eq!(packed, [3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
