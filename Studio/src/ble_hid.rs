//! Bonded-host HID commands for RP2040 r0.21.0 / Modem v1.5.
//! This is peripheral HID, not a central GATT characteristic write.
use crate::{catalog::Model, layout::{self, Project}, Result, u16le};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ROUTE: u16 = 4;
pub const CAP: u32 = 0x0080_0000;
pub const SOURCE: &str = "picorem-ble-hid";
pub const ADDRESS_TYPES: [&str; 4] = ["Public", "Random", "Public identity", "Random identity"];

pub fn valid(b: &[u8]) -> bool {
    if !matches!(b.len(), 10 | 16) || b[0] > 3 || b[1..7].iter().all(|&v| v == 0) {
        return false;
    }
    let data = &b[8..];
    data.iter().any(|&v| v != 0) && match b[7] {
        0 => data.len() == 8 && data[1] == 0 && data[2..].iter().all(|&v| v <= 0x65),
        1 => data.len() == 2 && u16le(data, 0) <= 0x03ff,
        _ => false,
    }
}

fn hex(s: &str) -> Result<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if !s.is_ascii() || s.len() % 2 != 0 || s.len() > 16 {
        return Err("Invalid HID report or address hex".into());
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i+2], 16)
        .map_err(|_| "Invalid HID hex".to_owned())).collect()
}

pub fn address(peer: &str) -> Result<[u8; 6]> {
    let parts: Vec<_> = peer.trim().split(':').collect();
    if parts.len() != 6 || parts.iter().any(|p| p.len() != 2 || !p.bytes().all(|v| v.is_ascii_hexdigit())) {
        return Err("Enter the saved host identity as AA:BB:CC:DD:EE:FF".into());
    }
    let mut bytes: [u8; 6] = hex(&parts.join(""))?.try_into().map_err(|_| "Invalid HID address")?;
    if bytes == [0; 6] { return Err("Zero HID address is invalid".into()); }
    bytes.reverse();
    Ok(bytes)
}

fn peer_text(bytes: &[u8]) -> String {
    bytes.iter().rev().map(|v| format!("{v:02X}")).collect::<Vec<_>>().join(":")
}

pub fn encode(v: &Value) -> Result<Vec<u8>> {
    let ty = v["address_type"].as_u64().filter(|&v| v <= 3).ok_or("Invalid HID address type")?;
    let report = v["report_id"].as_u64().filter(|&v| v <= 1).ok_or("Invalid HID report selector")?;
    let mut b = vec![ty as u8];
    b.extend(address(v["peer"].as_str().ok_or("Missing HID host identity")?)?);
    b.push(report as u8);
    b.extend(hex(v["data_hex"].as_str().ok_or("Missing HID report")?)?);
    if !valid(&b) {
        return Err("HID requires a non-neutral 8-byte keyboard report (reserved byte zero, keys 00–65), or 2-byte little-endian consumer usage (001–3FF)".into());
    }
    Ok(b)
}

pub fn record(name: &str, id: &str, b: &[u8]) -> Result<Value> {
    if !valid(b) { return Err("Invalid bonded-host HID payload".into()); }
    Ok(json!({"id":id,"name":name,"kind":"hid","peer":peer_text(&b[1..7]),
        "address_type":b[0],"report_id":b[7],
        "data_hex":b[8..].iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join("")}))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub peer: String,
    pub address_type: u8,
    pub name: String,
}
impl Host {
    pub fn new(peer: &str, address_type: u8, name: &str) -> Result<Self> {
        if address_type > 3 { return Err("Invalid HID identity address type".into()); }
        Ok(Self { peer: peer_text(&address(peer)?), address_type, name: name.to_owned() })
    }
    // Identity/public and identity/random aliases refer to the same bond.
    // The actual wire address type is deliberately not normalized.
    pub fn key(&self) -> (u8, String) { (self.address_type & 1, self.peer.clone()) }
    pub fn path(&self) -> String { format!("BLE HID/{}/{}", self.address_type & 1, self.peer) }
}
pub fn hosts<'a>(projects: impl IntoIterator<Item = &'a Project>) -> Vec<Host> {
    let mut found = BTreeMap::new();
    for p in projects {
        if let Ok(i) = layout::base_info(&p.base) {
            for (n, &off) in i.offsets.iter().enumerate() {
                if i.routes[n] != ROUTE { continue; }
                let b = &p.base[off+28..off+28+u16le(&p.base, off+24) as usize];
                if valid(b) {
                    let h = Host { peer: peer_text(&b[1..7]), address_type: b[0], name: p.name.clone() };
                    found.entry(h.key()).or_insert(h);
                }
            }
        }
    }
    found.into_values().collect()
}

