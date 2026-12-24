use crate::{err, put16, put32, text, u16le, u32le, Result};
use serde::{Deserialize, Serialize};
pub const MAX: usize = 36864;
pub const ICON_NAMES: [&str; 13] = [
    "None",
    "Home",
    "Devices",
    "Settings",
    "Diagnostics",
    "Touch",
    "Keypad",
    "Info",
    "Sparkle",
    "Back",
    "Film",
    "Music",
    "Activities",
];
pub const TYPES: [&str; 10] = [
    "Command button",
    "Page link",
    "Label",
    "Icon",
    "Separator",
    "Battery",
    "Connection",
    "Start activity",
    "Stop activity",
    "Gesture touchpad",
];
pub const KEYS: [&str; 15] = [
    "1", "2", "3", "Power", "4", "5", "6", "Vol+", "7", "8", "9", "Vol-", "Ch+", "0", "Ch-",
];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Widget {
    pub kind: u8,
    pub repeat: bool,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub action: u16,
    pub icon: u16,
    pub bg: u16,
    pub fg: u16,
    pub edge: u16,
    pub font: u8,
    pub label: String,
    pub gesture: [u8; 6],
    pub threshold: u8,
    pub step: u8,
    pub hold: u16,
}
impl Widget {
    pub fn new(kind: u8, x: u8, y: u8) -> Self {
        Self {
            kind,
            repeat: false,
            x,
            y,
            w: if kind == 10 { 15 } else { 10 },
            h: if kind == 10 { 15 } else { 5 },
            action: if kind <= 2 { 0 } else { 65535 },
            icon: if kind == 4 { 1 } else { 0 },
            bg: 0x2126,
            fg: 0xef5f,
            edge: 0x94df,
            font: 1,
            label: TYPES[(kind - 1) as usize].into(),
            gesture: [255; 6],
            threshold: 16,
            step: 24,
            hold: 500,
        }
    }
    pub fn interactive(&self) -> bool {
        matches!(self.kind, 1 | 2 | 8 | 9 | 10)
    }
    pub fn overlap(&self, b: &Self) -> bool {
        let (x, y, w, h) = (self.x as u16, self.y as u16, self.w as u16, self.h as u16);
        let (xx, yy, ww, hh) = (b.x as u16, b.y as u16, b.w as u16, b.h as u16);
        x < xx + ww && xx < x + w && y < yy + hh && yy < y + h
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Page {
    pub name: String,
    pub widgets: Vec<Widget>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Icon {
    pub name: String,
    pub w: u8,
    pub h: u8,
    pub mask: bool,
    pub data: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub name: String,
    pub base: Vec<u8>,
    pub pages: Vec<Page>,
    pub initial: u8,
    pub icons: Vec<Icon>,
}
#[derive(Clone, Debug)]
pub struct BaseInfo {
    pub names: Vec<String>,
    pub routes: Vec<u16>,
    pub offsets: Vec<usize>,
    pub ext: usize,
    pub kind: u8,
}
fn ascii(s: &str, max: usize, empty: bool) -> bool {
    (empty && s.is_empty())
        || (!s.trim().is_empty() && s.len() <= max && s.bytes().all(|b| (32..=126).contains(&b)))
}
pub fn fixed(b: &mut Vec<u8>, s: &str, n: usize) {
    let a: Vec<u8> = s
        .bytes()
        .filter(|b| (32..=126).contains(b))
        .take(n - 1)
        .collect();
    b.extend(&a);
    b.resize(b.len() + n - a.len(), 0);
}
fn fixed_valid(b: &[u8]) -> bool {
    if let Some(i) = b.iter().position(|&x| x == 0) {
        ascii(&text(&b[..i]), b.len() - 1, false) && b[i..].iter().all(|&x| x == 0)
    } else {
        false
    }
}
pub fn base_info(b: &[u8]) -> Result<BaseInfo> {
    if b.len() < 88
        || b.len() > MAX
        || (&b[..6] != b"PDP3\x03\0" && &b[..6] != b"PDP2\x02\0")
        || b[55] != 0
        || !fixed_valid(&b[8..40])
    {
        return err("Invalid PDP2/PDP3 header");
    }
    let v3 = b[3] == b'3';
    let count = u16le(b, 6) as usize;
    if !(1..=128).contains(&count) || b[40..55].iter().any(|&x| x != 255 && x as usize >= count) {
        return err("Invalid command count or physical map");
    }
    let mut i = BaseInfo {
        names: vec![],
        routes: vec![],
        offsets: vec![],
        ext: 56,
        kind: 0,
    };
    for _ in 0..count {
        let p = i.ext;
        if p + 28 > b.len() || !fixed_valid(&b[p..p + 24]) {
            return err("Truncated or invalid command label");
        }
        let n = u16le(b, p + 24) as usize;
        let r = u16le(b, p + 26);
        if p + 28 + n > b.len() || n == 0 || r > 5 || (!v3 && r != 0) {
            return err("Invalid command record");
        }
        if r == crate::mqtt::ROUTE && !crate::mqtt::valid(&b[p + 28..p + 28 + n]) {
            return err("Invalid MQTT publish command");
        }
        if r == crate::ble_hid::ROUTE && !crate::ble_hid::valid(&b[p + 28..p + 28 + n]) {
            return err("Invalid bonded-host HID command");
        }
        if r == 3
            && (n % 3 != 0
                || n > 96
                || b[p + 28..p + 28 + n].chunks_exact(3).any(|x| {
                    x[0] as usize >= i.routes.len()
                        || i.routes[x[0] as usize] == 3
                        || u16le(x, 1) > 30000
                }))
        {
            return err("Invalid macro references");
        }
        i.names.push(text(&b[p..p + 24]));
        i.routes.push(r);
        i.offsets.push(p);
        i.ext += 28 + n;
    }
    let p = i.ext;
    if p + 32 > b.len() || &b[p..p + 4] != if v3 { b"PDX3" } else { b"PDX2" } {
        return err("Missing profile extension");
    }
    i.kind = b[p + 20];
    let (tiles, start, stop) = (b[p + 21] as usize, b[p + 22] as usize, b[p + 29] as usize);
    if i.kind > 1
        || tiles > 64
        || start > 64
        || stop > 64
        || (!v3 && stop != 0)
        || b[p + 4..p + 20].iter().all(|&x| x == 0)
        || b[p + 23] > 1
        || (tiles > 0 && b[p + 23] == 0)
        || b[p + 30..p + 32] != [0, 0]
        || b[p + 24..p + 29]
            .iter()
            .any(|&x| x != 255 && x as usize >= count)
        || (i.kind == 0 && (start + stop > 0 || i.routes.contains(&3)))
    {
        return err("Invalid profile extension");
    }
    let stride = if v3 { 11 } else { 3 };
    if b.len() != p + 32 + tiles * 50 + (start + stop) * stride {
        return err("Profile size mismatch");
    }
    for t in b[p + 32..p + 32 + tiles * 50].chunks_exact(50) {
        if t[0] as usize >= count || t[1] != 0 || !fixed_valid(&t[2..]) {
            return err("Invalid legacy tile");
        }
    }
    for s in b[p + 32 + tiles * 50..].chunks_exact(stride) {
        if s[0] as usize >= count || i.routes[s[0] as usize] == 3 || u16le(s, 1) > 30000 {
            return err("Invalid activity step");
        }
    }
    Ok(i)
}
pub fn promote(b: &[u8]) -> Result<Vec<u8>> {
    let i = base_info(b)?;
    if b[3] == b'3' {
        return Ok(b.to_vec());
    }
    let cut = i.ext + 32 + b[i.ext + 21] as usize * 50;
    let mut out = b[..cut].to_vec();
    out[3] = b'3';
    out[4] = 3;
    out[i.ext + 3] = b'3';
    for s in b[cut..].chunks_exact(3) {
        out.extend(s);
        out.extend([0; 8]);
    }
    base_info(&out)?;
    Ok(out)
}
pub fn make_base(name: &str, records: &[(String, u16, Vec<u8>)]) -> Result<Vec<u8>> {
    if !ascii(name, 31, false) || records.is_empty() || records.len() > 128 {
        return err("Name or command count invalid");
    }
    let mut b = b"PDP3\x03\0".to_vec();
    put16(&mut b, records.len() as u16);
    fixed(&mut b, name, 32);
    b.extend([255; 15]);
    b.push(0);
    let mut seen = std::collections::HashSet::new();
    for (name, kind, payload) in records {
        if payload.is_empty() || payload.len() > 4096 || !matches!(*kind, 0 | 1 | 2 | 4 | 5)
            || (*kind == crate::mqtt::ROUTE && !crate::mqtt::valid(payload))
            || (*kind == crate::ble_hid::ROUTE && !crate::ble_hid::valid(payload)) {
            return err("Unsupported command record");
        }
        let mut label: String = name
            .chars()
            .filter(|c| c.is_ascii() && !c.is_ascii_control())
            .take(23)
            .collect();
        if label.trim().is_empty() {
            label = "Command".into()
        }
        let original = label.clone();
        let mut n = 2;
        while !seen.insert(label.clone()) {
            let suffix = format!(" ({n})");
            label = format!(
                "{}{}",
                &original[..original.len().min(23 - suffix.len())],
                suffix
            );
            n += 1;
        }
        fixed(&mut b, &label, 24);
        put16(&mut b, payload.len() as u16);
        put16(&mut b, *kind);
        b.extend(payload);
    }
    b.extend(b"PDX3");
    b.extend(uuid::Uuid::new_v4().as_bytes());
    b.extend([0, 0, 0, 0]);
    b.extend([255; 5]);
    b.extend([0; 3]);
    base_info(&b)?;
    Ok(b)
}
impl Default for Project {
    fn default() -> Self {
        Self {
            name: "New remote".into(),
            base: vec![],
            pages: vec![Page {
                name: "Main".into(),
                widgets: vec![],
            }],
            initial: 0,
            icons: vec![],
        }
    }
}
impl Project {
    pub fn from_base(b: &[u8]) -> Result<Self> {
        let base = promote(b)?;
        let i = base_info(&base)?;
        let mut p = Self {
            name: text(&base[8..40]),
            base,
            pages: vec![],
            initial: 0,
            icons: vec![],
        };
        // A Python profile may have a custom ordered touch grid, including
        // duplicate assignments and labels. Preserve those, not command order.
        let n = p.base[i.ext + 21] as usize;
        let custom = p.base[i.ext + 23] != 0;
        let items: Vec<(usize, String)> = if custom {
            p.base[i.ext + 32..i.ext + 32 + n * 50]
                .chunks_exact(50)
                .map(|t| (t[0] as usize, text(&t[2..])))
                .collect()
        } else {
            i.names.iter().cloned().enumerate().collect()
        };
        for (pi, chunk) in items.chunks(18).enumerate() {
            let widgets = chunk
                .iter()
                .enumerate()
                .map(|(j, (idx, n))| {
                    let mut w = Widget::new(1, (j % 3 * 10) as u8, (j / 3 * 5) as u8);
                    w.label = n.clone();
                    // Legacy labels can be longer than the PDP4 widget limit.
                    w.label.truncate(47);
                    w.action = *idx as u16;
                    w
                })
                .collect();
            p.pages.push(Page {
                name: format!("Page {}", pi + 1),
                widgets,
            });
        }
        if p.pages.is_empty() {
            p.pages.push(Page {
                name: "Main".into(),
                widgets: Vec::new(),
            });
        }
        Ok(p)
    }
    pub fn fork_identity(&mut self) -> Result<()> {
        let i = base_info(&self.base)?;
        self.base[i.ext + 4..i.ext + 20].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        Ok(())
    }
    pub fn valid_geometry(&self, page: usize, w: &Widget, skip: Option<usize>) -> bool {
        w.w > 0
            && w.h > 0
            && w.x as u16 + w.w as u16 <= 30
            && w.y as u16 + w.h as u16 <= 33
            && (!w.interactive() || (w.w >= 5 && w.h >= 5))
            && (!w.interactive()
                || !self.pages[page]
                    .widgets
                    .iter()
                    .enumerate()
                    .any(|(j, b)| Some(j) != skip && b.interactive() && w.overlap(b)))
    }
    pub fn validate_layout(&self) -> Result<()> {
        if self.pages.is_empty()
            || self.pages.len() > 8
            || self.initial as usize >= self.pages.len()
            || self.icons.len() > 16
        {
            return err("Page or icon count exceeds limits");
        }
        let mut total = 0;
        for (pi, page) in self.pages.iter().enumerate() {
            if !ascii(&page.name, 31, false) || page.widgets.len() > 32 {
                return err("Page title or widget limit invalid");
            }
            total += page.widgets.len();
            for (j, w) in page.widgets.iter().enumerate() {
                if !(1..=10).contains(&w.kind)
                    || !self.valid_geometry(pi, w, Some(j))
                    || !ascii(&w.label, 47, true)
                    || w.font > 3
                    || !(w.icon <= 12
                        || (w.icon >= 0x8000 && ((w.icon - 0x8000) as usize) < self.icons.len()))
                {
                    return Err(format!("{}: invalid widget {}", page.name, j + 1));
                }
            }
        }
        if total > 128 {
            return err("Maximum 128 widgets");
        }
        for i in &self.icons {
            let (w, h) = (i.w as usize, i.h as usize);
            let bytes = 2 * w * h + if i.mask { w.div_ceil(8) * h } else { 0 };
            if !(16..=48).contains(&w) || !(16..=48).contains(&h) || i.data.len() != bytes {
                return err("Invalid custom icon");
            }
            if i.mask && w % 8 != 0 {
                let pad = (1u8 << (8 - w % 8)) - 1;
                for r in 0..h {
                    if i.data[2 * w * h + (r + 1) * w.div_ceil(8) - 1] & pad != 0 {
                        return err("Invalid icon padding");
                    }
                }
            }
        }
        Ok(())
    }
    pub fn compile(&self) -> Result<Vec<u8>> {
        self.validate_layout()?;
        let i = base_info(&self.base)?;
        if self.base[3] != b'3' || !ascii(&self.name, 31, false) {
            return err("Load a PDP3 command base and enter a valid name");
        }
        let mut base = self.base.clone();
        let mut name = vec![];
        fixed(&mut name, &self.name, 32);
        base[8..40].copy_from_slice(&name);
        let mut labels = Vec::new();
        let mut pages = Vec::new();
        let mut widgets = Vec::new();
        let mut count = 0u16;
        let label = |s: &str, l: &mut Vec<u8>| -> Result<(u16, u8)> {
            if l.len() + s.len() > 6400 {
                return err("Labels exceed 6400 bytes");
            }
            let o = if s.is_empty() { 0 } else { l.len() as u16 };
            l.extend(s.as_bytes());
            Ok((o, s.len() as u8))
        };
        for p in &self.pages {
            let (o, n) = label(&p.name, &mut labels)?;
            put16(&mut pages, count);
            pages.extend([p.widgets.len() as u8, 0]);
            put16(&mut pages, o);
            pages.extend([n, 0]);
            count += p.widgets.len() as u16;
            for w in &p.widgets {
                let n = i.names.len();
                let nonempty = !w.label.is_empty() || w.icon != 0;
                let ok = match w.kind {
                    1 => {
                        (w.action as usize) < n
                            && nonempty
                            && (!w.repeat || i.routes[w.action as usize] != 3)
                    }
                    2 => (w.action as usize) < self.pages.len() && nonempty && !w.repeat,
                    3 => !w.label.is_empty(),
                    4 => w.icon != 0,
                    5..=7 => true,
                    8 | 9 => i.kind == 1 && nonempty,
                    10 => {
                        w.gesture.iter().any(|&x| x != 255)
                            && w.gesture.iter().enumerate().all(|(j, &x)| {
                                x == 255
                                    || ((x as usize) < n
                                        && (!w.repeat || j >= 4 || i.routes[x as usize] != 3))
                            })
                            && (8..=64).contains(&w.threshold)
                            && (!w.repeat || (8..=64).contains(&w.step))
                            && (300..=1500).contains(&w.hold)
                    }
                    _ => false,
                };
                if !ok
                    || (!matches!(w.kind, 1 | 10) && w.repeat)
                    || (!matches!(w.kind, 1 | 2) && w.action != 65535)
                {
                    return Err(format!("Invalid action or gesture: {}", w.label));
                }
                let (off, len) = label(&w.label, &mut labels)?;
                widgets.extend([w.kind, w.repeat as u8, w.x, w.y, w.w, w.h]);
                for v in [w.action, w.icon, w.bg, w.fg, w.edge] {
                    put16(&mut widgets, v)
                }
                widgets.extend([w.font, len]);
                put16(&mut widgets, off);
                if w.kind == 10 {
                    widgets.extend(w.gesture);
                    widgets.extend([w.threshold, if w.repeat { w.step } else { 0 }]);
                    put16(&mut widgets, w.hold);
                    widgets.extend([0; 2]);
                } else {
                    widgets.extend([0; 12]);
                }
            }
        }
        let mut desc = Vec::new();
        let mut pixels: Vec<u8> = Vec::new();
        for icon in &self.icons {
            desc.extend([icon.w, icon.h, icon.mask as u8, 0]);
            put32(&mut desc, pixels.len() as u32);
            put32(&mut desc, icon.data.len() as u32);
            pixels.extend(&icon.data);
        }
        let mut out = b"PDP4\x04\0\x01\0".to_vec();
        put32(&mut out, base.len() as u32);
        put16(&mut out, count);
        out.extend([self.pages.len() as u8, self.initial]);
        put16(&mut out, labels.len() as u16);
        out.extend([self.icons.len() as u8, 0]);
        put32(&mut out, pixels.len() as u32);
        out.extend([0; 8]);
        out.extend(base);
        out.extend(pages);
        out.extend(widgets);
        out.extend(labels);
        out.extend(desc);
        out.extend(pixels);
        if out.len() > MAX {
            return err("Combined layout exceeds 36,864 bytes");
        }
        Ok(out)
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() < 32
            || b.len() > MAX
            || &b[..8] != b"PDP4\x04\0\x01\0"
            || b[19] != 0
            || b[24..32] != [0; 8]
        {
            return err("Invalid PDP4 header");
        }
        let (base_len, nw, np, nl, ni, px) = (
            u32le(b, 8) as usize,
            u16le(b, 12) as usize,
            b[14] as usize,
            u16le(b, 16) as usize,
            b[18] as usize,
            u32le(b, 20) as usize,
        );
        if base_len > MAX
            || nw > 128
            || np == 0
            || np > 8
            || nl > 6400
            || ni > 16
            || px > MAX
            || 32 + base_len + np * 8 + nw * 32 + nl + ni * 12 + px != b.len()
        {
            return err("Invalid section lengths");
        }
        let base = b[32..32 + base_len].to_vec();
        base_info(&base)?;
        let p = 32 + base_len;
        let w = p + np * 8;
        let l = w + nw * 32;
        let d = l + nl;
        let pix = d + ni * 12;
        let label = |o: usize, n: usize| -> Result<String> {
            if o + n > nl || (n == 0 && o != 0) {
                return err("Invalid label range");
            }
            std::str::from_utf8(&b[l + o..l + o + n])
                .map(String::from)
                .map_err(|_| "Invalid label".into())
        };
        let mut project = Self {
            name: text(&base[8..40]),
            base,
            pages: vec![],
            initial: b[15],
            icons: vec![],
        };
        let mut cursor = 0;
        for pg in b[p..w].chunks_exact(8) {
            let first = u16le(pg, 0) as usize;
            let count = pg[2] as usize;
            if first != cursor || first + count > nw || pg[3] != 0 || pg[7] != 0 {
                return err("Invalid page partition");
            }
            let mut page = Page {
                name: label(u16le(pg, 4) as usize, pg[6] as usize)?,
                widgets: vec![],
            };
            for a in b[w + first * 32..w + (first + count) * 32].chunks_exact(32) {
                if a[1] > 1
                    || (a[0] != 10 && a[20..] != [0; 12])
                    || (a[0] == 10 && a[30..] != [0; 2])
                {
                    return err("Invalid widget flags");
                }
                let mut gest = [255; 6];
                if a[0] == 10 {
                    gest.copy_from_slice(&a[20..26]);
                }
                page.widgets.push(Widget {
                    kind: a[0],
                    repeat: a[1] == 1,
                    x: a[2],
                    y: a[3],
                    w: a[4],
                    h: a[5],
                    action: u16le(a, 6),
                    icon: u16le(a, 8),
                    bg: u16le(a, 10),
                    fg: u16le(a, 12),
                    edge: u16le(a, 14),
                    font: a[16],
                    label: label(u16le(a, 18) as usize, a[17] as usize)?,
                    gesture: gest,
                    threshold: if a[0] == 10 { a[26] } else { 16 },
                    step: if a[0] == 10 { a[27] } else { 24 },
                    hold: if a[0] == 10 { u16le(a, 28) } else { 500 },
                })
            }
            cursor += count;
            project.pages.push(page);
        }
        if cursor != nw {
            return err("Unreferenced widgets");
        }
        let mut offset = 0;
        for (idx, a) in b[d..pix].chunks_exact(12).enumerate() {
            let o = u32le(a, 4) as usize;
            let n = u32le(a, 8) as usize;
            if o != offset || n > px - offset || a[2] > 1 || a[3] != 0 {
                return err("Invalid icon descriptor");
            }
            project.icons.push(Icon {
                name: format!("Custom {}", idx + 1),
                w: a[0],
                h: a[1],
                mask: a[2] != 0,
                data: b[pix + o..pix + o + n].to_vec(),
            });
            offset += n;
        }
        if offset != px {
            return err("Unreferenced icon pixels");
        }
        project.compile()?;
        Ok(project)
    }
}
pub fn import_icon(path: &std::path::Path) -> Result<Icon> {
    let img = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut img = img;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    img.limits(limits);
    let img = img
        .decode()
        .map_err(|e| e.to_string())?
        .resize(48, 48, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (w, h) = (img.width().max(16) as usize, img.height().max(16) as usize);
    let mut data = vec![0; 2 * w * h + w.div_ceil(8) * h];
    let dx = (w - img.width() as usize) / 2;
    let dy = (h - img.height() as usize) / 2;
    for (x, y, p) in img.enumerate_pixels() {
        let (x, y) = (x as usize + dx, y as usize + dy);
        let c = ((p[0] as u16 >> 3) << 11) | ((p[1] as u16 >> 2) << 5) | (p[2] as u16 >> 3);
        let o = 2 * (y * w + x);
        data[o..o + 2].copy_from_slice(&c.to_le_bytes());
        if p[3] >= 128 {
            data[2 * w * h + y * w.div_ceil(8) + x / 8] |= 0x80 >> (x % 8);
        }
    }
    Ok(Icon {
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        w: w as u8,
        h: h as u8,
        mask: true,
        data,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityStep {
    pub command: u8,
    pub delay_ms: u16,
    pub retain: [u8; 8],
}
pub fn activity_steps(b: &[u8]) -> Result<(Vec<ActivityStep>, Vec<ActivityStep>)> {
    let i = base_info(b)?;
    if b[3] != b'3' {
        return err("PDP3 required");
    }
    let p = i.ext + 32 + b[i.ext + 21] as usize * 50;
    let start = b[i.ext + 22] as usize;
    let decode = |s: &[u8]| -> Vec<ActivityStep> {
        s.chunks_exact(11)
            .map(|x| ActivityStep {
                command: x[0],
                delay_ms: u16le(x, 1),
                retain: x[3..11].try_into().unwrap(),
            })
            .collect()
    };
    Ok((decode(&b[p..p + start * 11]), decode(&b[p + start * 11..])))
}
pub fn set_activity(
    b: &[u8],
    kind: bool,
    start: &[ActivityStep],
    stop: &[ActivityStep],
) -> Result<Vec<u8>> {
    let i = base_info(b)?;
    if b[3] != b'3'
        || start.len() > 64
        || stop.len() > 64
        || (!kind && (!start.is_empty() || !stop.is_empty() || i.routes.contains(&3)))
    {
        return err("Cannot change activity: sequence or macro present");
    }
    let p = i.ext + 32 + b[i.ext + 21] as usize * 50;
    let mut new = b[..p].to_vec();
    new[i.ext + 20] = kind as u8;
    new[i.ext + 22] = start.len() as u8;
    new[i.ext + 29] = stop.len() as u8;
    for step in start.iter().chain(stop) {
        if step.command as usize >= i.routes.len()
            || i.routes[step.command as usize] == 3
            || step.delay_ms > 30000
        {
            return err("Activity steps require leaf commands and valid delay");
        }
        new.push(step.command);
        put16(&mut new, step.delay_ms);
        new.extend(step.retain);
    }
    base_info(&new)?;
    Ok(new)
}

/// Recover pre-identity PDP1 images into an editable PDP3 project. The original
/// readback remains untouched; a deterministic new identity avoids duplicates.
pub fn recover_legacy(blob: &[u8]) -> Result<Project> {
    if !blob.starts_with(b"PDP1") {
        return Project::from_base(blob);
    }
    if blob.len() < 56 || blob.len() > MAX || &blob[..6] != b"PDP1\x01\0" {
        return err("Invalid PDP1 image");
    }
    use sha2::{Digest, Sha256};
    let mut b = blob.to_vec();
    b[..6].copy_from_slice(b"PDP3\x03\0");
    b.extend(b"PDX3");
    b.extend(&Sha256::digest(blob)[..16]);
    b.extend([0, 0, 0, 0]);
    b.extend([255; 5]);
    b.extend([0; 3]);
    // PDP1 only permits IR command records. Validate the new extension and
    // ensure the original records end precisely where that extension starts.
    let info = base_info(&b)?;
    if info.ext != blob.len() || info.routes.iter().any(|r| *r != 0) {
        return err("Invalid legacy command records");
    }
    Project::from_base(&b)
}
