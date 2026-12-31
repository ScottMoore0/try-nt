use std::fmt;
use std::io::Cursor;

pub const DIB_HEADER_SIZE: usize = 40;
pub const DIB_V4_HEADER_SIZE: usize = 108;
pub const DIB_V5_HEADER_SIZE: usize = 124;
const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;

pub const MAX_DIB_SIDE: u32 = 16_384;
pub const MAX_CLIPBOARD_PIXELS: u64 = 32 << 20;
pub const MAX_CLIPBOARD_DIB_BYTES: usize =
    (4 * MAX_CLIPBOARD_PIXELS as usize) + DIB_V5_HEADER_SIZE + 1024;

#[derive(Debug)]
pub struct DibError(pub String);

impl fmt::Display for DibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DibError {}

fn rd_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn rd_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn rd_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn size_allowed(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= MAX_DIB_SIDE && h <= MAX_DIB_SIDE && (w as u64) * (h as u64) <= MAX_CLIPBOARD_PIXELS
}

fn mask_shift_and_max(mask: u32) -> Option<(u32, u32)> {
    if mask == 0 {
        return Some((0, 0));
    }
    let shift = mask.trailing_zeros();
    let shifted = mask >> shift;
    if (shifted & (shifted + 1)) != 0 {
        return None;
    }
    Some((shift, shifted))
}

fn extract_channel(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let raw = (v & mask) >> shift;
    ((raw as u64 * 255 + (max as u64 / 2)) / max as u64) as u8
}

fn valid_masks(r: u32, g: u32, b: u32, a: u32, bpp: u16) -> bool {
    if r == 0 || g == 0 || b == 0 {
        return false;
    }
    if (r & g) != 0 || (r & b) != 0 || (g & b) != 0 || ((r | g | b) & a) != 0 {
        return false;
    }
    let limit = if bpp == 16 { 0xffffu32 } else { u32::MAX };
    if ((r | g | b | a) & !limit) != 0 {
        return false;
    }
    mask_shift_and_max(r).is_some()
        && mask_shift_and_max(g).is_some()
        && mask_shift_and_max(b).is_some()
        && mask_shift_and_max(a).is_some()
}

