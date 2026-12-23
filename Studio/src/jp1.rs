//! Explicit UEI executor definitions matching Python Studio r0.25.
//! Unsupported variants and custom executors are never executed.
use serde_json::{json, Value};
fn rev(v: u8, n: u32) -> u8 {
    v.reverse_bits() >> (8 - n)
}
fn rc(v: u8, n: u32) -> u8 {
    rev(v ^ ((1u16 << n) - 1) as u8, n)
}
pub fn translate(
    proto: &str,
    pid: &[u8],
    variant: &str,
    a: &[u8],
    b: &[u8],
    parms: &[Option<i64>],
) -> Option<Value> {
    let p = proto.to_lowercase();
    let p = p.as_str();
    if !variant.is_empty()
        && !matches!(
            (p, variant),
            ("rca", "2")
                | ("nec 4dev combo", "2")
                | ("nec 4dev yamaha combo", "JP1")
                | ("nec1 2dev combo", "1")
                | ("nec combo", "JP1")
                | ("sony combo (12/15/20)", "new")
                | ("sony combo", "new")
                | ("sony combo (new)", "new")
                | ("xmp", "2")
        )
    {
        return None;
    }
    let r = |name: &str, d: u8, s: Option<u8>, f: u8| json!({"kind":"parameters","protocol":name,"parameters":{"device":d,"subdevice":s,"function":f}});
    let extra = |name: &str, d: u8, s: u8, f: u16, k: &str, v: u8| {
        let mut x = json!({"kind":"encoded","protocol":name,"encoding_format":"girr_parameters","named_parameters":{"D":d,"S":s,"F":f}});
        x["named_parameters"][k] = json!(v);
        x
    };
    let rc8 = |v| rc(v, 8);
    let rev8 = |v| rev(v, 8);
    let style = |x: u8| ["NEC1", "NEC2", "NECx1", "NECx2"][(((x >> 3) & 2) | (x & 1)) as usize];
    Some(match (p, pid, a, b) {
        ("nec1" | "nec2" | "necx1" | "necx2" | "nec generic", [0, 0x5a], [flags, d, s], [f]) => {
            let name = match flags {
                0 | 32 => "NEC1",
                1 | 33 => "NEC2",
                48 => "NECx1",
                49 => "NECx2",
                _ => return None,
            };
            if p != "nec generic" && !name.eq_ignore_ascii_case(p) {
                return None;
            }
            let d = rc8(*d);
            let s = if flags & 32 != 0 { rc8(*s) } else { d ^ 255 };
            if !parms.is_empty()
                && (parms[0] != Some(d as i64)
                    || parms
                        .get(1)
                        .is_some_and(|v| v.is_some() && *v != Some(s as i64)))
            {
                return None;
            }
            r(name, d, Some(s), rc8(*f))
        }
        ("nec1 combo" | "nec1 combo (official)", [0, 0xb6], [d], [s, f]) => {
            r("NEC1", rc8(*d), Some(rc8(*s)), rc8(*f))
        }
        ("nec1-f16x", [1, 0xba], [d, s], [f, e]) => {
            extra("NEC1-f16", rc8(*d), rc8(*s), rc8(*f) as u16, "E", rc8(*e))
        }
        ("nec1-f16 official", [1, 0xad], [], [d, s, f, e]) => {
            extra("NEC1-f16", rc8(*d), rc8(*s), rc8(*f) as u16, "E", rc8(*e))
        }
        ("nec1-rnc", [2, 6], [d, s], [f]) => r("NEC1-rnc", rev8(*d), Some(rev8(*s)), rev8(*f)),
        ("nec combo", [1, 0x40], [flags, d], [s, f]) if variant == "JP1" && flags & 254 == 0 => r(
            if flags & 1 != 0 { "NEC2" } else { "NEC1" },
            rc8(*d),
            Some(rc8(*s)),
            rc8(*f),
        ),
        ("nec1 2dev combo", [1, 0x41], a, [index, f])
            if a.len() == if variant == "1" { 4 } else { 6 } =>
        {
            if ![0, 128].contains(index) {
                return None;
            }
            let o = if *index == 0 { 0 } else { 2 };
            r("NEC1", rc8(a[o]), Some(rc8(a[o + 1])), rc8(*f))
        }
        ("nec 4dev combo" | "nec 4dev yamaha combo", [1, 0x1a], a, [f, flags])
            if a.len() == 8 && flags & 14 == 0 =>
        {
            if p == "nec 4dev combo" && variant != "2"
                || p == "nec 4dev yamaha combo" && (variant != "JP1" || flags & 32 == 0)
            {
                return None;
            }
            let o = 2 * (flags >> 6) as usize;
            let d = rc8(a[o]);
            r(
                style(*flags),
                d,
                Some(if flags & 32 != 0 {
                    rc8(a[o + 1])
                } else {
                    d ^ 255
                }),
                rc8(*f),
            )
        }
        ("nec 2dev combo", [1, 0x1a], a, [f, flags]) if a.len() == 4 && flags & 0x6e == 0x20 => {
            let o = if flags & 128 != 0 { 2 } else { 0 };
            r(style(*flags), rc8(a[o]), Some(rc8(a[o + 1])), rc8(*f))
        }
        ("jvc", [0, 0x34], [d], [f]) => r("JVC", rc8(*d), None, rc8(*f)),
        ("pioneer", [0, 0xe2], [d], [f]) => r("Pioneer", rc8(*d), None, rc8(*f)),
        ("mitsubishi", [0, 0x14], [d], [f]) => r("Mitsubishi", rc8(*d), None, rc8(*f)),
        ("panasonic", [0, 0xc9], [_, m, n, d, s], [f]) => {
            let dp = u8::try_from(parms.first().copied().flatten()?).ok()?;
            let sp = u8::try_from(parms.get(1).copied().flatten()?).ok()?;
            let (m, n) = (rc8(*m), rc8(*n));
            if rc8(*s) != sp
                || rc8(*d) & 0xf0 != dp & 0xf0
                || ![(2, 32), (3, 1)].contains(&(m, n))
                || dp & 15 != (((m ^ n) >> 4) ^ (m ^ n)) & 15
            {
                return None;
            }
            r(
                if (m, n) == (2, 32) {
                    "Panasonic"
                } else {
                    "JVC-48"
                },
                dp,
                Some(sp),
                rc8(*f),
            )
        }
        ("sharp" | "denon", [0, 0x1c], [d], [f]) if d & 7 == if p == "sharp" { 4 } else { 0 } => {
            r(p, rc(d >> 3, 5), None, rev8(*f))
        }
        ("samsung20", [0, 0x2f], [d, s], [f]) if (d | s) & 3 == 0 => {
            r(p, rc(d >> 2, 6), Some(rc(s >> 2, 6)), rc8(*f))
        }
        ("samsung36", [1, 0xb5], [d, s, e], [f]) => {
            extra(p, rev8(*d), rev8(*s), rev8(*f) as u16, "E", rev(e >> 4, 4))
        }
        ("rc-5" | "rc5", [0, 0xe8], a, [f]) if a.len() == 3 && f & 3 < 3 => {
            let v = a[(f & 3) as usize];
            r(
                "RC5",
                31 ^ (v & 31),
                None,
                (63 ^ (f >> 2)) + if v & 64 != 0 { 64 } else { 0 },
            )
        }
        ("rc-5x", [0, 0xf2], [a], [x, y]) => r(
            "RC5x",
            31 ^ (a & 31),
            Some((63 ^ (x >> 2)) + if a & 64 != 0 { 64 } else { 0 }),
            63 ^ (((x & 3) << 4) | (y >> 4)),
        ),
        ("rc-5/5x combo", [0, 0x73], a, [x, y]) if a.len() == 4 => {
            if y & 1 == 0 {
                r(
                    "RC5",
                    31 ^ (x & 31),
                    None,
                    (63 ^ (y >> 2)) + if x & 64 != 0 { 64 } else { 0 },
                )
            } else {
                let v = a[((y >> 1) & 3) as usize];
                r(
                    "RC5x",
                    31 ^ (v & 31),
                    Some((63 ^ (x >> 2)) + if v & 64 != 0 { 64 } else { 0 }),
                    63 ^ (((x & 3) << 4) | (y >> 4)),
                )
            }
        }
        ("sony 12/15" | "sony12/15", [0, 0xca], a, [b]) if a.len() == 3 && a[2] & 63 == 0 => {
            let i = (b & 1) as usize;
            r(
                if a[2] & (128 >> i) != 0 {
                    "Sony15"
                } else {
                    "Sony12"
                },
                rev8(a[i]),
                None,
                rev(b >> 1, 7),
            )
        }
        ("sony20", [0, 0xde], [d, s, d2], [b]) => {
            if b & 1 != 0 {
                r("Sony12", rev8(*d2), None, rev(b >> 1, 7))
            } else {
                r("Sony20", rev(d >> 3, 5), Some(rev8(*s)), rev(b >> 1, 7))
            }
        }
        ("sony combo (12/15/20)" | "sony combo" | "sony combo (new)", [0 | 1, 0x27], a, [x, y])
            if a.len() == 4 && variant == "new" =>
        {
            let f = rev(x >> 1, 7);
            if x & 1 != 0 {
                r("Sony15", rev8(*y), None, f)
            } else if y & 1 != 0 {
                r(
                    "Sony20",
                    rev(y >> 3, 5),
                    Some(rev8(a[((y >> 1) & 3) as usize])),
                    f,
                )
            } else {
                r("Sony12", rev(y >> 3, 5), None, f)
            }
        }
        ("nokia", [0, 0xed], [d, s], [f]) => r("Nokia", *d, Some(*s), *f),
        ("xmp", [1, 0x6c], [x, y, oem, d], [a, b]) if variant == "2" && y & 8 != 0 => extra(
            "XMP",
            *d,
            (x & 240) | (y >> 4),
            u16::from_be_bytes([*a, *b]),
            "OEM",
            *oem,
        ),
        ("rc-6" | "rc6", [0, 0x58], [128, d], [f]) => r("RC6", *d, None, *f),
        ("rca", [0, 0xaf], [d], [f]) if variant.is_empty() => r("RCA", d >> 4, None, *f),
        ("rca", [0, 0xaf], [d], [f]) if variant == "2" && d & 15 == 0 => {
            r("RCA", 15 ^ (d >> 4), None, f ^ 255)
        }
        _ => return None,
    })
}
