//! Read/write operations shared by USB and LAN. Python RC2 r0.25 wire ABI.
use crate::{
    layout::{self, Project, KEYS},
    protocol::{Client, Entry, Info, Power},
    text, u16le, u32le, Result,
};
use serde::{Deserialize, Serialize};

pub const INSPECT: u32 = 1;
pub const BATTERY: u32 = 4;
pub const PROFILE: u32 = 8;
pub const PERSIST: u32 = 16;
pub const MULTI: u32 = 32;
pub const POWER: u32 = 64;
pub const READ_PROFILE: u32 = 4096;
pub const SELECT_PROFILE: u32 = 8192;
pub const RUNTIME: u32 = 32768;

#[derive(Clone, Debug, PartialEq)]
pub struct Directory {
    pub capacity: u8,
    pub selected: Option<u8>,
    pub entries: Vec<Entry>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileStatus {
    pub generation: u32,
    pub crc: u32,
    pub size: u32,
    pub count: u16,
    pub flags: u8,
    pub name: String,
}
impl ProfileStatus {
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() != 48
            || b[15] != 0
            || b[14] & !15 != 0
            || u16le(b, 12) > 128
            || u32le(b, 8) as usize > layout::MAX
            || (b[14] & 1 != 0) != (u16le(b, 12) != 0)
            || (u16le(b, 12) != 0
                && (u32le(b, 0) == 0 || u32le(b, 8) < 56 || b[16] == 0 || !b[16..].contains(&0)))
        {
            return Err("Invalid GET_PROFILE metadata".into());
        }
        Ok(Self {
            generation: u32le(b, 0),
            crc: u32le(b, 4),
            size: u32le(b, 8),
            count: u16le(b, 12),
            flags: b[14],
            name: text(&b[16..]),
        })
    }
    pub fn available(&self) -> bool {
        self.flags & 8 != 0
    }
    pub fn persistent(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn uploading(&self) -> bool {
        self.flags & 4 != 0
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct PowerState {
    pub policy: Power,
    pub generation: u32,
    pub persistent: bool,
    pub dirty: bool,
    pub stage: u8,
}
impl PowerState {
    pub fn stage_label(stage: u8) -> &'static str {
        match stage { 0 => "Active", 1 => "Dimmed", 2 => "Light sleep", 3 => "Deep sleep / idle", _ => "Unknown" }
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        let policy = Power::decode(b)?;
        Ok(Self {
            policy,
            generation: u32le(b, 16),
            persistent: b[20] & 1 != 0,
            dirty: b[20] & 2 != 0,
            stage: b[21],
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Runtime {
    pub fixed: bool,
    pub available: bool,
    pub stage: u8,
    pub bridge: bool,
    pub wifi: u8,
    pub ble: u8,
    pub saved_wifi: bool,
    pub route_busy: bool,
    pub current_hz: u32,
    pub boot_hz: u32,
}
impl Runtime {
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() != 16 || [0, 1, 3, 6, 7].iter().any(|i| b[*i] > 1) || b[2] > 3 {
            return Err("Invalid runtime policy".into());
        }
        Ok(Self {
            fixed: b[0] != 0,
            available: b[1] != 0,
            stage: b[2],
            bridge: b[3] != 0,
            wifi: b[4],
            ble: b[5],
            saved_wifi: b[6] != 0,
            route_busy: b[7] != 0,
            current_hz: u32le(b, 8),
            boot_hz: u32le(b, 12),
        })
    }
    pub fn summary(&self) -> String {
        format!(
            "CPU {} MHz / boot {} MHz · scaling {} · bridge {} · Wi-Fi {} · BLE {} · stage {}",
            self.current_hz / 1_000_000,
            self.boot_hz / 1_000_000,
            if self.available {
                "available"
            } else {
                "unavailable"
            },
            if self.bridge { "enabled" } else { "off" },
            self.wifi,
            self.ble,
            PowerState::stage_label(self.stage)
        )
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct BatteryState {
    pub raw: u16,
    pub mv: Option<u16>,
    pub percent: Option<u8>,
    pub fitted: bool,
    pub charger_valid: bool,
    pub usb: bool,
    pub charging: bool,
    pub standby: bool,
}
impl BatteryState {
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() != 8 || u16le(b, 0) > 4095 || (b[4] > 100 && b[4] != 255) {
            return Err("Invalid battery response".into());
        }
        Ok(Self {
            raw: u16le(b, 0),
            mv: (b[7] & 1 != 0).then(|| u16le(b, 2)),
            percent: (b[4] != 255).then_some(b[4]),
            fitted: b[7] & 2 != 0,
            charger_valid: b[7] & 4 != 0,
            usb: b[5] & 1 != 0,
            charging: b[5] & 2 != 0,
            standby: b[5] & 4 != 0,
        })
    }
    pub fn summary(&self) -> String {
        let mut s = self
            .percent
            .map(|v| format!("Battery {v}%"))
            .unwrap_or("Battery unknown".into());
        if let Some(v) = self.mv {
            s.push_str(&format!(" · {:.2} V", v as f32 / 1000.));
        }
        if self.charger_valid {
            s.push_str(if self.charging {
                " · Charging"
            } else if self.standby {
                " · Standby"
            } else if self.usb {
                " · USB power"
            } else {
                " · Battery power"
            });
        }
        s
    }
}

pub fn partition_report(b: &[u8], status: &[u8]) -> Result<String> {
    const TABLE: [(&str, u8, u32, u32); 5] = [
        ("APP", 1, 0, 2097152),
        ("ASSETS", 2, 2097152, 4194304),
        ("IRDB", 2, 6291456, 7340032),
        ("LEARNED", 3, 13631488, 2097152),
        ("CONFIG", 3, 15728640, 1048576),
    ];
    if b.len() != 64 || u16le(b, 0) != 1 || u16le(b, 2) != 5 || status.len() != 24 {
        return Err("Invalid partition/status response".into());
    }
    let mut report=format!("Uptime {} s · requests {} · CRC errors {} · format errors {} · timeouts {} · flags {:08X}\n",
        u32le(status,0)/1000,u32le(status,4),u32le(status,8),u32le(status,12),u32le(status,16),u32le(status,20));
    let mut seen = [false; 5];
    for x in b[4..].chunks_exact(12) {
        if !(1..=5).contains(&x[0]) {
            return Err("Invalid partition ID".into());
        }
        let i = x[0] as usize - 1;
        let (name, policy, offset, size) = TABLE[i];
        if seen[i] || x[1] != policy || u32le(x, 4) != offset || u32le(x, 8) != size {
            return Err("Partition layout differs from Python/firmware contract".into());
        }
        seen[i] = true;
        report.push_str(&format!(
            "{name:7}  0x{offset:08X}  {} KiB  policy {policy}  validity {}\n",
            size / 1024,
            u16le(x, 2)
        ));
    }
    Ok(report)
}
#[derive(Clone, Debug)]
pub struct Inspection {
    pub info: Info,
    pub directory: Option<Directory>,
    pub profile: Option<ProfileStatus>,
    pub battery: Option<BatteryState>,
    pub power: Option<PowerState>,
    pub runtime: Option<Runtime>,
    pub report: String,
}
pub fn inspect(c: &mut Client) -> Result<Inspection> {
    let info = c.info()?;
    if info.caps & INSPECT == 0 {
        return Err("Device lacks inspection capability".into());
    }
    let report = partition_report(&c.request(2, &[])?, &c.request(12, &[])?)?;
    let battery = if info.caps & BATTERY != 0 {
        Some(BatteryState::decode(&c.request(32, &[])?)?)
    } else {
        None
    };
    let profile = if info.caps & PROFILE != 0 {
        Some(ProfileStatus::decode(&c.request(33, &[])?)?)
    } else {
        None
    };
    let directory = if info.caps & MULTI != 0 {
        Some(c.directory()?)
    } else {
        None
    };
    let power = if info.caps & POWER != 0 {
        Some(PowerState::decode(&c.request(36, &[])?)?)
    } else {
        None
    };
    let runtime = if info.caps & RUNTIME != 0 {
        Some(Runtime::decode(&c.request(49, &[])?)?)
    } else {
        None
    };
    Ok(Inspection {
        info,
        directory,
        profile,
        battery,
        power,
        runtime,
        report: format!("{}\n{report}", c.transport_details()),
    })
}
pub fn apply_power(
    c: &mut Client,
    policy: &Power,
    fixed: Option<bool>,
) -> Result<(PowerState, Option<Runtime>)> {
    let info = c.info()?;
    if info.caps & POWER == 0 {
        return Err("Power policy not supported".into());
    }
    let mut payload = policy.encode()?;
    let expected = if info.caps & RUNTIME != 0 {
        let fixed = match fixed {
            Some(v) => v,
            None => Runtime::decode(&c.request(49, &[])?)?.fixed,
        };
        payload.push(fixed as u8);
        let r = Runtime::decode(&c.request(50, &payload)?)?;
        if r.fixed != fixed {
            return Err("CPU policy acknowledgement differs".into());
        }
        Some(fixed)
    } else {
        if fixed == Some(true) {
            return Err("CPU policy unsupported".into());
        }
        let applied = PowerState::decode(&c.request(37, &payload)?)?;
        let saved = PowerState::decode(&c.request(36, &[])?)?;
        if applied.generation != saved.generation
            || saved.policy != *policy
            || saved.dirty
            || !saved.persistent
        {
            return Err("Power policy was not persistently verified".into());
        }
        return Ok((saved, None));
    };
    let saved = PowerState::decode(&c.request(36, &[])?)?;
    let runtime = Runtime::decode(&c.request(49, &[])?)?;
    if saved.policy != *policy
        || saved.dirty
        || !saved.persistent
        || Some(runtime.fixed) != expected
    {
        return Err("Power/CPU persistence or readback differs".into());
    }
    Ok((saved, Some(runtime)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageMeta {
    pub identity: [u8; 16],
    pub name: String,
    pub kind: u8,
    pub count: u16,
}
/// Read a legacy or PDP4 profile without converting its installed image.
pub fn image_meta(blob: &[u8]) -> Result<ImageMeta> {
    let base = if blob.starts_with(b"PDP4") {
        Project::decode(blob)?.base
    } else if blob.starts_with(b"PDP1") {
        layout::recover_legacy(blob)?.base
    } else {
        blob.to_vec()
    };
    let i = layout::base_info(&base)?;
    profile_capabilities(&base, &i)?;
    let identity = if blob.starts_with(b"PDP1") {
        [0; 16]
    } else {
        base[i.ext + 4..i.ext + 20].try_into().unwrap()
    };
    Ok(ImageMeta {
        identity,
        name: text(&base[8..40]),
        kind: i.kind,
        count: i.names.len() as u16,
    })
}
pub fn verify_image(e: &Entry, blob: &[u8]) -> Result<()> {
    if blob.len() != e.size as usize || crc32fast::hash(blob) != e.crc {
        return Err("Readback length or CRC mismatch".into());
    }
    let m = image_meta(blob)?;
    if (m.identity, m.name.as_str(), m.kind, m.count)
        != (e.identity, e.name.as_str(), e.kind, e.count)
    {
        return Err("Readback metadata differs from directory".into());
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyChange {
    pub key: String,
    pub installed: Option<String>,
    pub proposed: Option<String>,
    pub change: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    pub name: String,
    pub identity: [u8; 16],
    pub status: String,
    pub keys: Vec<KeyChange>,
    pub details: crate::profile_review::Details,
}
pub(crate) type Signal = (String, u16, Vec<u8>);
pub(crate) fn signal(base: &[u8], i: &layout::BaseInfo, n: u8) -> Option<Signal> {
    if n == 255 {
        return None;
    }
    let n = n as usize;
    let pos = *i.offsets.get(n)?;
    let data = &base[pos + 28..pos + 28 + u16le(base, pos + 24) as usize];
    // Macro comparison uses resolved leaf commands rather than numeric indexes.
    let payload = if i.routes[n] == 3 {
        let mut out = Vec::new();
        for step in data.chunks_exact(3) {
            let (_, route, bytes) = signal(base, i, step[0])?;
            out.extend(route.to_le_bytes());
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(bytes);
            out.extend(&step[1..]);
        }
        out
    } else {
        data.to_vec()
    };
    Some((i.names[n].clone(), i.routes[n], payload))
}
fn base(blob: &[u8]) -> Result<Vec<u8>> {
    if blob.starts_with(b"PDP4") {
        Ok(Project::decode(blob)?.base)
    } else if blob.starts_with(b"PDP1") {
        Ok(layout::recover_legacy(blob)?.base)
    } else {
        layout::base_info(blob)?;
        Ok(blob.to_vec())
    }
}
pub fn compare(proposed: &[u8], installed: Option<&[u8]>) -> Result<Review> {
    let m = image_meta(proposed)?;
    let p = base(proposed)?;
    let pi = layout::base_info(&p)?;
    let old = installed.map(base).transpose()?;
    let oi = old.as_ref().map(|b| layout::base_info(b)).transpose()?;
    let mut keys = Vec::new();
    for (idx, key) in KEYS.iter().enumerate() {
        let a = old
            .as_ref()
            .zip(oi.as_ref())
            .and_then(|(b, i)| signal(b, i, b[40 + idx]));
        let b = signal(&p, &pi, p[40 + idx]);
        let change = if a == b {
            "Unchanged"
        } else if a.is_none() {
            "Added"
        } else if b.is_none() {
            "Cleared"
        } else {
            "Changed"
        };
        keys.push(KeyChange {
            key: key.to_string(),
            installed: a.map(|x| x.0),
            proposed: b.map(|x| x.0),
            change: change.into(),
        });
    }
    Ok(Review {
        name: m.name,
        identity: m.identity,
        status: match installed {
            None => "New profile",
            Some(b) if b == proposed => "Identical package",
            _ => "Update",
        }
        .into(),
        keys,
        details: crate::profile_review::compare(proposed, installed)?,
    })
}
/// Check the advertised HID extension independently of the working transport.
pub fn check_hid_support(blob: &[u8], caps: u32) -> Result<()> {
    let raw = base(blob)?;
    if layout::base_info(&raw)?.routes.contains(&crate::ble_hid::ROUTE)
        && caps & crate::ble_hid::CAP == 0
    {
        return Err("This profile requires BLE HID support (RP2040 r0.21.0 with Modem v1.5). No profile changes made.".into());
    }
    Ok(())
}
pub fn check_route_support(blob: &[u8], caps: u32) -> Result<()> {
    check_hid_support(blob, caps)?;
    let raw = base(blob)?;
    if layout::base_info(&raw)?.routes.contains(&crate::mqtt::ROUTE) && caps & crate::mqtt::CAP == 0 {
        return Err("This profile requires MQTT support (RP2040 r0.22.1 / Modem v1.7). No profile changes made.".into());
    }
    Ok(())
}
pub fn review(c: &mut Client, profiles: &[Vec<u8>]) -> Result<(Directory, Vec<Review>)> {
    let i = c.info()?;
    if i.caps & (MULTI | READ_PROFILE) != (MULTI | READ_PROFILE) {
        return Err("Profile review requires installed readback capability".into());
    }
    let d = c.directory()?;
    let mut result = Vec::new();
    for b in profiles {
        check_route_support(b, i.caps)?;
        let m = image_meta(b)?;
        if m.identity == [0; 16] {
            return Err("Legacy PDP1 has no persistent identity; recover into Studio first".into());
        }
        let matching: Vec<_> = d
            .entries
            .iter()
            .filter(|e| e.identity == m.identity)
            .collect();
        if matching.len() > 1 {
            return Err("Conflicting installed identities".into());
        }
        let old = matching.first().map(|e| c.read_profile(e)).transpose()?;
        result.push(compare(b, old.as_deref())?);
    }
    if c.directory()? != d {
        return Err("Installed profiles changed during review; refresh".into());
    }
    Ok((d, result))
}
pub fn preflight(c: &mut Client, profiles: &[Vec<u8>]) -> Result<Directory> {
    let info = c.info()?;
    if info.caps & (PERSIST | MULTI | READ_PROFILE) != (PERSIST | MULTI | READ_PROFILE) {
        return Err("Persistent profile storage/readback unavailable".into());
    }
    let status = ProfileStatus::decode(&c.request(33, &[])?)?;
    if !status.available() || !status.persistent() || status.uploading() {
        return Err("Profile storage unavailable or upload already active".into());
    }
    let d = c.directory()?;
    let mut ids = std::collections::HashSet::new();
    for b in profiles {
        let m = image_meta(b)?;
        if m.identity == [0; 16] || !ids.insert(m.identity) {
            return Err("Missing or duplicate profile identity in transfer set".into());
        }
        if b.starts_with(b"PDP4") && info.caps & crate::protocol::INSTALL == 0 {
            return Err("PDP4 installation unsupported".into());
        }
        let raw = base(b)?;
        let i = layout::base_info(&raw)?;
        let need = profile_capabilities(&raw, &i)?;
        if info.caps & need != need {
            return Err(format!(
                "{} requires unsupported command/profile capabilities 0x{:08X}",
                m.name,
                need & !info.caps
            ));
        }
    }
    let needed = ids
        .iter()
        .filter(|id| !d.entries.iter().any(|e| &e.identity == *id))
        .count();
    if needed + d.entries.len() > d.capacity as usize {
        return Err("Insufficient free profile slots; no changes made".into());
    }
    Ok(d)
}

/// Verify the reviewed remote directory again before writing. All packages
/// are validated first, capacity is checked, each commit is fully read back.
pub fn install_reviewed(
    c: &mut Client,
    profiles: &[Vec<u8>],
    expected: &Directory,
    activate: bool,
) -> Result<String> {
    if profiles.is_empty() || (activate && profiles.len() != 1) {
        return Err("Select a single profile to make active".into());
    }
    if &preflight(c, profiles)? != expected {
        return Err("Remote directory changed since review; review again".into());
    }
    for b in profiles {
        c.transfer(b, false)
            .map_err(|e| format!("Validation failed; nothing installed: {e}"))?;
    }
    if &c.directory()? != expected {
        return Err("Remote directory changed during validation; review again".into());
    }
    let mut installed = 0;
    for b in profiles {
        c.transfer(b, true).map_err(|e| {
            format!(
                "{installed}/{} profiles verified before failure: {e}",
                profiles.len()
            )
        })?;
        installed += 1;
    }
    if activate {
        let m = image_meta(&profiles[0])?;
        let d = c.directory()?;
        let e = d
            .entries
            .iter()
            .find(|e| e.identity == m.identity)
            .ok_or("Installed profile is missing")?;
        c.select(e)?;
    }
    Ok(format!(
        "{installed} profile(s) installed and byte-for-byte verified{}",
        if activate {
            "; selected profile active"
        } else {
            ""
        }
    ))
}

fn profile_capabilities(base: &[u8], i: &layout::BaseInfo) -> Result<u32> {
    let mut caps = if base.starts_with(b"PDP3") { 16384 } else { 0 };
    for (n, pos) in i.offsets.iter().copied().enumerate() {
        let b = &base[pos + 28..pos + 28 + u16le(base, pos + 24) as usize];
        match i.routes[n] {
            0 => caps |= crate::ir::wire_capabilities(b)?,
            1 => {
                if b.len() < 7
                    || b.len() > 128
                    || b[0] == 0
                    || b[0] == 127
                    || b[0] >= 224
                    || u16le(b, 4) == 0
                {
                    return Err("Invalid UDP profile route".into());
                }
            }
            2 => {
                if b.len() < 10
                    || b.len() > 29
                    || b[0] > 3
                    || b[1..7].iter().all(|v| *v == 0)
                    || u16le(b, 7) == 0
                {
                    return Err("Invalid BLE profile route".into());
                }
            }
            3 => caps |= 262144,
            crate::mqtt::ROUTE => {
                if !crate::mqtt::valid(b) { return Err("Invalid MQTT publish route".into()); }
                caps |= crate::mqtt::CAP;
            }
            crate::ble_hid::ROUTE => {
                if !crate::ble_hid::valid(b) { return Err("Invalid bonded-host HID route".into()); }
                caps |= crate::ble_hid::CAP;
            }
            _ => return Err("Unsupported command route".into()),
        }
    }
    Ok(caps)
}
pub fn transmit_ir(c: &mut Client, b: &[u8]) -> Result<String> {
    let needed = crate::ir::wire_capabilities(b)? | 2;
    if c.info()?.caps & needed != needed {
        return Err("Remote lacks required IR transmit/repeat/extended capability".into());
    }
    if !c.request(8, b)?.is_empty() {
        return Err("Unexpected transmit acknowledgement".into());
    }
    Ok("IR command transmitted once; verify equipment response".into())
}