pub fn dib_to_png(dib: &[u8]) -> Result<(Vec<u8>, u32, u32), DibError> {
    if dib.len() < DIB_HEADER_SIZE || dib.len() > MAX_CLIPBOARD_DIB_BYTES {
        return Err(DibError("invalid DIB length".into()));
    }
    let hdr_size = rd_u32(dib, 0) as usize;
    if !matches!(hdr_size, DIB_HEADER_SIZE | DIB_V4_HEADER_SIZE | DIB_V5_HEADER_SIZE)
        || hdr_size > dib.len()
    {
        return Err(DibError(format!("unsupported DIB header size {hdr_size}")));
    }
    let width_i = rd_i32(dib, 4);
    let height_i = rd_i32(dib, 8);
    if width_i <= 0 || height_i == 0 || height_i == i32::MIN {
        return Err(DibError("invalid DIB dimensions".into()));
    }
    let top_down = height_i < 0;
    let width = width_i as u32;
    let height = height_i.unsigned_abs();
    if !size_allowed(width, height) {
        return Err(DibError(format!("DIB dimensions {width}x{height} out of bounds")));
    }
    let planes = rd_u16(dib, 12);
    let bpp = rd_u16(dib, 14);
    let compression = rd_u32(dib, 16);
    let colors_used = rd_u32(dib, 32);
    if planes != 1 || !matches!(compression, BI_RGB | BI_BITFIELDS) {
        return Err(DibError("unsupported planes or compression".into()));
    }
    if compression == BI_BITFIELDS && bpp != 16 && bpp != 32 {
        return Err(DibError("BI_BITFIELDS requires 16 or 32 bpp".into()));
    }
    if !matches!(bpp, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(DibError(format!("unsupported bpp {bpp}")));
    }

    let mut off = hdr_size;
    let (mut rm, mut gm, mut bm, mut am) = if bpp == 16 {
        (0x7c00u32, 0x03e0u32, 0x001fu32, 0u32)
    } else {
        (0x00ff_0000u32, 0x0000_ff00u32, 0x0000_00ffu32, 0u32)
    };
    if compression == BI_BITFIELDS {
        let mask_off = if hdr_size == DIB_HEADER_SIZE {
            if off + 12 > dib.len() {
                return Err(DibError("truncated bitfield masks".into()));
            }
            let m = off;
            off += 12;
            m
        } else {
            40
        };
        rm = rd_u32(dib, mask_off);
        gm = rd_u32(dib, mask_off + 4);
        bm = rd_u32(dib, mask_off + 8);
        if hdr_size != DIB_HEADER_SIZE {
            am = rd_u32(dib, 52);
        }
    } else if hdr_size != DIB_HEADER_SIZE && bpp == 32 {
        am = rd_u32(dib, 52);
    }
    if (bpp == 16 || bpp == 32) && !valid_masks(rm, gm, bm, am, bpp) {
        return Err(DibError("invalid channel masks".into()));
    }

    let mut palette = Vec::new();
    let pal_count = if bpp <= 8 {
        let c = if colors_used == 0 { 1u32 << bpp } else { colors_used };
        if c > (1u32 << bpp) {
            return Err(DibError("palette too large".into()));
        }
        c as usize
    } else {
        colors_used as usize
    };
    let pal_bytes = pal_count.checked_mul(4).ok_or_else(|| DibError("palette overflow".into()))?;
    if off + pal_bytes > dib.len() {
        return Err(DibError("truncated palette".into()));
    }
    if bpp <= 8 {
        palette.reserve_exact(pal_count);
        for i in 0..pal_count {
            let p = &dib[off + i * 4..off + i * 4 + 4];
            palette.push([p[2], p[1], p[0], 255]);
        }
    }
    off += pal_bytes;

    let stride = (((width as u64) * (bpp as u64)).div_ceil(32) * 4) as usize;
    let img_bytes = stride.checked_mul(height as usize).ok_or_else(|| DibError("size overflow".into()))?;
    if off + img_bytes > dib.len() {
        return Err(DibError("truncated pixel data".into()));
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..height as usize {
        let src_y = if top_down { y } else { (height as usize) - 1 - y };
        let row = &dib[off + src_y * stride..off + (src_y + 1) * stride];
        let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        match bpp {
            1 => {
                for x in 0..width as usize {
                    let idx = ((row[x / 8] >> (7 - (x % 8))) & 1) as usize;
                    let c = *palette.get(idx).unwrap_or(&[0, 0, 0, 255]);
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&c);
                }
            }
            4 => {
                for x in 0..width as usize {
                    let idx = if x % 2 == 0 { row[x / 2] >> 4 } else { row[x / 2] & 0x0f } as usize;
                    let c = *palette.get(idx).unwrap_or(&[0, 0, 0, 255]);
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&c);
                }
            }
            8 => {
                for x in 0..width as usize {
                    let c = *palette.get(row[x] as usize).unwrap_or(&[0, 0, 0, 255]);
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&c);
                }
            }
            16 => {
                for x in 0..width as usize {
                    let v = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]) as u32;
                    let a = if am != 0 { extract_channel(v, am) } else { 255 };
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[
                        extract_channel(v, rm),
                        extract_channel(v, gm),
                        extract_channel(v, bm),
                        a,
                    ]);
                }
            }
            24 => {
                for x in 0..width as usize {
                    dst_row[x * 4] = row[x * 3 + 2];
                    dst_row[x * 4 + 1] = row[x * 3 + 1];
                    dst_row[x * 4 + 2] = row[x * 3];
                    dst_row[x * 4 + 3] = 255;
                }
            }
            32 => {
                let mut any_nonzero_alpha = false;
                for x in 0..width as usize {
                    let v = u32::from_le_bytes([row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]]);
                    let a = if am != 0 {
                        let av = extract_channel(v, am);
                        if av != 0 {
                            any_nonzero_alpha = true;
                        }
                        av
                    } else {
                        255
                    };
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[
                        extract_channel(v, rm),
                        extract_channel(v, gm),
                        extract_channel(v, bm),
                        a,
                    ]);
                }
                if am != 0 && !any_nonzero_alpha {
                    for x in 0..width as usize {
                        dst_row[x * 4 + 3] = 255;
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| DibError(e.to_string()))?;
    writer.write_image_data(&rgba).map_err(|e| DibError(e.to_string()))?;
    drop(writer);
    Ok((out, width, height))
}

