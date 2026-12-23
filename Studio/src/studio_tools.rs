//! Local Studio selection and macro editing policies. No transport operations.
use crate::{
    catalog::{encode, Model},
    layout::{self, Project},
    put16, u16le, Result,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
fn norm(s: &str) -> String {
    casefold(s)
        .replace(['−', '－'], "-")
        .replace('＋', "+")
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '+' | '-'))
        .collect()
}
pub fn matches_control(label: &str, name: &str) -> bool {
    let n = norm(name);
    let names: &[&str] = match label {
        "1" => &[
            "1",
            "button1",
            "d1",
            "digit1",
            "key1",
            "keynumeric1",
            "keyone",
            "num1",
            "number1",
            "numeric1",
            "numpad1",
            "one",
        ],
        "2" => &[
            "2",
            "button2",
            "d2",
            "digit2",
            "key2",
            "keynumeric2",
            "keytwo",
            "num2",
            "number2",
            "numeric2",
            "numpad2",
            "two",
        ],
        "3" => &[
            "3",
            "button3",
            "d3",
            "digit3",
            "key3",
            "keynumeric3",
            "keythree",
            "num3",
            "number3",
            "numeric3",
            "numpad3",
            "three",
        ],
        "Power" => &[
            "keypower",
            "onoff",
            "power",
            "poweronoff",
            "powertoggle",
            "pwr",
        ],
        "4" => &[
            "4",
            "button4",
            "d4",
            "digit4",
            "four",
            "key4",
            "keyfour",
            "keynumeric4",
            "num4",
            "number4",
            "numeric4",
            "numpad4",
        ],
        "5" => &[
            "5",
            "button5",
            "d5",
            "digit5",
            "five",
            "key5",
            "keyfive",
            "keynumeric5",
            "num5",
            "number5",
            "numeric5",
            "numpad5",
        ],
        "6" => &[
            "6",
            "button6",
            "d6",
            "digit6",
            "key6",
            "keynumeric6",
            "keysix",
            "num6",
            "number6",
            "numeric6",
            "numpad6",
            "six",
        ],
        "Vol+" => &[
            "audiovolumeup",
            "keyvolume+",
            "keyvolumeinc",
            "keyvolumeup",
            "keyvolup",
            "vol+",
            "volinc",
            "volincrease",
            "volplus",
            "volume+",
            "volumeinc",
            "volumeincrease",
            "volumeincrement",
            "volumeplus",
            "volumeup",
            "volup",
            "volupp",
        ],
        "7" => &[
            "7",
            "button7",
            "d7",
            "digit7",
            "key7",
            "keynumeric7",
            "keyseven",
            "num7",
            "number7",
            "numeric7",
            "numpad7",
            "seven",
        ],
        "8" => &[
            "8",
            "button8",
            "d8",
            "digit8",
            "eight",
            "key8",
            "keyeight",
            "keynumeric8",
            "num8",
            "number8",
            "numeric8",
            "numpad8",
        ],
        "9" => &[
            "9",
            "button9",
            "d9",
            "digit9",
            "key9",
            "keynine",
            "keynumeric9",
            "nine",
            "num9",
            "number9",
            "numeric9",
            "numpad9",
        ],
        "Vol-" => &[
            "audiovolumedown",
            "keyvoldn",
            "keyvoldown",
            "keyvoldwn",
            "keyvolume-",
            "keyvolumedec",
            "keyvolumedn",
            "keyvolumedown",
            "keyvolumedwn",
            "vol-",
            "voldec",
            "voldecrease",
            "voldn",
            "voldown",
            "voldwn",
            "volminus",
            "volume-",
            "volumedec",
            "volumedecrease",
            "volumedecrement",
            "volumedn",
            "volumedown",
            "volumedwn",
            "volumeminus",
        ],
        "Ch+" => &[
            "ch+",
            "channel+",
            "channelincrease",
            "channelplus",
            "channelup",
            "chanup",
            "chinc",
            "chplus",
            "chup",
            "keychannelup",
            "keychup",
            "programmeup",
            "programup",
            "progup",
        ],
        "0" => &[
            "0",
            "button0",
            "d0",
            "digit0",
            "key0",
            "keynumeric0",
            "keyzero",
            "num0",
            "number0",
            "numeric0",
            "numpad0",
            "zero",
        ],
        "Ch-" => &[
            "ch-",
            "chandn",
            "chandown",
            "chandwn",
            "channel-",
            "channeldecrease",
            "channeldn",
            "channeldown",
            "channeldwn",
            "channelminus",
            "chdec",
            "chdn",
            "chdown",
            "chdwn",
            "chminus",
            "keychanneldown",
            "keychdn",
            "keychdown",
            "keychdwn",
            "progdown",
            "programdown",
            "programmedown",
        ],
        "Up" => &["arrowup", "cursorup", "directionup", "keyup", "navup", "up"],
        "Down" => &[
            "arrowdown",
            "cursordown",
            "directiondown",
            "down",
            "keydown",
            "navdown",
        ],
        "Left" => &[
            "arrowleft",
            "cursorleft",
            "directionleft",
            "keyleft",
            "left",
            "navleft",
        ],
        "Right" => &[
            "arrowright",
            "cursorright",
            "directionright",
            "keyright",
            "navright",
            "right",
        ],
        "OK" => &["directionok", "enter", "keyok", "ok", "select"],
        "Back" => &["back", "exit", "keyback", "keyexit", "return"],
        "Input" => &["input", "inputnext", "keyinput", "source", "sourcenext"],
        "Mute" => &["keymute", "mute"],
        "Play" => &["keyplay", "play", "playpause"],
        "Home" => &["home", "keyhome"],
        _ => return n == norm(label),
    };
    names.contains(&n.as_str())
}
pub fn suggested(m: &Model) -> Vec<bool> {
    let mut chosen = vec![false; m.commands.len()];
    if m.source == "synthetic-demo" {
        return chosen;
    }
    let encoded: Vec<_> = m.commands.iter().map(|c| encode(c).ok()).collect();
    let mut priority = vec![];
    for label in layout::KEYS.into_iter().chain([
        "Up", "Down", "Left", "Right", "OK", "Back", "Input", "Mute", "Play", "Home",
    ]) {
        let mut unique = BTreeMap::new();
        for (i, c) in m.commands.iter().enumerate() {
            if matches_control(label, c["name"].as_str().unwrap_or("")) {
                if let Some(v) = &encoded[i] {
                    unique.entry(v.clone()).or_insert(i);
                }
            }
        }
        if unique.len() == 1 {
            priority.push(*unique.values().next().unwrap());
        }
    }
    priority.extend(0..m.commands.len());
    let mut size = 88;
    let mut count = 0;
    // Budget includes a conservative PDP4 per-widget and label allowance.
    for i in priority {
        if !chosen[i] {
            if let Some((_, b)) = &encoded[i] {
                if count < 128 && size + 28 + b.len() + 80 <= layout::MAX {
                    chosen[i] = true;
                    count += 1;
                    size += 28 + b.len() + 80;
                }
            }
        }
    }
    chosen
}
pub fn retain_tag(s: &str) -> Result<[u8; 8]> {
    let s = s.trim();
    if s.is_empty() {
        return Ok([0; 8]);
    }
    if s.len() > 128 {
        return Err("Shared equipment tag exceeds 128 bytes".into());
    }
    if let Some(h) = s
        .strip_prefix('#')
        .filter(|h| h.len() == 16 && h.bytes().all(|v| v.is_ascii_hexdigit()))
    {
        let mut out = [0; 8];
        for n in 0..8 {
            out[n] = u8::from_str_radix(&h[n * 2..n * 2 + 2], 16).map_err(|e| e.to_string())?;
        }
        return Ok(out);
    }
    // Python uses Unicode casefold; common ASCII equipment names match exactly.
    let folded = casefold(s);
    Ok(
        Sha256::digest(format!("PicoRem equipment:{folded}").as_bytes())[..8]
            .try_into()
            .unwrap(),
    )
}
pub fn macro_steps(p: &Project, idx: usize) -> Result<Vec<(u8, u16)>> {
    let i = layout::base_info(&p.base)?;
    if i.routes.get(idx) != Some(&3) {
        return Err("Choose an existing macro".into());
    }
    let o = i.offsets[idx];
    let n = u16le(&p.base, o + 24) as usize;
    Ok(p.base[o + 28..o + 28 + n]
        .chunks_exact(3)
        .map(|s| (s[0], u16le(s, 1)))
        .collect())
}
/// Edit in a clone, then place all leaves before macros and remap ALL consumers,
/// including existing legacy tiles, navigation, PDP4 widgets, and activity steps.
pub fn replace_macro(p: &mut Project, idx: usize, name: &str, steps: &[(u8, u16)]) -> Result<()> {
    let i = layout::base_info(&p.base)?;
    if i.routes.get(idx) != Some(&3)
        || steps.is_empty()
        || steps.len() > 32
        || steps
            .iter()
            .any(|(n, d)| *d > 30000 || i.routes.get(*n as usize).is_none_or(|r| *r == 3))
    {
        return Err("Invalid macro edit".into());
    }
    let label = crate::workspace::clean_name(name, 23);
    if i.names
        .iter()
        .enumerate()
        .any(|(n, v)| n != idx && v == &label)
    {
        return Err("Command label already exists".into());
    }
    let order: Vec<_> = (0..i.names.len())
        .filter(|n| i.routes[*n] != 3)
        .chain((0..i.names.len()).filter(|n| i.routes[*n] == 3))
        .collect();
    let mut remap = [255u8; 256];
    for (n, o) in order.iter().enumerate() {
        remap[*o] = n as u8;
    }
    let mut out = p.clone();
    let mut base = p.base[..56].to_vec();
    for x in &mut base[40..55] {
        *x = remap[*x as usize];
    }
    for old in order {
        let o = i.offsets[old];
        let size = u16le(&p.base, o + 24) as usize;
        let mut payload = p.base[o + 28..o + 28 + size].to_vec();
        if old == idx {
            payload.clear();
            for (n, d) in steps {
                payload.push(*n);
                put16(&mut payload, *d);
            }
        }
        if i.routes[old] == 3 {
            for s in payload.chunks_exact_mut(3) {
                s[0] = remap[s[0] as usize];
            }
        }
        layout::fixed(
            &mut base,
            if old == idx { &label } else { &i.names[old] },
            24,
        );
        put16(&mut base, payload.len() as u16);
        put16(&mut base, i.routes[old]);
        base.extend(payload);
    }
    let mut ext = p.base[i.ext..].to_vec();
    for x in &mut ext[24..29] {
        *x = remap[*x as usize];
    }
    let tiles = ext[21] as usize;
    for t in ext[32..32 + tiles * 50].chunks_exact_mut(50) {
        t[0] = remap[t[0] as usize];
    }
    for s in ext[32 + tiles * 50..].chunks_exact_mut(11) {
        s[0] = remap[s[0] as usize];
    }
    base.extend(ext);
    for page in &mut out.pages {
        for w in &mut page.widgets {
            if w.kind == 1 && w.action < 256 {
                w.action = remap[w.action as usize] as u16;
            }
            if w.kind == 10 {
                for g in &mut w.gesture {
                    *g = remap[*g as usize];
                }
            }
        }
    }
    out.base = base;
    out.compile()?;
    *p = out;
    Ok(())
}

