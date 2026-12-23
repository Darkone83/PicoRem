//! Native bounded IR renderer, based on Studio RC2 r0.25 timing contracts.
use crate::{put16, put32, Result};
use serde_json::{json, Value};
fn fail(s: &str) -> String {
    s.into()
}
fn bounded(v: &Value, max: u32) -> Result<u32> {
    v.as_u64()
        .filter(|n| *n <= max as u64)
        .map(|n| n as u32)
        .ok_or_else(|| fail("Missing or out-of-range protocol parameter"))
}
fn durations(v: &Value) -> Result<Vec<u32>> {
    v.as_array()
        .filter(|a| a.len() <= 16384)
        .ok_or("Invalid timings")?
        .iter()
        .map(|v| {
            bounded(v, 10_000_000).and_then(|n| {
                if n == 0 {
                    Err(fail("Zero duration"))
                } else {
                    Ok(n)
                }
            })
        })
        .collect()
}
fn limits(t: &[u32]) -> bool {
    !t.is_empty()
        && t.len() <= 255
        && t.len() % 2 == 1
        && t.iter()
            .enumerate()
            .all(|(i, v)| *v > 0 && *v <= if i % 2 == 0 { 12000 } else { 65535 })
        && sum(t) <= 120000
        && marks(t) <= 45000
}
fn sum(t: &[u32]) -> u64 {
    t.iter().map(|v| *v as u64).sum()
}
fn marks(t: &[u32]) -> u64 {
    t.iter().step_by(2).map(|v| *v as u64).sum()
}
fn sony(t: &[u32]) -> bool {
    if t.len() < 2 {
        return false;
    }
    let n = (t.len() - 2) / 3;
    if ![25, 31, 41].contains(&n) || t.len() != n * 3 + 2 {
        return false;
    }
    let a = &t[..n];
    if a[0] != 2400
        || !a.iter().skip(1).step_by(2).all(|v| *v == 600)
        || !a.iter().skip(2).step_by(2).all(|v| [600, 1200].contains(v))
        || !limits(a)
        || sum(a) > 39000
    {
        return false;
    }
    let gap = (45000 - sum(a)) as u32;
    t[n] == gap && t[2 * n + 1] == gap && &t[n + 1..2 * n + 1] == a && &t[2 * n + 2..] == a
}
fn sequence(t: &[u32], hz: u32) -> bool {
    if t.len() < 3
        || t.len() > 255
        || t.len() % 2 == 0
        || sum(t) > 500000
        || marks(t) > 90000
        || marks(t) * 2 > sum(t)
        || t.iter().any(|v| *v == 0 || *v > 150000)
    {
        return false;
    }
    if hz == 40000 && sony(t) {
        return true;
    }
    let mut at = 0;
    for (i, &n) in t.iter().enumerate().skip(1).step_by(2) {
        if n >= 18000 {
            if !limits(&t[at..i]) {
                return false;
            }
            at = i + 1;
        }
    }
    at > 0 && limits(&t[at..])
}
fn pack(
    hz: u32,
    t: &[u32],
    alt: Option<(&[u32], u16)>,
    rep: Option<(&[u32], u32, u32)>,
) -> Result<Vec<u8>> {
    if !(30000..=60000).contains(&hz) || !(limits(t) || sequence(t, hz)) {
        return Err(fail("Waveform outside firmware electrical limits"));
    }
    let mut b = vec![];
    put32(&mut b, hz);
    put16(&mut b, t.len() as u16);
    if let Some((other, fmt)) = alt {
        if hz != 36000
            || t.len() > 96
            || other.len() > 96
            || !limits(t)
            || !limits(other)
            || t.iter()
                .skip(1)
                .step_by(2)
                .chain(other.iter().skip(1).step_by(2))
                .any(|v| *v >= 18000)
        {
            return Err(fail("Invalid toggle packet"));
        }
        put16(&mut b, fmt);
        for n in t {
            put16(&mut b, *n as u16)
        }
        put16(&mut b, other.len() as u16);
        for n in other {
            put16(&mut b, *n as u16)
        }
    } else if let Some((other, p0, p1)) = rep {
        for (wave, period) in [(t, p0), (if other.is_empty() { t } else { other }, p1)] {
            if !(limits(wave) || sequence(wave, hz))
                || wave.iter().any(|v| *v > 65535)
                || !(30000..=500000).contains(&period)
                || (period as u64) < sum(wave) + 2000
                || 2 * marks(wave) > period as u64
            {
                return Err(fail("Unsafe repeat period"));
            }
        }
        put16(&mut b, 4);
        put32(&mut b, p0);
        put32(&mut b, p1);
        put16(&mut b, other.len() as u16);
        for n in t.iter().chain(other) {
            put16(&mut b, *n as u16);
        }
    } else if limits(t) {
        put16(&mut b, 0);
        for n in t {
            put16(&mut b, *n as u16);
        }
    } else {
        put16(&mut b, 1);
        for n in t {
            put32(&mut b, *n);
        }
    }
    Ok(b)
}
fn packet(head: &[u32], fields: &[(u32, u32)], u: u32) -> Vec<u32> {
    let mut t = head.to_vec();
    for &(v, n) in fields {
        for i in 0..n {
            t.extend([u, if v & (1 << i) != 0 { 3 * u } else { u }]);
        }
    }
    t.push(u);
    t
}
fn distance(
    head: &[u32],
    fields: &[(u32, u32)],
    mark: u32,
    one: u32,
    zero: u32,
    msb: bool,
) -> Vec<u32> {
    let mut t = head.to_vec();
    for &(v, n) in fields {
        for i in 0..n {
            let i = if msb { n - 1 - i } else { i };
            t.extend([mark, if v & (1 << i) != 0 { one } else { zero }]);
        }
    }
    t.push(mark);
    t
}
fn toggle(proto: &str, d: u32, f: u32, s: Option<u32>, p: &Value, toggle: u32) -> Result<Vec<u32>> {
    let rc5 = proto.starts_with("rc5");
    if d > if rc5 { 31 } else { 255 } || f > if rc5 { 127 } else { 255 } {
        return Err(fail("RC5/RC6 field width"));
    }
    let mut signed: Vec<i32> = vec![];
    fn emit(t: &mut Vec<i32>, mark: bool, n: i32) {
        let v = if mark { n } else { -n };
        if let Some(last) = t.last_mut().filter(|x| (**x > 0) == mark) {
            *last += v
        } else {
            t.push(v)
        }
    }
    let bit = |t: &mut Vec<i32>, v: u32, n: i32| {
        let mark = if rc5 { v == 0 } else { v != 0 };
        emit(t, mark, n);
        emit(t, !mark, n);
    };
    let msb = |t: &mut Vec<i32>, v: u32, w: u32, n: i32| {
        for i in (0..w).rev() {
            bit(t, (v >> i) & 1, n);
        }
    };
    if rc5 {
        let x = if proto == "rc5x" {
            s.filter(|s| *s <= 127).ok_or("RC5x missing command")?
        } else {
            f
        };
        for v in [1, 1 - ((x >> 6) & 1), toggle] {
            bit(&mut signed, v, 889);
        }
        msb(&mut signed, d, 5, 889);
        if proto == "rc5x" {
            if f > 63 {
                return Err(fail("RC5x data width"));
            }
            emit(&mut signed, false, 3556);
            msb(&mut signed, x & 63, 6, 889);
        }
        msb(&mut signed, f & 63, 6, 889);
    } else {
        let mode = if proto == "mce" {
            6
        } else if proto == "rc6-m-32" {
            bounded(&p["M"], 7)?
        } else if proto == "rc6-6-32" {
            p["M"]
                .as_u64()
                .unwrap_or(6)
                .try_into()
                .map_err(|_| fail("Mode"))?
        } else {
            0
        };
        if mode > 7 {
            return Err(fail("Invalid mode"));
        }
        emit(&mut signed, true, 2664);
        emit(&mut signed, false, 888);
        bit(&mut signed, 1, 444);
        msb(&mut signed, mode, 3, 444);
        bit(&mut signed, if proto == "mce" { 0 } else { toggle }, 888);
        if proto == "mce" {
            msb(&mut signed, 128, 8, 444);
            msb(&mut signed, s.ok_or("Missing OEM2")?, 8, 444);
            if d > 127 {
                return Err(fail("MCE device width"));
            }
            msb(&mut signed, toggle, 1, 444);
            msb(&mut signed, d, 7, 444);
        } else if ["rc6-m-32", "rc6-6-32"].contains(&proto) {
            msb(&mut signed, bounded(&p["OEM1"], 255)?, 8, 444);
            msb(&mut signed, bounded(&p["OEM2"], 255)?, 8, 444);
            msb(&mut signed, d, 8, 444);
        } else {
            msb(&mut signed, d, 8, 444);
        }
        msb(&mut signed, f, 8, 444);
    }
    if signed.first().is_some_and(|x| *x < 0) {
        signed.remove(0);
    }
    if signed.last().is_some_and(|x| *x < 0) {
        signed.pop();
    }
    Ok(signed.into_iter().map(i32::unsigned_abs).collect())
}
fn hex32(v: &Value) -> Result<u32> {
    let s = v
        .as_str()
        .ok_or("Missing hex")?
        .split_whitespace()
        .collect::<String>();
    if s.len() != 8 || !s.is_ascii() {
        return Err(fail("Expected four LE bytes"));
    }
    let mut b = [0; 4];
    for i in 0..4 {
        b[i] = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| fail("Invalid hex"))?;
    }
    Ok(u32::from_le_bytes(b))
}
fn plan(hz: u32, t: Vec<u32>, rep: Vec<u32>, p0: u32, p1: u32) -> Result<Vec<u8>> {
    pack(hz, &t, None, Some((&rep, p0, p1)))
}
pub fn encode(v: &Value) -> Result<Vec<u8>> {
    let kind = v["kind"].as_str().unwrap_or("");
    let proto = v["protocol"].as_str().unwrap_or("").to_lowercase();
    let proto = proto.as_str();
    if kind == "parsed" && proto == "rc5x" {
        let mut v = v.clone();
        v["protocol"] = json!("RC5");
        return encode(&v);
    }
    if kind == "parsed" && ["sirc", "sirc15", "sirc20"].contains(&proto) {
        let a = hex32(&v["address_hex"])?;
        let f = hex32(&v["command_hex"])?;
        let (name, d, sub) = match proto {
            "sirc" if a <= 31 => ("Sony12", a, Value::Null),
            "sirc15" if a <= 255 => ("Sony15", a, Value::Null),
            "sirc20" if a <= 8191 => ("Sony20", a & 31, json!(a >> 5)),
            _ => return Err(fail("Sony field width")),
        };
        return encode(
            &json!({"kind":"parameters","protocol":name,"parameters":{"device":d,"subdevice":sub,"function":f}}),
        );
    }
    if kind == "raw" {
        let hz = bounded(&v["carrier_hz"], 60000)?;
        let mut t = durations(&v["timings_us"])?;
        if let Some(period) = v.get("repeat_period_us") {
            let rep = if v["repeat_timings_us"].is_null() {
                vec![]
            } else {
                durations(&v["repeat_timings_us"])?
            };
            return plan(
                hz,
                t,
                rep,
                bounded(&v["initial_period_us"], 500000)?,
                bounded(period, 500000)?,
            );
        }
        if v.get("pronto_hex").is_some() && v["repeat_pairs"].as_u64().unwrap_or(0) > 0 {
            let n = bounded(&v["intro_pairs"], 8192)? as usize * 2;
            let r = bounded(&v["repeat_pairs"], 8192)? as usize * 2;
            if n + r != t.len() || r < 2 {
                return Err(fail("Invalid Pronto pair count"));
            }
            let intro = if n == 0 { &t[n..] } else { &t[..n] };
            let hold = &t[n..];
            let first = intro[..intro.len() - 1].to_vec();
            let repeat = if hold == intro {
                vec![]
            } else {
                hold[..hold.len() - 1].to_vec()
            };
            if let Ok(b) = plan(
                hz,
                first.clone(),
                repeat,
                sum(intro) as u32,
                sum(hold) as u32,
            ) {
                return Ok(b);
            }
            t = first;
        }
        if t.len() % 2 == 0 {
            t.pop();
        }
        if let Some(toggle) = v["toggle_protocol"].as_str() {
            let alt = durations(&v["alternate_timings_us"])?;
            let fmt = match toggle {
                "rc5" => 2,
                "rc6" => 3,
                _ => return Err(fail("Unknown toggle")),
            };
            return pack(hz, &t, Some((&alt, fmt)), None);
        }
        if !limits(&t)
            && !v["sequence"].as_bool().unwrap_or(false)
            && v.get("globalcache_count").is_none()
        {
            let mut frames = vec![];
            let mut at = 0;
            for (i, &n) in t.iter().enumerate().skip(1).step_by(2) {
                if n >= 18000 {
                    frames.push(&t[at..i]);
                    at = i + 1;
                }
            }
            frames.push(&t[at..]);
            let close = |a: u32, b: u32| a.abs_diff(b) as f64 <= 80f64.max(a as f64 * 0.15);
            let first = frames[0];
            let nec = first.len() == 67
                && close(9000, first[0])
                && close(4500, first[1])
                && first[2..].iter().step_by(2).all(|v| close(560, *v))
                && first[3..]
                    .iter()
                    .step_by(2)
                    .all(|v| close(560, *v) || close(1690, *v));
            if frames.len() > 1
                && first.len() >= 3
                && limits(first)
                && frames[1..].iter().all(|f| {
                    (f.len() == first.len()
                        && first.iter().zip(f.iter()).all(|(a, b)| close(*a, *b)))
                        || (nec
                            && f.len() == 3
                            && [9000, 2250, 560]
                                .iter()
                                .zip(f.iter())
                                .all(|(a, b)| close(*a, *b)))
                })
            {
                t = first.to_vec();
            } else if v.get("pronto_hex").is_none() {
                return Err(fail("Unverified multi-packet raw record"));
            }
        }
        return pack(hz, &t, None, None);
    }
    let parsed = kind == "parsed";
    let p = if kind == "parameters" {
        &v["parameters"]
    } else {
        &v["named_parameters"]
    };
    let (d, f, s) = if parsed {
        (hex32(&v["address_hex"])?, hex32(&v["command_hex"])?, None)
    } else if kind == "parameters"
        || (kind == "encoded" && v["encoding_format"] == "girr_parameters")
    {
        let (dk, fk, sk) = if kind == "parameters" {
            ("device", "function", "subdevice")
        } else {
            ("D", "F", "S")
        };
        let s = if p[sk].is_null() || p[sk] == -1 {
            None
        } else {
            Some(bounded(&p[sk], 255)?)
        };
        (bounded(&p[dk], 0xffffff)?, bounded(&p[fk], 65535)?, s)
    } else {
        return Err(fail("Catalog-only record"));
    };
    if ["rc5", "rc5x", "rc6", "rc6_0", "mce", "rc6-m-32", "rc6-6-32"].contains(&proto) {
        let first = toggle(proto, d, f, s, p, 0)?;
        let alt = toggle(proto, d, f, s, p, 1)?;
        return pack(
            36000,
            &first,
            Some((&alt, if proto.starts_with("rc5") { 2 } else { 3 })),
            None,
        );
    }
    if parsed {
        let (hz, t, rep, period) = match proto {
            "nec" if d <= 255 && f <= 255 => (
                38000,
                distance(
                    &[9000, 4500],
                    &[(d, 8), (d ^ 255, 8), (f, 8), (f ^ 255, 8)],
                    560,
                    1690,
                    560,
                    false,
                ),
                vec![9000, 2250, 560],
                108000,
            ),
            "necext" if d <= 65535 && f <= 65535 => (
                38000,
                distance(&[9000, 4500], &[(d, 16), (f, 16)], 560, 1690, 560, false),
                vec![9000, 2250, 560],
                108000,
            ),
            "nec42" if d <= 8191 && f <= 255 => (
                38000,
                packet(
                    &[9000, 4500],
                    &[(d, 13), (d ^ 8191, 13), (f, 8), (f ^ 255, 8)],
                    564,
                ),
                vec![9000, 2250, 560],
                108000,
            ),
            "nec42ext" if d <= 0x3ffffff && f <= 65535 => (
                38000,
                packet(&[9000, 4500], &[(d, 26), (f, 16)], 564),
                vec![9000, 2250, 560],
                108000,
            ),
            "samsung32" if d <= 255 && f <= 255 => (
                38000,
                distance(
                    &[4500, 4500],
                    &[(d, 8), (d, 8), (f, 8), (f ^ 255, 8)],
                    550,
                    1650,
                    550,
                    false,
                ),
                vec![],
                108000,
            ),
            "rca" if d <= 15 && f <= 255 => {
                let t = distance(
                    &[4000, 4000],
                    &[(d, 4), (f, 8), (d ^ 15, 4), (f ^ 255, 8)],
                    500,
                    2000,
                    1000,
                    false,
                );
                let period = sum(&t) as u32 + 8000;
                (38000, t, vec![], period)
            }
            "kaseikyo" if d <= 0x3ffffff && f <= 1023 => {
                let m = d >> 8 & 255;
                let n = d >> 16 & 255;
                let x = ((m ^ n) ^ ((m ^ n) >> 4)) & 15 | (d >> 4 & 15) << 4;
                let y = d & 15 | (f & 15) << 4;
                let z = (d >> 24 & 3) << 6 | f >> 4;
                let t = packet(
                    &[3456, 1728],
                    &[(m, 8), (n, 8), (x, 8), (y, 8), (z, 8), (x ^ y ^ z, 8)],
                    432,
                );
                let period = 130000.max(sum(&t) as u32 + 2000);
                (38000, t, vec![], period)
            }
            _ => return Err(fail("Unsupported parsed protocol or invalid field width")),
        };
        return plan(hz, t, rep, period, period);
    }
    if d > 255 || f > 65535 {
        return Err(fail("Parameter field width"));
    }
    let no_sub = || {
        if s.is_none() {
            Ok(())
        } else {
            Err(fail("Unexpected subdevice"))
        }
    };
    let sub = || s.ok_or("Missing subdevice");
    let mut hold = vec![];
    let mut p1 = 0;
    let (hz, t, p0) = match proto {
        "nec1" | "nec2" | "necx1" | "necx2" | "nec1-f16" | "nec2-f16" | "nec1-rnc" if f <= 255 => {
            let ext = proto.starts_with("necx");
            let sub = s.unwrap_or(if ext { d } else { d ^ 255 });
            let mut last = f ^ 255;
            if proto.ends_with("f16") {
                last = p
                    .get("E")
                    .map(|v| bounded(v, 255))
                    .transpose()?
                    .unwrap_or(last);
            }
            if proto == "nec1-rnc" {
                last = (last & 15) << 4 | last >> 4;
            }
            if proto == "necx1" {
                hold = vec![4512, 4512, 564, if d & 1 != 0 { 564 } else { 1692 }, 564];
            } else if proto.starts_with("nec1") {
                hold = vec![9000, 2250, 560];
            }
            (
                38000,
                distance(
                    &[if ext { 4500 } else { 9000 }, 4500],
                    &[(d, 8), (sub, 8), (f, 8), (last, 8)],
                    560,
                    1690,
                    560,
                    false,
                ),
                108000,
            )
        }
        "apple" if f <= 127 => {
            let s = s.unwrap_or(135);
            let pair = p
                .get("PairID")
                .map(|v| bounded(v, 255))
                .transpose()?
                .unwrap_or(0);
            let parity =
                1 - (d.count_ones() + s.count_ones() + f.count_ones() + pair.count_ones()) % 2;
            hold = vec![9024, 2256, 564];
            (
                38400,
                packet(
                    &[9024, 4512],
                    &[(d, 8), (s, 8), (f << 1 | parity, 8), (pair, 8)],
                    564,
                ),
                108000,
            )
        }
        "roku" if f <= 127 => {
            let t = packet(
                &[9024, 4512],
                &[
                    (d, 8),
                    (s.unwrap_or(d ^ 255), 8),
                    (f, 8),
                    ((f ^ 127) | 128, 8),
                ],
                564,
            );
            hold = t.clone();
            hold[49] = 1692;
            hold[65] = 564;
            (38000, t, 108000)
        }
        "sony12" | "sony15" | "sony20" if f <= 127 => {
            let dw = if proto == "sony15" { 8 } else { 5 };
            if d >= 1 << dw {
                return Err(fail("Sony device width"));
            }
            let mut fields = vec![(f, 7), (d, dw)];
            if proto == "sony20" {
                fields.push((sub()?, 8));
            } else {
                no_sub()?;
            }
            let mut frame = vec![2400];
            for (v, n) in fields {
                for i in 0..n {
                    frame.extend([600, if v & (1 << i) != 0 { 1200 } else { 600 }]);
                }
            }
            let gap = 45000 - sum(&frame) as u32;
            let t = [
                frame.clone(),
                vec![gap],
                frame.clone(),
                vec![gap],
                frame.clone(),
            ]
            .concat();
            hold = frame;
            p1 = 45000;
            (40000, t, 135000)
        }
        "xmp" | "xmp-1" | "xmp-2" if f <= if proto == "xmp" { 65535 } else { 255 } => {
            let s = sub()?;
            let oem = p
                .get("OEM")
                .map(|v| bounded(v, 255))
                .transpose()?
                .unwrap_or(68);
            let f = if proto == "xmp-1" { f << 8 } else { f };
            let render = |toggle: u32| {
                let mut a = [s >> 4, 0, s & 15, 15, oem >> 4, oem & 15, d >> 4, d & 15];
                a[1] = (16 - a.iter().sum::<u32>() % 16) % 16;
                let mut b = [
                    s >> 4,
                    0,
                    toggle,
                    s & 15,
                    f >> 12,
                    (f >> 8) & 15,
                    (f >> 4) & 15,
                    f & 15,
                ];
                b[1] = (16 - b.iter().sum::<u32>() % 16) % 16;
                let wave = |arr: [u32; 8]| {
                    let mut t = vec![];
                    for n in arr {
                        t.extend([210, if n == 5 { 1449 } else { 760 + 136 * n }]);
                    }
                    t.push(210);
                    t
                };
                [wave(a), vec![13800], wave(b)].concat()
            };
            let t = render(0);
            hold = render(8);
            p1 = sum(&hold) as u32 + 80400;
            let period = sum(&t) as u32 + 80400;
            (38000, t, period)
        }
        "jvc" if f <= 255 => {
            no_sub()?;
            let t = packet(&[8432, 4216], &[(d, 8), (f, 8)], 527);
            hold = t[2..].to_vec();
            p1 = 46420;
            (37900, t, 59080)
        }
        "panasonic" | "jvc-48" if f <= 255 => {
            let s = sub()?;
            let (m, n) = if proto == "panasonic" {
                (2, 32)
            } else {
                (3, 1)
            };
            let t = packet(
                &[3456, 1728],
                &[(m, 8), (n, 8), (d, 8), (s, 8), (f, 8), (d ^ s ^ f, 8)],
                432,
            );
            let period = sum(&t) as u32 + 74736;
            (37000, t, period)
        }
        "samsung36" if f <= 255 => {
            let mut t = packet(&[4500, 4500], &[(d, 8), (sub()?, 8)], 560);
            t.push(5040);
            t.extend(packet(
                &[],
                &[(bounded(&p["E"], 15)?, 4), (f, 8), (f ^ 255, 8)],
                560,
            ));
            (37900, t, 108000)
        }
        "samsung20" if d <= 63 && f <= 255 => {
            let s = sub()?;
            if s > 63 {
                return Err(fail("Samsung20 subdevice"));
            }
            (
                38400,
                packet(&[4512, 4512], &[(d, 6), (s, 6), (f, 8)], 564),
                100000,
            )
        }
        "pioneer" if f <= 255 => (
            40000,
            packet(
                &[9024, 4512],
                &[(d, 8), (s.unwrap_or(d ^ 255), 8), (f, 8), (f ^ 255, 8)],
                564,
            ),
            108000,
        ),
        "sharp" | "denon" if d <= 31 && f <= 255 => {
            no_sub()?;
            let a = distance(
                &[],
                &[(d, 5), (f, 8), (if proto == "sharp" { 1 } else { 0 }, 2)],
                264,
                1848,
                792,
                false,
            );
            let b = distance(
                &[],
                &[
                    (d, 5),
                    (f ^ 255, 8),
                    (if proto == "sharp" { 2 } else { 3 }, 2),
                ],
                264,
                1848,
                792,
                false,
            );
            let gap = 67000 - sum(&a) as u32;
            (38000, [a, vec![gap], b].concat(), 134000)
        }
        "rca" if d <= 15 && f <= 255 => {
            no_sub()?;
            let t = distance(
                &[3680, 3680],
                &[(d, 4), (f, 8), (d ^ 15, 4), (f ^ 255, 8)],
                460,
                1840,
                920,
                true,
            );
            let period = sum(&t) as u32 + 7360;
            (58000, t, period)
        }
        "mitsubishi" if d <= 127 && f <= 255 => {
            no_sub()?;
            let t = distance(&[], &[(d, 8), (f, 8)], 300, 2100, 900, false);
            let period = sum(&t) as u32 + 24000;
            (32600, t, period)
        }
        "sampo" if d <= 63 && f <= 63 => {
            let s = sub()?;
            if s > 63 {
                return Err(fail("Sampo subdevice"));
            }
            let t = packet(&[3332, 3332], &[(d, 6), (f, 6), (s, 6), (f ^ 63, 6)], 833);
            let period = sum(&t) as u32 + 32487;
            (38400, t, period)
        }
        "nokia" if f <= 255 => {
            let mut t = vec![417, 278];
            for v in [d, sub()?, f] {
                for i in [6, 4, 2, 0] {
                    t.extend([167, ((10 + 6 * ((v >> i) & 3)) * 1_000_000 + 18000) / 36000]);
                }
            }
            t.push(167);
            (36000, t, 100000)
        }
        "dishplayer" if d <= 3 && f <= 63 => {
            let s = sub()?;
            if s > 31 {
                return Err(fail("Dishplayer subdevice"));
            }
            let t = distance(
                &[535, 5885],
                &[(f, 6), (s, 5), (d, 2)],
                535,
                1605,
                2675,
                true,
            );
            hold = t[2..].to_vec();
            p1 = sum(&hold) as u32 + 5885;
            let period = sum(&t) as u32 + 5885;
            (38400, t, period)
        }
        "kaseikyo" if d <= 15 && f <= 255 => {
            let s = sub()?;
            let e = bounded(&p["E"], 15)?;
            let m = bounded(&p["M"], 255)?;
            let n = bounded(&p["N"], 255)?;
            let x = ((m ^ n) >> 4) ^ (m ^ n);
            let check = d ^ s ^ f ^ (e << 4);
            let c = (check >> 4) ^ check;
            let t = packet(
                &[3456, 1728],
                &[
                    (m, 8),
                    (n, 8),
                    (x & 15, 4),
                    (d, 4),
                    (s, 8),
                    (f, 8),
                    (e, 4),
                    (c & 15, 4),
                ],
                432,
            );
            let period = sum(&t) as u32 + 74736;
            (37000, t, period)
        }
        _ => return Err(fail("Unsupported parameter protocol or field width")),
    };
    plan(hz, t, hold, p0, if p1 == 0 { p0 } else { p1 })
}
/// Pronto learned IR, preserving intro and hold pairs (no inferred carrier).
pub fn pronto(name: &str, s: &str) -> Result<Value> {
    let words: Vec<u32> = s
        .split_whitespace()
        .map(|w| {
            u16::from_str_radix(w, 16)
                .map(|v| v as u32)
                .map_err(|_| fail("Invalid Pronto hex"))
        })
        .collect::<Result<_>>()?;
    if words.len() < 6 || words.len() > 16388 || words[0] != 0 || words[1] == 0 {
        return Err(fail("Unsupported Pronto record"));
    }
    let (n, r) = (words[2], words[3]);
    if (n + r) as usize * 2 != words.len() - 4 {
        return Err(fail("Pronto pair count"));
    }
    let unit = words[1] as f64 * 0.241246;
    let hz = (1_000_000. / unit).round() as u32;
    let timings: Vec<u32> = words[4..]
        .iter()
        .map(|v| (*v as f64 * unit).round() as u32)
        .collect();
    Ok(
        json!({"name":name,"kind":"raw","carrier_hz":hz,"timings_us":timings,"pronto_hex":s,"intro_pairs":n,"repeat_pairs":r}),
    )
}

