//! Bounded, native rasterizer for simple icon SVGs. Unsupported SVG features
//! are rejected rather than silently producing a misleading icon.
use crate::{layout::Icon, Result};
use std::path::Path;
type Point = (f64, f64);
#[derive(Clone)]
struct Paint {
    fill: Option<[u8; 3]>,
    stroke: Option<[u8; 3]>,
    width: f64,
    round: bool,
    evenodd: bool,
}
impl Default for Paint {
    fn default() -> Self {
        Self {
            fill: Some([0, 0, 0]),
            stroke: None,
            width: 1.,
            round: false,
            evenodd: false,
        }
    }
}
#[derive(Clone)]
struct Shape {
    paths: Vec<Vec<Point>>,
    paint: Paint,
}
fn err(s: &str) -> String {
    format!("SVG icon: {s}")
}
fn number(s: &str) -> Result<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e6)
        .ok_or_else(|| err("invalid or excessive coordinate"))
}
fn color(s: &str) -> Result<Option<[u8; 3]>> {
    if s == "none" {
        return Ok(None);
    }
    let v = match s {
        "currentColor" | "white" => [255; 3],
        "black" => [0; 3],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        _ => {
            let h = s
                .strip_prefix('#')
                .ok_or_else(|| err("use solid #RGB/#RRGGBB colors or currentColor"))?;
            if !h.is_ascii() {
                return Err(err("invalid color"));
            }
            match h.len() {
                3 => {
                    let mut a = [0; 3];
                    for (i, c) in h.bytes().enumerate() {
                        a[i] = (c as char)
                            .to_digit(16)
                            .ok_or_else(|| err("invalid color"))?
                            as u8
                            * 17;
                    }
                    a
                }
                6 => [
                    u8::from_str_radix(&h[0..2], 16).map_err(|_| err("invalid color"))?,
                    u8::from_str_radix(&h[2..4], 16).map_err(|_| err("invalid color"))?,
                    u8::from_str_radix(&h[4..6], 16).map_err(|_| err("invalid color"))?,
                ],
                _ => return Err(err("unsupported color")),
            }
        }
    };
    Ok(Some(v))
}
#[derive(Clone, Copy, Debug)]
enum Token {
    Cmd(char),
    N(f64),
}
fn tokens(s: &str) -> Result<Vec<Token>> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        if b[i].is_ascii_whitespace() || b[i] == b',' {
            i += 1;
            continue;
        }
        if b[i].is_ascii_alphabetic() {
            out.push(Token::Cmd(b[i] as char));
            i += 1;
        } else {
            let start = i;
            if matches!(b[i], b'+' | b'-') {
                i += 1;
            }
            let digits = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut count = i - digits;
            if i < b.len() && b[i] == b'.' {
                i += 1;
                let d = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                count += i - d;
            }
            if count == 0 {
                return Err(err("invalid path number"));
            }
            if i < b.len() && matches!(b[i], b'e' | b'E') {
                i += 1;
                if i < b.len() && matches!(b[i], b'+' | b'-') {
                    i += 1;
                }
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(Token::N(number(&s[start..i])?));
        }
        if out.len() > 4096 {
            return Err(err("too many path tokens"));
        }
    }
    Ok(out)
}
fn nums(s: &str) -> Result<Vec<f64>> {
    tokens(s)?
        .into_iter()
        .map(|t| match t {
            Token::N(n) => Ok(n),
            _ => Err(err("expected numeric list")),
        })
        .collect()
}
fn path(s: &str) -> Result<Vec<Vec<Point>>> {
    let t = tokens(s)?;
    let mut i = 0;
    let mut cmd = ' ';
    let mut at = (0., 0.);
    let mut paths: Vec<Vec<Point>> = vec![];
    let mut curve_prev: Option<(char, Point)> = None;
    while i < t.len() {
        if let Token::Cmd(c) = t[i] {
            cmd = c;
            i += 1;
        }
        let absolute = cmd.is_ascii_uppercase();
        let upper = cmd.to_ascii_uppercase();
        if upper == 'Z' {
            let p = paths.last_mut().ok_or_else(|| err("close without move"))?;
            at = p[0];
            if p.last() != Some(&at) {
                p.push(at);
            }
            curve_prev = None;
            cmd = ' ';
            continue;
        }
        let n = match upper {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => return Err(err("unsupported path command")),
        };
        if i + n > t.len() {
            return Err(err("incomplete path command"));
        }
        let v: Vec<_> = t[i..i + n]
            .iter()
            .map(|t| match t {
                Token::N(n) => Ok(*n),
                _ => Err(err("incomplete path command")),
            })
            .collect::<Result<_>>()?;
        i += n;
        let point = |x: f64, y: f64| {
            if absolute {
                (x, y)
            } else {
                (at.0 + x, at.1 + y)
            }
        };
        if upper == 'M' {
            at = point(v[0], v[1]);
            paths.push(vec![at]);
            cmd = if absolute { 'L' } else { 'l' };
            curve_prev = None;
            continue;
        }
        let p = paths
            .last_mut()
            .ok_or_else(|| err("path must start with M"))?;
        let start = at;
        let mut next_curve = None;
        match upper {
            'L' => at = point(v[0], v[1]),
            'H' => at = (if absolute { v[0] } else { at.0 + v[0] }, at.1),
            'V' => at = (at.0, if absolute { v[0] } else { at.1 + v[0] }),
            'C' | 'S' => {
                let (c1, c2, end) = if upper == 'C' {
                    (point(v[0], v[1]), point(v[2], v[3]), point(v[4], v[5]))
                } else {
                    let c = match curve_prev {
                        Some(('C', q)) => (2. * at.0 - q.0, 2. * at.1 - q.1),
                        _ => at,
                    };
                    (c, point(v[0], v[1]), point(v[2], v[3]))
                };
                for j in 1..12 {
                    let t = j as f64 / 12.;
                    let u = 1. - t;
                    p.push((
                        u * u * u * start.0
                            + 3. * u * u * t * c1.0
                            + 3. * u * t * t * c2.0
                            + t * t * t * end.0,
                        u * u * u * start.1
                            + 3. * u * u * t * c1.1
                            + 3. * u * t * t * c2.1
                            + t * t * t * end.1,
                    ));
                }
                at = end;
                next_curve = Some(('C', c2));
            }
            'Q' | 'T' => {
                let (c, end) = if upper == 'Q' {
                    (point(v[0], v[1]), point(v[2], v[3]))
                } else {
                    (
                        match curve_prev {
                            Some(('Q', q)) => (2. * at.0 - q.0, 2. * at.1 - q.1),
                            _ => at,
                        },
                        point(v[0], v[1]),
                    )
                };
                for j in 1..12 {
                    let t = j as f64 / 12.;
                    let u = 1. - t;
                    p.push((
                        u * u * start.0 + 2. * u * t * c.0 + t * t * end.0,
                        u * u * start.1 + 2. * u * t * c.1 + t * t * end.1,
                    ));
                }
                at = end;
                next_curve = Some(('Q', c));
            }
            'A' => {
                if !matches!(v[3], 0. | 1.) || !matches!(v[4], 0. | 1.) {
                    return Err(err("invalid arc flag"));
                }
                let end = point(v[5], v[6]);
                arc(p, start, end, v[0], v[1], v[2], v[3] == 1., v[4] == 1.);
                at = end;
            }
            _ => unreachable!(),
        }
        p.push(at);
        curve_prev = next_curve;
        if paths.iter().map(Vec::len).sum::<usize>() > 1024 {
            return Err(err("path too complex"));
        }
    }
    Ok(paths)
}
fn arc(
    p: &mut Vec<Point>,
    a: Point,
    b: Point,
    rx: f64,
    ry: f64,
    degrees: f64,
    large: bool,
    sweep: bool,
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0. || ry == 0. || a == b {
        return;
    }
    let phi = degrees.to_radians();
    let (sin, cos) = phi.sin_cos();
    let (dx, dy) = ((a.0 - b.0) / 2., (a.1 - b.1) / 2.);
    let (x, y) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let l = x * x / (rx * rx) + y * y / (ry * ry);
    if l > 1. {
        let k = l.sqrt();
        rx *= k;
        ry *= k;
    }
    let denom = rx * rx * y * y + ry * ry * x * x;
    if denom <= 0. {
        return;
    }
    let c = ((rx * rx * ry * ry - denom).max(0.) / denom).sqrt()
        * if large == sweep { -1. } else { 1. };
    let (cx, cy) = (c * rx * y / ry, -c * ry * x / rx);
    let center = (
        cos * cx - sin * cy + (a.0 + b.0) / 2.,
        sin * cx + cos * cy + (a.1 + b.1) / 2.,
    );
    let angle = ((y - cy) / ry).atan2((x - cx) / rx);
    let end = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let tau = std::f64::consts::TAU;
    let mut delta = (end - angle).rem_euclid(tau);
    if !sweep {
        delta -= tau;
    }
    let n = (delta.abs() / (tau / 48.)).ceil().max(1.) as usize;
    for j in 1..n {
        let t = angle + delta * j as f64 / n as f64;
        let (s, c) = t.sin_cos();
        p.push((
            center.0 + cos * rx * c - sin * ry * s,
            center.1 + sin * rx * c + cos * ry * s,
        ));
    }
}
fn shape(node: roxmltree::Node, inherited: &Paint, out: &mut Vec<Shape>) -> Result<()> {
    if !node.is_element() {
        return Ok(());
    }
    let name = node.tag_name().name();
    if node
        .tag_name()
        .namespace()
        .is_some_and(|x| x != "http://www.w3.org/2000/svg")
    {
        return Err(err("foreign namespace"));
    }
    let mut paint = inherited.clone();
    for a in node.attributes() {
        if a.namespace().is_some() {
            return Err(err("namespaced attributes are unsupported"));
        }
        match a.name() {
            "fill" => paint.fill = color(a.value())?,
            "stroke" => paint.stroke = color(a.value())?,
            "stroke-width" => {
                paint.width = number(a.value())?;
                if paint.width < 0. {
                    return Err(err("negative stroke width"));
                }
            }
            "stroke-linecap" => match a.value() {
                "round" => paint.round = true,
                "butt" => paint.round = false,
                _ => return Err(err("unsupported stroke cap")),
            },
            "stroke-linejoin" if a.value() == "round" => {}
            "fill-rule" => match a.value() {
                "evenodd" => paint.evenodd = true,
                "nonzero" => paint.evenodd = false,
                _ => return Err(err("unsupported fill rule")),
            },
            "id" | "class" | "version" | "viewBox" | "width" | "height" | "x" | "y" | "x1"
            | "y1" | "x2" | "y2" | "cx" | "cy" | "r" | "rx" | "ry" | "d" | "points" => {}
            _ => return Err(err(&format!("unsupported attribute '{}'", a.name()))),
        }
    }
    let attr = |n: &str, default: f64| node.attribute(n).map(number).unwrap_or(Ok(default));
    let paths = match name {
        "svg" | "g" => {
            if name == "svg" && node.parent_element().is_some() {
                return Err(err("nested SVG"));
            }
            for child in node.children() {
                shape(child, &paint, out)?;
            }
            return Ok(());
        }
        "title" | "desc" => return Ok(()),
        "path" => path(node.attribute("d").ok_or_else(|| err("path missing d"))?)?,
        "rect" => {
            let (x, y, w, h) = (
                attr("x", 0.)?,
                attr("y", 0.)?,
                attr("width", 0.)?,
                attr("height", 0.)?,
            );
            if w <= 0. || h <= 0. {
                return Err(err("invalid rectangle"));
            }
            let rx = attr("rx", attr("ry", 0.)?)?.clamp(0., w / 2.);
            let ry = attr("ry", rx)?.clamp(0., h / 2.);
            let mut q = vec![];
            if rx == 0. || ry == 0. {
                q = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
            } else {
                for (cx, cy, start) in [
                    (x + w - rx, y + ry, -90.),
                    (x + w - rx, y + h - ry, 0.),
                    (x + rx, y + h - ry, 90.),
                    (x + rx, y + ry, 180.),
                ] {
                    for j in 0..=12 {
                        let a = (start + j as f64 * 90. / 12.).to_radians();
                        q.push((cx + rx * a.cos(), cy + ry * a.sin()));
                    }
                }
            }
            q.push(q[0]);
            vec![q]
        }
        "circle" | "ellipse" => {
            let (x, y) = (attr("cx", 0.)?, attr("cy", 0.)?);
            let (rx, ry) = if name == "circle" {
                let r = attr("r", 0.)?;
                (r, r)
            } else {
                (attr("rx", 0.)?, attr("ry", 0.)?)
            };
            if rx <= 0. || ry <= 0. {
                return Err(err("invalid ellipse"));
            }
            let mut q: Vec<_> = (0..48)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / 48.;
                    (x + rx * a.cos(), y + ry * a.sin())
                })
                .collect();
            q.push(q[0]);
            vec![q]
        }
        "line" => {
            paint.fill = None;
            vec![vec![
                (attr("x1", 0.)?, attr("y1", 0.)?),
                (attr("x2", 0.)?, attr("y2", 0.)?),
            ]]
        }
        "polyline" | "polygon" => {
            let v = nums(
                node.attribute("points")
                    .ok_or_else(|| err("missing points"))?,
            )?;
            if v.len() < 4 || v.len() % 2 != 0 {
                return Err(err("invalid points"));
            }
            let mut q: Vec<_> = v.chunks_exact(2).map(|v| (v[0], v[1])).collect();
            if name == "polygon" {
                q.push(q[0]);
            }
            vec![q]
        }
        _ => return Err(err(&format!("unsupported element <{name}>"))),
    };
    if paths
        .iter()
        .flatten()
        .any(|p| !p.0.is_finite() || !p.1.is_finite() || p.0.abs() > 1e7 || p.1.abs() > 1e7)
    {
        return Err(err("invalid path geometry"));
    }
    out.push(Shape { paths, paint });
    if out.len() > 64
        || out
            .iter()
            .flat_map(|s| s.paths.iter())
            .map(Vec::len)
            .sum::<usize>()
            > 1500
    {
        return Err(err("icon too complex"));
    }
    Ok(())
}
fn hit_fill(paths: &[Vec<Point>], p: Point, evenodd: bool) -> bool {
    let mut winding = 0;
    for line in paths {
        if line.len() < 3 {
            continue;
        }
        for (a, b) in line
            .iter()
            .zip(line.iter().cycle().skip(1))
            .take(line.len())
        {
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                winding += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    if evenodd {
        winding % 2 != 0
    } else {
        winding != 0
    }
}
fn hit_stroke(paths: &[Vec<Point>], p: Point, width: f64, round: bool) -> bool {
    let radius2 = (width / 2.).powi(2);
    paths.iter().any(|line| {
        line.windows(2).enumerate().any(|(i, v)| {
            let (a, b) = (v[0], v[1]);
            let d = (b.0 - a.0, b.1 - a.1);
            let len = d.0 * d.0 + d.1 * d.1;
            let q = (p.0 - a.0, p.1 - a.1);
            let t = if len > 0. {
                (q.0 * d.0 + q.1 * d.1) / len
            } else {
                0.
            };
            if !round
                && ((i == 0 && t < 0.) || (i + 2 == line.len() && t > 1.))
                && line.first() != line.last()
            {
                return false;
            }
            let t = t.clamp(0., 1.);
            (q.0 - t * d.0).powi(2) + (q.1 - t * d.1).powi(2) <= radius2
        })
    })
}
pub fn decode(bytes: &[u8], name: &str) -> Result<Icon> {
    if bytes.len() > 128 * 1024 {
        return Err(err("file exceeds 128 KiB"));
    }
    let s = std::str::from_utf8(bytes).map_err(|_| err("expected UTF-8"))?;
    let doc = roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 256,
            ..Default::default()
        },
    )
    .map_err(|e| err(&e.to_string()))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(err("root must be SVG"));
    }
    let v = if let Some(v) = root.attribute("viewBox") {
        nums(v)?
    } else {
        let dim = |n| {
            root.attribute(n)
                .ok_or_else(|| err("viewBox or numeric width/height required"))
                .and_then(|s| number(s.strip_suffix("px").unwrap_or(s)))
        };
        vec![0., 0., dim("width")?, dim("height")?]
    };
    if v.len() != 4 || v[2] <= 0. || v[3] <= 0. || v[2] < 0.001 || v[3] < 0.001 {
        return Err(err("invalid viewBox"));
    }
    let mut shapes = vec![];
    shape(root, &Paint::default(), &mut shapes)?;
    if shapes.is_empty() {
        return Err(err("no supported shapes"));
    }
    let scale = 48. / v[2].max(v[3]);
    let (iw, ih) = (
        (v[2] * scale).round().max(1.) as usize,
        (v[3] * scale).round().max(1.) as usize,
    );
    let (w, h) = (iw.max(16), ih.max(16));
    let (dx, dy) = ((w - iw) / 2, (h - ih) / 2);
    let mut data = vec![0; 2 * w * h + w.div_ceil(8) * h];
    let mut visible = 0;
    for y in 0..ih {
        for x in 0..iw {
            let mut coverage = 0;
            let mut sum = [0u16; 3];
            for sy in 0..2 {
                for sx in 0..2 {
                    let p = (
                        v[0] + (x as f64 + (sx as f64 + 0.5) / 2.) / scale,
                        v[1] + (y as f64 + (sy as f64 + 0.5) / 2.) / scale,
                    );
                    let mut rgb = None;
                    for s in &shapes {
                        if let Some(c) = s.paint.fill {
                            if hit_fill(&s.paths, p, s.paint.evenodd) {
                                rgb = Some(c);
                            }
                        }
                        if let Some(c) = s.paint.stroke {
                            if s.paint.width > 0.
                                && hit_stroke(&s.paths, p, s.paint.width, s.paint.round)
                            {
                                rgb = Some(c);
                            }
                        }
                    }
                    if let Some(rgb) = rgb {
                        coverage += 1;
                        for j in 0..3 {
                            sum[j] += rgb[j] as u16;
                        }
                    }
                }
            }
            if coverage >= 2 {
                let c = ((sum[0] / coverage >> 3) << 11)
                    | ((sum[1] / coverage >> 2) << 5)
                    | (sum[2] / coverage >> 3);
                let (x, y) = (x + dx, y + dy);
                let off = 2 * (y * w + x);
                data[off..off + 2].copy_from_slice(&c.to_le_bytes());
                data[2 * w * h + y * w.div_ceil(8) + x / 8] |= 0x80 >> (x % 8);
                visible += 1;
            }
        }
    }
    if visible == 0 {
        return Err(err("no visible pixels after 48px rasterization"));
    }
    Ok(Icon {
        name: name.chars().take(80).collect(),
        w: w as u8,
        h: h as u8,
        mask: true,
        data,
    })
}
pub fn import(path: &Path) -> Result<Icon> {
    use std::io::Read;
    let mut bytes = vec![];
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(128 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    decode(
        &bytes,
        &path.file_stem().unwrap_or_default().to_string_lossy(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rasterizes_transparent_icon_and_little_endian_rgb565() {
        let icon=decode(br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12" fill="#f00"/></svg>"##,"red").unwrap();
        assert_eq!((icon.w, icon.h), (48, 48));
        let i = 2 * (24 * 48 + 24);
        assert_eq!(&icon.data[i..i + 2], &0xf800u16.to_le_bytes());
        let mask = 2 * 48 * 48;
        assert_eq!(icon.data[mask], 0);
        assert_ne!(icon.data[mask + 24 * 6 + 3], 0);
        let p = crate::layout::Project {
            icons: vec![icon],
            ..Default::default()
        };
        p.validate_layout().unwrap();
    }
    #[test]
    fn common_line_art_and_arc_icons() {
        let x=decode(br#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 12h16 M12 4v16 M4 4a8 8 0 0 1 16 0"/><circle cx="12" cy="12" r="4"/></svg>"#,"line").unwrap();
        assert_eq!(x.w, 48);
        assert!(x.data.iter().any(|b| *b == 255));
    }
    #[test]
    fn rejects_scripts_external_refs_and_unsupported_svg_features() {
        for s in [
            r#"<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>"#,
            r#"<svg viewBox="0 0 24 24"><image href="https://example.org/x"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><g transform="rotate(45)"><rect width="12" height="12"/></g></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path d="M1 2 L3"/></svg>"#,
            r#"<svg viewBox="0 0 0 24"><rect width="12" height="12"/></svg>"#,
            r#"<!DOCTYPE svg [<!ENTITY ext SYSTEM "file:///etc/passwd">]><svg viewBox="0 0 24 24">&ext;</svg>"#,
        ] {
            assert!(decode(s.as_bytes(), "bad").is_err(), "{s}");
        }
    }
}