/// Cross-source identity: compare named exact executable signals. For reference-only
/// records compare the full canonical source record rather than guessing equality.
pub fn duplicate_identity(m: &Model) -> String {
    let mut entries: Vec<_> = m
        .commands
        .iter()
        .map(|c| {
            let encoded =
                if c.get("carrier_source").is_some() || c.get("harmony_protocol").is_some() {
                    None
                } else {
                    encode(c)
                        .ok()
                        .filter(|(kind, _)| *kind == 0)
                        .map(|(_, b)| b)
                };
            let data = encoded.unwrap_or_else(|| {
                let mut v = c.clone();
                if let Some(obj) = v.as_object_mut() {
                    for key in ["id", "name", "lirc_original_name"] {
                        obj.remove(key);
                    }
                    if let Some(proto) = obj.get("protocol").and_then(serde_json::Value::as_str) {
                        obj.insert("protocol".into(), serde_json::json!(casefold(proto)));
                    }
                }
                serde_json::to_vec(&v).unwrap_or_default()
            });
            (
                casefold(c["name"].as_str().unwrap_or("")),
                format!("{:x}", Sha256::digest(data)),
            )
        })
        .collect();
    entries.sort();
    let norm = |v: &str| {
        casefold(&v.replace('_', " "))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let v = serde_json::json!([norm(&m.category), norm(&m.brand), norm(&m.model), entries]);
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&v).unwrap_or_default())
    )
}

