//! Native device snapshot: profiles, wallpapers, power and appearance.
//! No raw flash, credentials or automatic destructive restore.
use crate::{
    appearance, device,
    protocol::{Client, Power},
    Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub format: String,
    pub profiles: Vec<Vec<u8>>,
    #[serde(default)]
    pub entries: Vec<crate::protocol::Entry>,
    pub selected: Option<Vec<u8>>,
    pub walls: Vec<WallAsset>,
    pub theme: u8,
    pub boot: bool,
    pub active_wall: u8,
    pub power: [u32; 4],
    pub cpu_fixed: bool,
}
#[derive(Serialize, Deserialize)]
pub struct WallAsset {
    pub slot: u8,
    pub name: String,
    pub crc: u32,
    pub pixels: Vec<u8>,
}
pub fn capture(c: &mut Client) -> Result<Snapshot> {
    let entries = c.profiles()?;
    let mut profiles = vec![];
    let mut selected = None;
    for e in &entries {
        let b = c.read_profile(e)?;
        if e.active {
            selected = Some(e.identity.to_vec());
        }
        profiles.push(b);
    }
    let a = appearance::Appearance::decode(&c.request(38, &[])?)?;
    let dir = appearance::directory(c)?;
    let mut walls = vec![];
    for w in dir.iter().filter(|w| w.used) {
        walls.push(WallAsset {
            slot: w.slot,
            name: w.name.clone(),
            crc: w.crc,
            pixels: appearance::download(c, w)?,
        });
    }
    let power = device::PowerState::decode(&c.request(36, &[])?)?;
    let p = power.policy.clone();
    let runtime = device::Runtime::decode(&c.request(49, &[])?)?;
    if c.profiles()? != entries
        || appearance::directory(c)? != dir
        || appearance::Appearance::decode(&c.request(38, &[])?)? != a
        || device::PowerState::decode(&c.request(36, &[])?)?.policy != p
        || device::Runtime::decode(&c.request(49, &[])?)?.fixed != runtime.fixed
    {
        return Err("Remote changed during backup; retry inspection".into());
    }
    Ok(Snapshot {
        format: "PicoRem-device-native-1".into(),
        profiles,
        entries,
        selected,
        walls,
        theme: a.theme,
        boot: a.boot,
        active_wall: a.slot,
        power: [p.brightness as u32, p.dim, p.sleep, p.idle],
        cpu_fixed: runtime.fixed,
    })
}
pub fn restore(c: &mut Client, s: Snapshot) -> Result<String> {
    if s.format != "PicoRem-device-native-1"
        || s.profiles.len() > 24
        || s.walls.len() > 8
        || s.theme > 3
        || s.active_wall != 255 && s.active_wall > 7
        || s.power[0] > 100
    {
        return Err("Invalid native device backup".into());
    }
    validate_snapshot(&s)?;
    let p = Power {
        brightness: s.power[0] as u8,
        dim: s.power[1],
        sleep: s.power[2],
        idle: s.power[3],
    };
    p.encode()?;
    let mut ids = std::collections::HashSet::new();
    let mut profiles = vec![];
    for blob in &s.profiles {
        let meta = device::image_meta(blob)?;
        if meta.identity == [0; 16] || !ids.insert(meta.identity.to_vec()) {
            return Err("Duplicate backup identity".into());
        }
        profiles.push(blob.clone());
    }
    if s.selected.as_ref().is_some_and(|id| !ids.contains(id)) {
        return Err("Invalid selected identity".into());
    }
    let mut slots = std::collections::HashSet::new();
    for w in &s.walls {
        if w.slot >= 8
            || !slots.insert(w.slot)
            || w.pixels.len() != appearance::SIZE
            || crc32fast::hash(&w.pixels) != w.crc
        {
            return Err("Wallpaper CRC or slot invalid".into());
        }
    }
    let need = device::POWER | device::RUNTIME | 256 | 512 | device::SELECT_PROFILE;
    if c.info()?.caps & need != need {
        return Err("Remote lacks required restore capabilities; no changes made".into());
    }
    let initial_power = device::PowerState::decode(&c.request(36, &[])?)?;
    let _ = device::Runtime::decode(&c.request(49, &[])?)?;
    if !initial_power.persistent {
        return Err("Power policy storage not persistent; no changes made".into());
    }
    let directory = device::preflight(c, &profiles)?;
    let existing = &directory.entries;
    let walls = appearance::directory(c)?;
    let a = appearance::Appearance::decode(&c.request(38, &[])?)?;
    if a.flags & 1 == 0 || s.walls.iter().any(|w| walls[w.slot as usize].blocked) {
        return Err("Wallpaper or appearance storage unavailable".into());
    }
    let new = ids
        .iter()
        .filter(|id| {
            !existing
                .iter()
                .any(|e| e.identity.as_slice() == id.as_slice())
        })
        .count();
    if existing.len() + new > directory.capacity as usize {
        return Err("Not enough profile slots".into());
    }
    if s.active_wall != 255
        && !slots.contains(&s.active_wall)
        && !walls[s.active_wall as usize].used
    {
        return Err("Active wallpaper not available".into());
    }
    // Validate all images and signal records before any persistent operation. Only PDP4 has a firmware dry-run.
    for b in &profiles {
        c.transfer(b, false)?;
    }
    if c.directory()? != directory {
        return Err("Profile directory changed during restore preflight".into());
    }
    for (idx, b) in profiles.iter().enumerate() {
        c.transfer(b, true).map_err(|e| {
            format!(
                "{idx}/{} profiles verified before restore failed: {e}",
                profiles.len()
            )
        })?;
    }
    for w in &s.walls {
        let cur = appearance::directory(c)?[w.slot as usize].clone();
        if !cur.used || cur.crc != w.crc || cur.name != w.name {
            appearance::upload(c, &cur, &w.name, &w.pixels)?;
        }
    }
    let a = appearance::Appearance::decode(&c.request(38, &[])?)?;
    a.apply(c, s.theme, s.boot, s.active_wall)?;
    device::apply_power(c, &p, Some(s.cpu_fixed))?;
    if let Some(id) = s.selected {
        let e = c
            .profiles()?
            .into_iter()
            .find(|e| e.identity.as_slice() == id.as_slice())
            .ok_or("Restored active profile not found")?;
        c.select(&e)?;
    }
    Ok(format!(
        "Restored and verified {} profiles and {} wallpapers. Unrelated installed assets retained.",
        profiles.len(),
        s.walls.len()
    ))
}