/// Generic HID usages; no host-specific compatibility claim or default power command.
pub const PRESETS: &[(&str, u8, u16)] = &[
    ("Up",0,0x52),("Down",0,0x51),("Left",0,0x50),("Right",0,0x4f),
    ("OK",0,0x28),("Back",0,0x29),("Home",1,0x223),("Play/Pause",1,0xcd),
    ("Mute",1,0xe2),("Volume Up",1,0xe9),("Volume Down",1,0xea),
    ("Channel Up",1,0x9c),("Channel Down",1,0x9d),("Previous",1,0xb6),("Next",1,0xb5),
    ("Stop",1,0xb7),("Rewind",1,0xb4),("Fast Forward",1,0xb3),
    ("1",0,0x1e),("2",0,0x1f),("3",0,0x20),("4",0,0x21),("5",0,0x22),
    ("6",0,0x23),("7",0,0x24),("8",0,0x25),("9",0,0x26),("0",0,0x27),
];
pub fn preset(h: &Host, n: usize) -> Result<Value> {
    let &(name, selector, usage) = PRESETS.get(n).ok_or("Unknown HID mapping")?;
    let mut b = vec![h.address_type];
    b.extend(address(&h.peer)?);
    b.push(selector);
    if selector == 0 {
        b.extend([0,0,usage as u8,0,0,0,0,0]);
    } else {
        b.extend(usage.to_le_bytes());
    }
    record(name, &format!("hid-{selector}-{usage:04x}"), &b)
}
pub fn model(h: &Host, brand: &str, name: &str) -> Result<Model> {
    let brand = brand.trim();
    let name = name.trim();
    if brand.is_empty() || name.is_empty() || brand.chars().count() > 100 || name.chars().count() > 100 {
        return Err("Enter a manufacturer and model (1–100 characters each)".into());
    }
    let commands = (0..PRESETS.len()).map(|n| preset(h,n)).collect::<Result<Vec<_>>>()?;
    Ok(Model { brand: brand.into(), model: name.into(), category: "BLE HID".into(), source: SOURCE.into(),
        path: h.path(), commands, original: json!({"peer":h.peer,"address_type":h.address_type,
        "revision":"Generic HID keyboard / consumer control; host compatibility unverified"}) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_roundtrip_and_invalid_reports() {
        let h = Host::new("AA:BB:CC:DD:EE:FF", 3, "TV").unwrap();
        for n in 0..PRESETS.len() {
            let v = preset(&h,n).unwrap();
            let b = encode(&v).unwrap();
            assert_eq!(&b[..7], &[3,0xff,0xee,0xdd,0xcc,0xbb,0xaa]);
            assert_eq!(encode(&record("Recovered","test",&b).unwrap()).unwrap(),b);
        }
        let mut b = encode(&preset(&h,0).unwrap()).unwrap();
        b[9]=1; assert!(!valid(&b));
        b[9]=0; b[10]=0x66; assert!(!valid(&b));
        b[10]=0; assert!(!valid(&b));
        assert!(Host::new("00:00:00:00:00:00",0,"bad").is_err());
    }
    #[test]
    fn mixed_base_and_host_recovery() {
        let h=Host::new("AA:BB:CC:DD:EE:FF",2,"TV").unwrap();
        let b=encode(&preset(&h,0).unwrap()).unwrap();
        let records=vec![("UDP".to_owned(),1,vec![192,168,1,1,1,0,42]),("Up".to_owned(),ROUTE,b)];
        let mut p=Project::default();
        p.name="TV".into();
        p.base=layout::make_base("TV",&records).unwrap();
        assert_eq!(layout::base_info(&p.base).unwrap().routes,vec![1,4]);
        assert_eq!(hosts([&p]),vec![h]);
    }

    #[test]
    fn hybrid_profile_and_capability_gate() {
        let h = Host::new("AA:BB:CC:DD:EE:FF", 1, "TV").unwrap();
        let mut m = model(&h, "Apple", "Apple TV").unwrap();
        m.commands.push(json!({"id":"ir-power","name":"Power","kind":"parameters",
            "protocol":"nec1","parameters":{"device":1,"function":2}}));
        let chosen = vec![true; m.commands.len()];
        let plan = crate::hybrid_layout::device(&m, "Apple TV", &chosen,
            crate::hybrid_layout::Navigation::Gesture).unwrap();
        let p = plan.project;
        assert!(p.pages.iter().flat_map(|p| &p.widgets).any(|w| w.kind == 10));
        let info = layout::base_info(&p.base).unwrap();
        assert_eq!(info.routes[p.base[43] as usize], 0); // physical power remains IR
        assert_eq!(info.routes[p.base[47] as usize], ROUTE); // physical volume is HID
        let bytes = p.compile().unwrap();
        assert_eq!(Project::decode(&bytes).unwrap().base, p.base);
        assert!(crate::device::check_hid_support(&bytes, 0).is_err());
        assert!(crate::device::check_hid_support(&bytes, CAP).is_ok());
        let n = info.routes.iter().position(|&r| r == ROUTE).unwrap();
        let off = info.offsets[n];
        let payload = &p.base[off+28..off+28+u16le(&p.base, off+24) as usize];
        let command = crate::interop::recover_command("Up", "test", ROUTE, payload).unwrap();
        assert_eq!(crate::catalog::encode(&command).unwrap(), (ROUTE, payload.to_vec()));
        assert!(crate::command_manager::leaf_valid(ROUTE, payload));
        assert!(crate::interop::subset(&m, &[0]).is_err());
    }
}