pub(crate) fn casefold(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\u{b5}' => out.push_str("\u{3bc}"),
            '\u{df}' => out.push_str("ss"),
            '\u{149}' => out.push_str("\u{2bc}n"),
            '\u{17f}' => out.push_str("s"),
            '\u{1f0}' => out.push_str("j\u{30c}"),
            '\u{345}' => out.push_str("\u{3b9}"),
            '\u{390}' => out.push_str("\u{3b9}\u{308}\u{301}"),
            '\u{3b0}' => out.push_str("\u{3c5}\u{308}\u{301}"),
            '\u{3c2}' => out.push_str("\u{3c3}"),
            '\u{3d0}' => out.push_str("\u{3b2}"),
            '\u{3d1}' => out.push_str("\u{3b8}"),
            '\u{3d5}' => out.push_str("\u{3c6}"),
            '\u{3d6}' => out.push_str("\u{3c0}"),
            '\u{3f0}' => out.push_str("\u{3ba}"),
            '\u{3f1}' => out.push_str("\u{3c1}"),
            '\u{3f5}' => out.push_str("\u{3b5}"),
            '\u{587}' => out.push_str("\u{565}\u{582}"),
            '\u{13a0}' => out.push_str("\u{13a0}"),
            '\u{13a1}' => out.push_str("\u{13a1}"),
            '\u{13a2}' => out.push_str("\u{13a2}"),
            '\u{13a3}' => out.push_str("\u{13a3}"),
            '\u{13a4}' => out.push_str("\u{13a4}"),
            '\u{13a5}' => out.push_str("\u{13a5}"),
            '\u{13a6}' => out.push_str("\u{13a6}"),
            '\u{13a7}' => out.push_str("\u{13a7}"),
            '\u{13a8}' => out.push_str("\u{13a8}"),
            '\u{13a9}' => out.push_str("\u{13a9}"),
            '\u{13aa}' => out.push_str("\u{13aa}"),
            '\u{13ab}' => out.push_str("\u{13ab}"),
            '\u{13ac}' => out.push_str("\u{13ac}"),
            '\u{13ad}' => out.push_str("\u{13ad}"),
            '\u{13ae}' => out.push_str("\u{13ae}"),
            '\u{13af}' => out.push_str("\u{13af}"),
            '\u{13b0}' => out.push_str("\u{13b0}"),
            '\u{13b1}' => out.push_str("\u{13b1}"),
            '\u{13b2}' => out.push_str("\u{13b2}"),
            '\u{13b3}' => out.push_str("\u{13b3}"),
            '\u{13b4}' => out.push_str("\u{13b4}"),
            '\u{13b5}' => out.push_str("\u{13b5}"),
            '\u{13b6}' => out.push_str("\u{13b6}"),
            '\u{13b7}' => out.push_str("\u{13b7}"),
            '\u{13b8}' => out.push_str("\u{13b8}"),
            '\u{13b9}' => out.push_str("\u{13b9}"),
            '\u{13ba}' => out.push_str("\u{13ba}"),
            '\u{13bb}' => out.push_str("\u{13bb}"),
            '\u{13bc}' => out.push_str("\u{13bc}"),
            '\u{13bd}' => out.push_str("\u{13bd}"),
            '\u{13be}' => out.push_str("\u{13be}"),
            '\u{13bf}' => out.push_str("\u{13bf}"),
            '\u{13c0}' => out.push_str("\u{13c0}"),
            '\u{13c1}' => out.push_str("\u{13c1}"),
            '\u{13c2}' => out.push_str("\u{13c2}"),
            '\u{13c3}' => out.push_str("\u{13c3}"),
            '\u{13c4}' => out.push_str("\u{13c4}"),
            '\u{13c5}' => out.push_str("\u{13c5}"),
            '\u{13c6}' => out.push_str("\u{13c6}"),
            '\u{13c7}' => out.push_str("\u{13c7}"),
            '\u{13c8}' => out.push_str("\u{13c8}"),
            '\u{13c9}' => out.push_str("\u{13c9}"),
            '\u{13ca}' => out.push_str("\u{13ca}"),
            '\u{13cb}' => out.push_str("\u{13cb}"),
            '\u{13cc}' => out.push_str("\u{13cc}"),
            '\u{13cd}' => out.push_str("\u{13cd}"),
            '\u{13ce}' => out.push_str("\u{13ce}"),
            '\u{13cf}' => out.push_str("\u{13cf}"),
            '\u{13d0}' => out.push_str("\u{13d0}"),
            '\u{13d1}' => out.push_str("\u{13d1}"),
            '\u{13d2}' => out.push_str("\u{13d2}"),
            '\u{13d3}' => out.push_str("\u{13d3}"),
            '\u{13d4}' => out.push_str("\u{13d4}"),
            '\u{13d5}' => out.push_str("\u{13d5}"),
            '\u{13d6}' => out.push_str("\u{13d6}"),
            '\u{13d7}' => out.push_str("\u{13d7}"),
            '\u{13d8}' => out.push_str("\u{13d8}"),
            '\u{13d9}' => out.push_str("\u{13d9}"),
            '\u{13da}' => out.push_str("\u{13da}"),
            '\u{13db}' => out.push_str("\u{13db}"),
            '\u{13dc}' => out.push_str("\u{13dc}"),
            '\u{13dd}' => out.push_str("\u{13dd}"),
            '\u{13de}' => out.push_str("\u{13de}"),
            '\u{13df}' => out.push_str("\u{13df}"),
            '\u{13e0}' => out.push_str("\u{13e0}"),
            '\u{13e1}' => out.push_str("\u{13e1}"),
            '\u{13e2}' => out.push_str("\u{13e2}"),
            '\u{13e3}' => out.push_str("\u{13e3}"),
            '\u{13e4}' => out.push_str("\u{13e4}"),
            '\u{13e5}' => out.push_str("\u{13e5}"),
            '\u{13e6}' => out.push_str("\u{13e6}"),
            '\u{13e7}' => out.push_str("\u{13e7}"),
            '\u{13e8}' => out.push_str("\u{13e8}"),
            '\u{13e9}' => out.push_str("\u{13e9}"),
            '\u{13ea}' => out.push_str("\u{13ea}"),
            '\u{13eb}' => out.push_str("\u{13eb}"),
            '\u{13ec}' => out.push_str("\u{13ec}"),
            '\u{13ed}' => out.push_str("\u{13ed}"),
            '\u{13ee}' => out.push_str("\u{13ee}"),
            '\u{13ef}' => out.push_str("\u{13ef}"),
            '\u{13f0}' => out.push_str("\u{13f0}"),
            '\u{13f1}' => out.push_str("\u{13f1}"),
            '\u{13f2}' => out.push_str("\u{13f2}"),
            '\u{13f3}' => out.push_str("\u{13f3}"),
            '\u{13f4}' => out.push_str("\u{13f4}"),
            '\u{13f5}' => out.push_str("\u{13f5}"),
            '\u{13f8}' => out.push_str("\u{13f0}"),
            '\u{13f9}' => out.push_str("\u{13f1}"),
            '\u{13fa}' => out.push_str("\u{13f2}"),
            '\u{13fb}' => out.push_str("\u{13f3}"),
            '\u{13fc}' => out.push_str("\u{13f4}"),
            '\u{13fd}' => out.push_str("\u{13f5}"),
            '\u{1c80}' => out.push_str("\u{432}"),
            '\u{1c81}' => out.push_str("\u{434}"),
            '\u{1c82}' => out.push_str("\u{43e}"),
            '\u{1c83}' => out.push_str("\u{441}"),
            '\u{1c84}' => out.push_str("\u{442}"),
            '\u{1c85}' => out.push_str("\u{442}"),
            '\u{1c86}' => out.push_str("\u{44a}"),
            '\u{1c87}' => out.push_str("\u{463}"),
            '\u{1c88}' => out.push_str("\u{a64b}"),
            '\u{1e96}' => out.push_str("h\u{331}"),
            '\u{1e97}' => out.push_str("t\u{308}"),
            '\u{1e98}' => out.push_str("w\u{30a}"),
            '\u{1e99}' => out.push_str("y\u{30a}"),
            '\u{1e9a}' => out.push_str("a\u{2be}"),
            '\u{1e9b}' => out.push_str("\u{1e61}"),
            '\u{1e9e}' => out.push_str("ss"),
            '\u{1f50}' => out.push_str("\u{3c5}\u{313}"),
            '\u{1f52}' => out.push_str("\u{3c5}\u{313}\u{300}"),
            '\u{1f54}' => out.push_str("\u{3c5}\u{313}\u{301}"),
            '\u{1f56}' => out.push_str("\u{3c5}\u{313}\u{342}"),
            '\u{1f80}' => out.push_str("\u{1f00}\u{3b9}"),
            '\u{1f81}' => out.push_str("\u{1f01}\u{3b9}"),
            '\u{1f82}' => out.push_str("\u{1f02}\u{3b9}"),
            '\u{1f83}' => out.push_str("\u{1f03}\u{3b9}"),
            '\u{1f84}' => out.push_str("\u{1f04}\u{3b9}"),
            '\u{1f85}' => out.push_str("\u{1f05}\u{3b9}"),
            '\u{1f86}' => out.push_str("\u{1f06}\u{3b9}"),
            '\u{1f87}' => out.push_str("\u{1f07}\u{3b9}"),
            '\u{1f88}' => out.push_str("\u{1f00}\u{3b9}"),
            '\u{1f89}' => out.push_str("\u{1f01}\u{3b9}"),
            '\u{1f8a}' => out.push_str("\u{1f02}\u{3b9}"),
            '\u{1f8b}' => out.push_str("\u{1f03}\u{3b9}"),
            '\u{1f8c}' => out.push_str("\u{1f04}\u{3b9}"),
            '\u{1f8d}' => out.push_str("\u{1f05}\u{3b9}"),
            '\u{1f8e}' => out.push_str("\u{1f06}\u{3b9}"),
            '\u{1f8f}' => out.push_str("\u{1f07}\u{3b9}"),
            '\u{1f90}' => out.push_str("\u{1f20}\u{3b9}"),
            '\u{1f91}' => out.push_str("\u{1f21}\u{3b9}"),
            '\u{1f92}' => out.push_str("\u{1f22}\u{3b9}"),
            '\u{1f93}' => out.push_str("\u{1f23}\u{3b9}"),
            '\u{1f94}' => out.push_str("\u{1f24}\u{3b9}"),
            '\u{1f95}' => out.push_str("\u{1f25}\u{3b9}"),
            '\u{1f96}' => out.push_str("\u{1f26}\u{3b9}"),
            '\u{1f97}' => out.push_str("\u{1f27}\u{3b9}"),
            '\u{1f98}' => out.push_str("\u{1f20}\u{3b9}"),
            '\u{1f99}' => out.push_str("\u{1f21}\u{3b9}"),
            '\u{1f9a}' => out.push_str("\u{1f22}\u{3b9}"),
            '\u{1f9b}' => out.push_str("\u{1f23}\u{3b9}"),
            '\u{1f9c}' => out.push_str("\u{1f24}\u{3b9}"),
            '\u{1f9d}' => out.push_str("\u{1f25}\u{3b9}"),
            '\u{1f9e}' => out.push_str("\u{1f26}\u{3b9}"),
            '\u{1f9f}' => out.push_str("\u{1f27}\u{3b9}"),
            '\u{1fa0}' => out.push_str("\u{1f60}\u{3b9}"),
            '\u{1fa1}' => out.push_str("\u{1f61}\u{3b9}"),
            '\u{1fa2}' => out.push_str("\u{1f62}\u{3b9}"),
            '\u{1fa3}' => out.push_str("\u{1f63}\u{3b9}"),
            '\u{1fa4}' => out.push_str("\u{1f64}\u{3b9}"),
            '\u{1fa5}' => out.push_str("\u{1f65}\u{3b9}"),
            '\u{1fa6}' => out.push_str("\u{1f66}\u{3b9}"),
            '\u{1fa7}' => out.push_str("\u{1f67}\u{3b9}"),
            '\u{1fa8}' => out.push_str("\u{1f60}\u{3b9}"),
            '\u{1fa9}' => out.push_str("\u{1f61}\u{3b9}"),
            '\u{1faa}' => out.push_str("\u{1f62}\u{3b9}"),
            '\u{1fab}' => out.push_str("\u{1f63}\u{3b9}"),
            '\u{1fac}' => out.push_str("\u{1f64}\u{3b9}"),
            '\u{1fad}' => out.push_str("\u{1f65}\u{3b9}"),
            '\u{1fae}' => out.push_str("\u{1f66}\u{3b9}"),
            '\u{1faf}' => out.push_str("\u{1f67}\u{3b9}"),
            '\u{1fb2}' => out.push_str("\u{1f70}\u{3b9}"),
            '\u{1fb3}' => out.push_str("\u{3b1}\u{3b9}"),
            '\u{1fb4}' => out.push_str("\u{3ac}\u{3b9}"),
            '\u{1fb6}' => out.push_str("\u{3b1}\u{342}"),
            '\u{1fb7}' => out.push_str("\u{3b1}\u{342}\u{3b9}"),
            '\u{1fbc}' => out.push_str("\u{3b1}\u{3b9}"),
            '\u{1fbe}' => out.push_str("\u{3b9}"),
            '\u{1fc2}' => out.push_str("\u{1f74}\u{3b9}"),
            '\u{1fc3}' => out.push_str("\u{3b7}\u{3b9}"),
            '\u{1fc4}' => out.push_str("\u{3ae}\u{3b9}"),
            '\u{1fc6}' => out.push_str("\u{3b7}\u{342}"),
            '\u{1fc7}' => out.push_str("\u{3b7}\u{342}\u{3b9}"),
            '\u{1fcc}' => out.push_str("\u{3b7}\u{3b9}"),
            '\u{1fd2}' => out.push_str("\u{3b9}\u{308}\u{300}"),
            '\u{1fd3}' => out.push_str("\u{3b9}\u{308}\u{301}"),
            '\u{1fd6}' => out.push_str("\u{3b9}\u{342}"),
            '\u{1fd7}' => out.push_str("\u{3b9}\u{308}\u{342}"),
            '\u{1fe2}' => out.push_str("\u{3c5}\u{308}\u{300}"),
            '\u{1fe3}' => out.push_str("\u{3c5}\u{308}\u{301}"),
            '\u{1fe4}' => out.push_str("\u{3c1}\u{313}"),
            '\u{1fe6}' => out.push_str("\u{3c5}\u{342}"),
            '\u{1fe7}' => out.push_str("\u{3c5}\u{308}\u{342}"),
            '\u{1ff2}' => out.push_str("\u{1f7c}\u{3b9}"),
            '\u{1ff3}' => out.push_str("\u{3c9}\u{3b9}"),
            '\u{1ff4}' => out.push_str("\u{3ce}\u{3b9}"),
            '\u{1ff6}' => out.push_str("\u{3c9}\u{342}"),
            '\u{1ff7}' => out.push_str("\u{3c9}\u{342}\u{3b9}"),
            '\u{1ffc}' => out.push_str("\u{3c9}\u{3b9}"),
            '\u{ab70}' => out.push_str("\u{13a0}"),
            '\u{ab71}' => out.push_str("\u{13a1}"),
            '\u{ab72}' => out.push_str("\u{13a2}"),
            '\u{ab73}' => out.push_str("\u{13a3}"),
            '\u{ab74}' => out.push_str("\u{13a4}"),
            '\u{ab75}' => out.push_str("\u{13a5}"),
            '\u{ab76}' => out.push_str("\u{13a6}"),
            '\u{ab77}' => out.push_str("\u{13a7}"),
            '\u{ab78}' => out.push_str("\u{13a8}"),
            '\u{ab79}' => out.push_str("\u{13a9}"),
            '\u{ab7a}' => out.push_str("\u{13aa}"),
            '\u{ab7b}' => out.push_str("\u{13ab}"),
            '\u{ab7c}' => out.push_str("\u{13ac}"),
            '\u{ab7d}' => out.push_str("\u{13ad}"),
            '\u{ab7e}' => out.push_str("\u{13ae}"),
            '\u{ab7f}' => out.push_str("\u{13af}"),
            '\u{ab80}' => out.push_str("\u{13b0}"),
            '\u{ab81}' => out.push_str("\u{13b1}"),
            '\u{ab82}' => out.push_str("\u{13b2}"),
            '\u{ab83}' => out.push_str("\u{13b3}"),
            '\u{ab84}' => out.push_str("\u{13b4}"),
            '\u{ab85}' => out.push_str("\u{13b5}"),
            '\u{ab86}' => out.push_str("\u{13b6}"),
            '\u{ab87}' => out.push_str("\u{13b7}"),
            '\u{ab88}' => out.push_str("\u{13b8}"),
            '\u{ab89}' => out.push_str("\u{13b9}"),
            '\u{ab8a}' => out.push_str("\u{13ba}"),
            '\u{ab8b}' => out.push_str("\u{13bb}"),
            '\u{ab8c}' => out.push_str("\u{13bc}"),
            '\u{ab8d}' => out.push_str("\u{13bd}"),
            '\u{ab8e}' => out.push_str("\u{13be}"),
            '\u{ab8f}' => out.push_str("\u{13bf}"),
            '\u{ab90}' => out.push_str("\u{13c0}"),
            '\u{ab91}' => out.push_str("\u{13c1}"),
            '\u{ab92}' => out.push_str("\u{13c2}"),
            '\u{ab93}' => out.push_str("\u{13c3}"),
            '\u{ab94}' => out.push_str("\u{13c4}"),
            '\u{ab95}' => out.push_str("\u{13c5}"),
            '\u{ab96}' => out.push_str("\u{13c6}"),
            '\u{ab97}' => out.push_str("\u{13c7}"),
            '\u{ab98}' => out.push_str("\u{13c8}"),
            '\u{ab99}' => out.push_str("\u{13c9}"),
            '\u{ab9a}' => out.push_str("\u{13ca}"),
            '\u{ab9b}' => out.push_str("\u{13cb}"),
            '\u{ab9c}' => out.push_str("\u{13cc}"),
            '\u{ab9d}' => out.push_str("\u{13cd}"),
            '\u{ab9e}' => out.push_str("\u{13ce}"),
            '\u{ab9f}' => out.push_str("\u{13cf}"),
            '\u{aba0}' => out.push_str("\u{13d0}"),
            '\u{aba1}' => out.push_str("\u{13d1}"),
            '\u{aba2}' => out.push_str("\u{13d2}"),
            '\u{aba3}' => out.push_str("\u{13d3}"),
            '\u{aba4}' => out.push_str("\u{13d4}"),
            '\u{aba5}' => out.push_str("\u{13d5}"),
            '\u{aba6}' => out.push_str("\u{13d6}"),
            '\u{aba7}' => out.push_str("\u{13d7}"),
            '\u{aba8}' => out.push_str("\u{13d8}"),
            '\u{aba9}' => out.push_str("\u{13d9}"),
            '\u{abaa}' => out.push_str("\u{13da}"),
            '\u{abab}' => out.push_str("\u{13db}"),
            '\u{abac}' => out.push_str("\u{13dc}"),
            '\u{abad}' => out.push_str("\u{13dd}"),
            '\u{abae}' => out.push_str("\u{13de}"),
            '\u{abaf}' => out.push_str("\u{13df}"),
            '\u{abb0}' => out.push_str("\u{13e0}"),
            '\u{abb1}' => out.push_str("\u{13e1}"),
            '\u{abb2}' => out.push_str("\u{13e2}"),
            '\u{abb3}' => out.push_str("\u{13e3}"),
            '\u{abb4}' => out.push_str("\u{13e4}"),
            '\u{abb5}' => out.push_str("\u{13e5}"),
            '\u{abb6}' => out.push_str("\u{13e6}"),
            '\u{abb7}' => out.push_str("\u{13e7}"),
            '\u{abb8}' => out.push_str("\u{13e8}"),
            '\u{abb9}' => out.push_str("\u{13e9}"),
            '\u{abba}' => out.push_str("\u{13ea}"),
            '\u{abbb}' => out.push_str("\u{13eb}"),
            '\u{abbc}' => out.push_str("\u{13ec}"),
            '\u{abbd}' => out.push_str("\u{13ed}"),
            '\u{abbe}' => out.push_str("\u{13ee}"),
            '\u{abbf}' => out.push_str("\u{13ef}"),
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            '\u{fb05}' => out.push_str("st"),
            '\u{fb06}' => out.push_str("st"),
            '\u{fb13}' => out.push_str("\u{574}\u{576}"),
            '\u{fb14}' => out.push_str("\u{574}\u{565}"),
            '\u{fb15}' => out.push_str("\u{574}\u{56b}"),
            '\u{fb16}' => out.push_str("\u{57e}\u{576}"),
            '\u{fb17}' => out.push_str("\u{574}\u{56d}"),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}