// Original Python RC2 device snapshot envelope. Keep exact PDP2/3 wire images
// and validate all CRC/metadata before opening any write transaction.
#[derive(Deserialize, Serialize)]
struct PythonEntry {
    slot: u8,
    kind: u8,
    count: u16,
    generation: u32,
    crc: u32,
    size: u32,
    identity: String,
    name: String,
}
#[derive(Deserialize, Serialize)]
struct PythonProfile {
    entry: PythonEntry,
    blob: String,
}
#[derive(Deserialize, Serialize)]
struct PythonWall {
    slot: u8,
    name: String,
    pixels: String,
    crc: u32,
}
#[derive(Deserialize, Serialize)]
struct PythonAppearance {
    theme: u8,
    boot: bool,
    slot: u8,
}
#[derive(Deserialize, Serialize)]
struct PythonPower {
    brightness: u8,
    dim_seconds: u32,
    sleep_seconds: u32,
    dormant_seconds: u32,
    cpu_fixed: bool,
}
#[derive(Deserialize, Serialize)]
struct PythonSnapshot {
    format: String,
    profiles: Vec<PythonProfile>,
    selected: Option<String>,
    wallpapers: Vec<PythonWall>,
    appearance: PythonAppearance,
    power: PythonPower,
}
fn id_hex(id: &[u8]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}
fn parse_id(s: &str) -> Result<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid profile identity hex".into());
    }
    let mut id = [0; 16];
    for (i, v) in id.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(id)
}
pub fn decode_snapshot(data: &[u8]) -> Result<Snapshot> {
    if data.len() > 32 * 1024 * 1024 {
        return Err("Backup exceeds maximum size".into());
    }
    let v: serde_json::Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let s = if v["format"] == "PicoRem-device-1" {
        if data.len() > 12 * 1024 * 1024 {
            return Err("Python backup exceeds 12 MiB limit".into());
        }
        let p: PythonSnapshot = serde_json::from_value(v).map_err(|e| e.to_string())?;
        if p.profiles.len() > 24 || p.wallpapers.len() > 8 {
            return Err("Backup capacity invalid".into());
        }
        let selected = p.selected.as_deref().map(parse_id).transpose()?;
        let mut profiles = Vec::new();
        let mut entries = Vec::new();
        for record in p.profiles {
            let e = record.entry;
            let identity = parse_id(&e.identity)?;
            let b = STANDARD.decode(record.blob).map_err(|e| e.to_string())?;
            let entry = crate::protocol::Entry {
                slot: e.slot,
                kind: e.kind,
                count: e.count,
                generation: e.generation,
                crc: e.crc,
                size: e.size,
                identity,
                name: e.name,
                active: selected == Some(identity),
            };
            device::verify_image(&entry, &b)?;
            profiles.push(b);
            entries.push(entry);
        }
        let mut walls = Vec::new();
        for w in p.wallpapers {
            walls.push(WallAsset {
                slot: w.slot,
                name: w.name,
                crc: w.crc,
                pixels: STANDARD.decode(w.pixels).map_err(|e| e.to_string())?,
            });
        }
        Snapshot {
            format: "PicoRem-device-native-1".into(),
            profiles,
            entries,
            selected: selected.map(|id| id.to_vec()),
            walls,
            theme: p.appearance.theme,
            boot: p.appearance.boot,
            active_wall: p.appearance.slot,
            power: [
                p.power.brightness as u32,
                p.power.dim_seconds,
                p.power.sleep_seconds,
                p.power.dormant_seconds,
            ],
            cpu_fixed: p.power.cpu_fixed,
        }
    } else {
        serde_json::from_value(v).map_err(|e| e.to_string())?
    };
    validate_snapshot(&s)?;
    Ok(s)
}
fn validate_snapshot(s: &Snapshot) -> Result<()> {
    if s.format != "PicoRem-device-native-1"
        || s.profiles.len() > 24
        || s.walls.len() > 8
        || s.theme > 3
        || (s.active_wall != 255 && s.active_wall >= 8)
        || s.power[0] > 100
    {
        return Err("Invalid device backup".into());
    }
    Power {
        brightness: s.power[0] as u8,
        dim: s.power[1],
        sleep: s.power[2],
        idle: s.power[3],
    }
    .encode()?;
    let mut ids = std::collections::HashSet::new();
    let mut slots = std::collections::HashSet::new();
    if !s.entries.is_empty() && s.entries.len() != s.profiles.len() {
        return Err("Backup metadata count mismatch".into());
    }
    for (n, b) in s.profiles.iter().enumerate() {
        let m = device::image_meta(b)?;
        if m.identity == [0; 16] || !ids.insert(m.identity.to_vec()) {
            return Err("Legacy PDP1 or duplicate identity; recover into Studio first".into());
        }
        if let Some(e) = s.entries.get(n) {
            if e.slot >= 24 || e.generation == 0 || !slots.insert(e.slot) {
                return Err("Invalid backup directory metadata".into());
            }
            device::verify_image(e, b)?;
        }
    }
    if s.selected.as_ref().is_some_and(|id| !ids.contains(id)) {
        return Err("Invalid selected identity".into());
    }
    slots.clear();
    for w in &s.walls {
        if w.slot >= 8
            || !slots.insert(w.slot)
            || w.name.is_empty()
            || w.name.len() > 31
            || !w.name.bytes().all(|b| (32..=126).contains(&b))
            || w.pixels.len() != appearance::SIZE
            || crc32fast::hash(&w.pixels) != w.crc
        {
            return Err("Wallpaper slot/name/CRC invalid".into());
        }
    }
    if s.active_wall != 255 && !slots.contains(&s.active_wall) {
        return Err("Backup active wallpaper is missing".into());
    }
    Ok(())
}
/// Python cannot parse PDP4; only export legacy envelopes if all profiles are
/// exact Python-compatible PDP2/3 and original directory metadata was captured.
pub fn encode_python(s: &Snapshot) -> Result<Vec<u8>> {
    validate_snapshot(s)?;
    if s.entries.len() != s.profiles.len()
        || s.profiles
            .iter()
            .any(|b| !(b.starts_with(b"PDP2") || b.starts_with(b"PDP3")))
    {
        return Err(
            "Python Studio cannot read PDP4 or missing directory metadata; use native backup"
                .into(),
        );
    }
    if s.profiles.iter().any(|b| crate::layout::base_info(b).is_ok_and(|i| i.routes.iter().any(|r| matches!(*r, crate::ble_hid::ROUTE | crate::mqtt::ROUTE)))) {
        return Err("Python Studio cannot read BLE HID or MQTT profiles; use native device backup".into());
    }
    let p = PythonSnapshot {
        format: "PicoRem-device-1".into(),
        profiles: s
            .entries
            .iter()
            .zip(&s.profiles)
            .map(|(e, b)| PythonProfile {
                entry: PythonEntry {
                    slot: e.slot,
                    kind: e.kind,
                    count: e.count,
                    generation: e.generation,
                    crc: e.crc,
                    size: e.size,
                    identity: id_hex(&e.identity),
                    name: e.name.clone(),
                },
                blob: STANDARD.encode(b),
            })
            .collect(),
        selected: s.selected.as_ref().map(|id| id_hex(id)),
        wallpapers: s
            .walls
            .iter()
            .map(|w| PythonWall {
                slot: w.slot,
                name: w.name.clone(),
                pixels: STANDARD.encode(&w.pixels),
                crc: w.crc,
            })
            .collect(),
        appearance: PythonAppearance {
            theme: s.theme,
            boot: s.boot,
            slot: s.active_wall,
        },
        power: PythonPower {
            brightness: s.power[0] as u8,
            dim_seconds: s.power[1],
            sleep_seconds: s.power[2],
            dormant_seconds: s.power[3],
            cpu_fixed: s.cpu_fixed,
        },
    };
    serde_json::to_vec(&p).map_err(|e| e.to_string())
}