/// Validate a recovered, already-encoded IR payload without normalizing or
/// re-encoding it. Return the firmware capability bits needed to reproduce it.
pub fn wire_capabilities(b: &[u8]) -> Result<u32> {
    use crate::{u16le, u32le};
    if b.len() < 8 {
        return Err(fail("Short IR wire record"));
    }
    let hz = u32le(b, 0);
    let n = u16le(b, 4) as usize;
    let fmt = u16le(b, 6);
    if !(30000..=60000).contains(&hz) || n == 0 || n > 255 || n % 2 == 0 || fmt > 4 {
        return Err(fail("Invalid IR wire header"));
    }
    let mut caps = if fmt == 0 { 0 } else { 65536 };
    let wave = |bytes: &[u8], stride: usize| -> Vec<u32> {
        bytes
            .chunks_exact(stride)
            .map(|v| {
                if stride == 4 {
                    u32le(v, 0)
                } else {
                    u16le(v, 0) as u32
                }
            })
            .collect()
    };
    let mut waves = Vec::new();
    if fmt == 4 {
        if b.len() < 18 {
            return Err(fail("Short IR repeat header"));
        }
        let rc = u16le(b, 16) as usize;
        if rc > 255 || (rc != 0 && rc % 2 == 0) || b.len() != 18 + 2 * (n + rc) {
            return Err(fail("Invalid IR repeat counts"));
        }
        let first = wave(&b[18..18 + 2 * n], 2);
        let repeat = wave(&b[18 + 2 * n..], 2);
        let p0 = u32le(b, 8);
        let p1 = u32le(b, 12);
        pack(hz, &first, None, Some((&repeat, p0, p1)))?;
        waves.push(first);
        waves.push(repeat);
        caps |= 131072;
    } else {
        let stride = if fmt == 1 { 4 } else { 2 };
        let end = 8 + stride * n;
        if b.len() < end {
            return Err(fail("Truncated IR wire timings"));
        }
        let first = wave(&b[8..end], stride);
        if fmt <= 1 {
            if b.len() != end
                || (fmt == 0 && !limits(&first))
                || (fmt == 1 && !sequence(&first, hz))
            {
                return Err(fail("Invalid IR waveform format"));
            }
        } else {
            if b.len() < end + 2 {
                return Err(fail("Truncated toggle count"));
            }
            let rc = u16le(b, end) as usize;
            if rc == 0 || rc > 96 || n > 96 || b.len() != end + 2 + 2 * rc {
                return Err(fail("Invalid toggle counts"));
            }
            let other = wave(&b[end + 2..], 2);
            pack(hz, &first, Some((&other, fmt)), None)?;
            if n > 64 || rc > 64 {
                caps |= 131072;
            }
            waves.push(other);
        }
        waves.push(first);
    }
    if waves
        .iter()
        .any(|w| w.iter().skip(1).step_by(2).any(|v| *v >= 18000))
    {
        caps |= 128;
    }
    Ok(caps)
}
