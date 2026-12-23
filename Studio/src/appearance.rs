//! Firmware-owned appearance and wallpaper transactions, using the existing ABI.
use crate::{layout::fixed, protocol::Client, put16, put32, text, u32le, Result};
use std::path::Path;
pub const SIZE: usize = 240 * 320 * 2;
pub const THEMES: [&str; 4] = ["Graphite", "Violet", "Amber", "Daylight"];
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub slot: u8,
    pub used: bool,
    pub blocked: bool,
    pub generation: u32,
    pub crc: u32,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub theme: u8,
    pub boot: bool,
    pub slot: u8,
    pub flags: u8,
    pub saved_theme: u8,
    pub saved_boot: bool,
    pub saved_slot: u8,
    pub generation: u32,
}
impl Appearance {
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() != 12
            || b[0] > 3
            || b[1] > 1
            || (b[2] > 7 && b[2] != 255)
            || b[3] & !3 != 0
            || b[4] > 3
            || b[5] > 1
            || (b[6] > 7 && b[6] != 255)
            || b[7] != 0
        {
            return Err("Invalid appearance response".into());
        }
        Ok(Self {
            theme: b[0],
            boot: b[1] != 0,
            slot: b[2],
            flags: b[3],
            saved_theme: b[4],
            saved_boot: b[5] != 0,
            saved_slot: b[6],
            generation: u32le(b, 8),
        })
    }
    pub fn apply(&self, c: &mut Client, theme: u8, boot: bool, slot: u8) -> Result<Self> {
        if Self::decode(&c.request(38, &[])?)? != *self {
            return Err("Appearance changed; refresh first".into());
        }
        let mut b = vec![theme, boot as u8, slot, 0];
        put32(&mut b, self.generation);
        let r = Self::decode(&c.request(39, &b)?)?;
        let v = Self::decode(&c.request(38, &[])?)?;
        if r != v
            || v.flags != 1
            || (v.theme, v.boot, v.slot) != (theme, boot, slot)
            || (v.saved_theme, v.saved_boot, v.saved_slot) != (theme, boot, slot)
        {
            return Err("Appearance readback mismatch".into());
        }
        Ok(v)
    }
}
pub fn directory(c: &mut Client) -> Result<Vec<Wall>> {
    let b = c.request(40, &[])?;
    parse_directory(&b)
}
fn parse_directory(b: &[u8]) -> Result<Vec<Wall>> {
    if b.len() != 356 || b[0] != 8 || b[1] > 8 || b[2] > 1 || b[3] != 0 {
        return Err("Invalid wallpaper directory".into());
    }
    let mut a = vec![];
    for (i, x) in b[4..].chunks_exact(44).enumerate() {
        let name = text(&x[12..]);
        let used = x[1] & 1 != 0;
        if x[0] as usize != i
            || x[1] & !3 != 0
            || x[2..4] != [0, 0]
            || (used && (name.is_empty() || u32le(x, 4) == 0))
            || (!used && (!name.is_empty() || u32le(x, 8) != 0))
        {
            return Err("Invalid wallpaper entry".into());
        }
        a.push(Wall {
            slot: x[0],
            used,
            blocked: x[1] & 2 != 0 || b[2] == 0,
            generation: u32le(x, 4),
            crc: u32le(x, 8),
            name,
        });
    }
    if a.iter().filter(|w| w.used).count() != b[1] as usize {
        return Err("Wallpaper count mismatch".into());
    }
    Ok(a)
}
fn fresh(c: &mut Client, w: &Wall) -> Result<()> {
    if directory(c)?.get(w.slot as usize) != Some(w) {
        return Err("Wallpaper slot changed; refresh first".into());
    }
    Ok(())
}
fn next(v: u32) -> u32 {
    v.wrapping_add(1).max(1)
}
pub fn download(c: &mut Client, w: &Wall) -> Result<Vec<u8>> {
    fresh(c, w)?;
    if !w.used {
        return Err("Wallpaper slot empty".into());
    }
    let mut out = vec![];
    for off in (0..SIZE).step_by(1024) {
        let mut q = vec![w.slot, 0];
        put16(&mut q, 1024);
        put32(&mut q, w.generation);
        put32(&mut q, w.crc);
        put32(&mut q, off as u32);
        let b = c.request(46, &q)?;
        if b.len() != 1024 {
            return Err("Short wallpaper readback".into());
        }
        out.extend(b);
    }
    if crc32fast::hash(&out) != w.crc {
        return Err("Wallpaper CRC mismatch".into());
    }
    fresh(c, w)?;
    Ok(out)
}
pub fn upload(c: &mut Client, w: &Wall, name: &str, pixels: &[u8]) -> Result<Wall> {
    fresh(c, w)?;
    if w.blocked || pixels.len() != SIZE {
        return Err("Wallpaper slot unavailable or invalid image".into());
    }
    let name = crate::workspace::clean_name(name, 31);
    let token = u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()).max(1);
    let crc = crc32fast::hash(pixels);
    let mut q = vec![w.slot, 0, 0, 0];
    put32(&mut q, w.generation);
    put32(&mut q, token);
    put32(&mut q, crc);
    fixed(&mut q, &name, 32);
    if !c.request(41, &q)?.is_empty() {
        return Err("Unexpected wallpaper begin reply".into());
    }
    let result = (|| {
        for off in (0..SIZE).step_by(1024) {
            let mut q = vec![];
            put32(&mut q, token);
            put32(&mut q, off as u32);
            q.extend(&pixels[off..off + 1024]);
            let b = c.request(42, &q)?;
            if b != ((off + 1024) as u32).to_le_bytes() {
                return Err("Wallpaper chunk mismatch".into());
            }
        }
        let a = parse_directory(&c.request(43, &token.to_le_bytes())?)?;
        let v = &a[w.slot as usize];
        if !v.used || v.crc != crc || v.name != name || v.generation != next(w.generation) {
            return Err("Wallpaper commit verification failed".into());
        }
        fresh(c, v)?;
        if download(c, v)? != pixels {
            return Err("Wallpaper saved bytes differ from uploaded image".into());
        }
        Ok(v.clone())
    })();
    if result.is_err() {
        let _ = c.request(44, &token.to_le_bytes());
    }
    result
}
pub fn delete(c: &mut Client, w: &Wall) -> Result<()> {
    fresh(c, w)?;
    if w.blocked || !w.used {
        return Err("Wallpaper not removable".into());
    }
    let mut b = vec![w.slot, 0, 0, 0];
    put32(&mut b, w.generation);
    let a = parse_directory(&c.request(45, &b)?)?;
    let v = &a[w.slot as usize];
    if v.used || v.generation != next(w.generation) {
        return Err("Wallpaper delete mismatch".into());
    }
    fresh(c, v)
}
pub fn prepare(path: &Path, fit: bool, anchor: usize) -> Result<Vec<u8>> {
    if path.metadata().map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024 {
        return Err("Wallpaper exceeds 4 MiB".into());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    prepare_reader(reader, fit, anchor)
}
/// Same bounded RGB565 preparation for the Python workspace's embedded original.
pub fn prepare_bytes(bytes: &[u8], fit: bool, anchor: usize) -> Result<Vec<u8>> {
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Wallpaper exceeds 4 MiB".into());
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    prepare_reader(reader, fit, anchor)
}
fn prepare_reader<R: std::io::BufRead + std::io::Seek>(
    mut reader: image::ImageReader<R>,
    fit: bool,
    anchor: usize,
) -> Result<Vec<u8>> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16000);
    limits.max_image_height = Some(16000);
    limits.max_alloc = Some(80 * 1024 * 1024);
    reader.limits(limits);
    let im = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = im.dimensions();
    if w as u64 * h as u64 > 16_000_000 {
        return Err("Wallpaper exceeds 16 megapixels".into());
    }
    let im = image::RgbImage::from_fn(w, h, |x, y| {
        let p = im.get_pixel(x, y).0;
        image::Rgb([
            ((p[0] as u16 * p[3] as u16) / 255) as u8,
            ((p[1] as u16 * p[3] as u16) / 255) as u8,
            ((p[2] as u16 * p[3] as u16) / 255) as u8,
        ])
    });
    let scale = if fit {
        (240. / w as f64).min(320. / h as f64)
    } else {
        (240. / w as f64).max(320. / h as f64)
    };
    let nw = (w as f64 * scale).round().max(1.) as u32;
    let nh = (h as f64 * scale).round().max(1.) as u32;
    if nw as u64 * nh as u64 > 16_000_000 {
        return Err("Image aspect ratio too large".into());
    }
    let im = image::imageops::resize(&im, nw, nh, image::imageops::FilterType::Lanczos3);
    let out = if fit {
        let mut out = image::RgbImage::new(240, 320);
        image::imageops::replace(
            &mut out,
            &im,
            ((240 - nw) / 2) as i64,
            ((320 - nh) / 2) as i64,
        );
        out
    } else {
        let x = match anchor {
            3 => 0,
            4 => nw - 240,
            _ => (nw - 240) / 2,
        };
        let y = match anchor {
            1 => 0,
            2 => nh - 320,
            _ => (nh - 320) / 2,
        };
        image::imageops::crop_imm(&im, x, y, 240, 320).to_image()
    };
    let mut data = vec![];
    for p in out.pixels() {
        let [r, g, b] = p.0;
        put16(
            &mut data,
            ((r as u16 & 248) << 8) | ((g as u16 & 252) << 3) | (b as u16 >> 3),
        );
    }
    Ok(data)
}
pub fn as_rgb(pixels: &[u8]) -> Result<image::RgbImage> {
    if pixels.len() != SIZE {
        return Err("Invalid wallpaper size".into());
    }
    let raw = pixels
        .chunks_exact(2)
        .flat_map(|p| {
            let v = u16::from_le_bytes(p.try_into().unwrap());
            [
                ((v >> 11) * 255 / 31) as u8,
                (((v >> 5) & 63) * 255 / 63) as u8,
                ((v & 31) * 255 / 31) as u8,
            ]
        })
        .collect::<Vec<_>>();
    image::RgbImage::from_raw(240, 320, raw).ok_or("Invalid image".into())
}