/// Decodes PNG into a bottom-up 32-bit BGRA `BITMAPINFOHEADER` DIB suitable for `CF_DIB`.
pub fn png_to_dib(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), DibError> {
    let mut dec = png::Decoder::new(Cursor::new(png_bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| DibError(e.to_string()))?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if !size_allowed(w, h) {
        return Err(DibError(format!("PNG dimensions {w}x{h} out of bounds")));
    }
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or_else(|| DibError("png buf overflow".into()))?];
    let frame = reader.next_frame(&mut buf).map_err(|e| DibError(e.to_string()))?;
    let src = &buf[..frame.buffer_size()];
    let stride = (w as usize) * 4;
    let img_bytes = stride * (h as usize);
    let mut dib = vec![0u8; DIB_HEADER_SIZE + img_bytes];
    dib[0..4].copy_from_slice(&(DIB_HEADER_SIZE as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(h as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32u16.to_le_bytes());
    dib[16..20].copy_from_slice(&BI_RGB.to_le_bytes());
    dib[20..24].copy_from_slice(&(img_bytes as u32).to_le_bytes());

    let pixels = &mut dib[DIB_HEADER_SIZE..];
    for y in 0..h as usize {
        let dst_y = (h as usize) - 1 - y;
        let dst_row = &mut pixels[dst_y * stride..(dst_y + 1) * stride];
        match frame.color_type {
            png::ColorType::Rgba => {
                let s = &src[y * stride..(y + 1) * stride];
                for x in 0..w as usize {
                    dst_row[x * 4] = s[x * 4 + 2];
                    dst_row[x * 4 + 1] = s[x * 4 + 1];
                    dst_row[x * 4 + 2] = s[x * 4];
                    dst_row[x * 4 + 3] = s[x * 4 + 3];
                }
            }
            png::ColorType::Rgb => {
                let s = &src[y * (w as usize) * 3..(y + 1) * (w as usize) * 3];
                for x in 0..w as usize {
                    dst_row[x * 4] = s[x * 3 + 2];
                    dst_row[x * 4 + 1] = s[x * 3 + 1];
                    dst_row[x * 4 + 2] = s[x * 3];
                    dst_row[x * 4 + 3] = 255;
                }
            }
            png::ColorType::Grayscale => {
                let s = &src[y * (w as usize)..(y + 1) * (w as usize)];
                for x in 0..w as usize {
                    let g = s[x];
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                let s = &src[y * (w as usize) * 2..(y + 1) * (w as usize) * 2];
                for x in 0..w as usize {
                    let g = s[x * 2];
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[g, g, g, s[x * 2 + 1]]);
                }
            }
            _ => return Err(DibError("unsupported PNG color type".into())),
        }
    }
    Ok((dib, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_png_roundtrip() {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[
                255, 0, 0, 255, 0, 255, 0, 255,
                0, 0, 255, 255, 255, 255, 0, 255,
            ])
            .unwrap();
        }
        let (dib, w, h) = png_to_dib(&png_bytes).unwrap();
        assert_eq!((w, h), (2, 2));
        let (png2, w2, h2) = dib_to_png(&dib).unwrap();
        assert_eq!((w2, h2), (2, 2));
        assert!(!png2.is_empty());
    }
}
