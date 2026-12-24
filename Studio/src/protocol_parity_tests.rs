//! Stateful PRM1 test double. No physical device or flash is touched.
//! Opcodes and response shapes are derived from RC2 r0.25 Python and r0.18.1 C.
use super::*;
use crate::{device, layout};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
};
#[derive(Default)]
struct Fake {
    log: Vec<u8>,
    images: Vec<(Entry, Vec<u8>)>,
    selected: Option<u8>,
    staged: Vec<u8>,
    token: u32,
    size: usize,
    crc: u32,
    validated: bool,
    capacity: u8,
    bad_chunk: bool,
    corrupt_read: bool,
    corrupt_slot: Option<u8>,
    drop_large_profile_read: bool,
    power: Power,
    fixed: bool,
    dirty: bool,
    generation: u32,
    appearance: [u8; 3],
    appearance_gen: u32,
    wall: Option<(String, Vec<u8>)>,
    wall_gen: u32,
    wall_name: String,
    bridge_open: bool,
    bridge_op: u8,
    bridge_seq: u8,
    bridge_reply: Vec<u8>,
    radio_wifi: u8,
    radio_ble: u8,
    radio_led: u8,
}
fn status(e: Option<&Entry>) -> Vec<u8> {
    let mut v = vec![0; 48];
    v[14] = 10;
    if let Some(e) = e {
        v[..4].copy_from_slice(&e.generation.to_le_bytes());
        v[4..8].copy_from_slice(&e.crc.to_le_bytes());
        v[8..12].copy_from_slice(&e.size.to_le_bytes());
        v[12..14].copy_from_slice(&e.count.to_le_bytes());
        v[14] = 11;
        let n = e.name.as_bytes();
        v[16..16 + n.len()].copy_from_slice(n);
    }
    v
}
fn info() -> Vec<u8> {
    let mut b = vec![];
    for x in [1, 1, 0, 0, 18, 1, 1, 1] {
        put16(&mut b, x);
    }
    for x in [0x7fffff, 16777216, 270336, 4096] {
        put32(&mut b, x);
    }
    b
}
fn partitions() -> Vec<u8> {
    let mut b = vec![1, 0, 5, 0];
    for (i, (policy, off, size)) in [
        (1, 0, 2097152),
        (2, 2097152, 4194304),
        (2, 6291456, 7340032),
        (3, 13631488, 2097152),
        (3, 15728640, 1048576),
    ]
    .into_iter()
    .enumerate()
    {
        b.extend([(i + 1) as u8, policy, 0, 0]);
        put32(&mut b, off);
        put32(&mut b, size);
    }
    b
}
impl Fake {
    fn current(&self) -> Option<&Entry> {
        self.images
            .iter()
            .find(|(e, _)| Some(e.slot) == self.selected)
            .map(|(e, _)| e)
    }
    fn entry(&self, bytes: &[u8]) -> Option<&(Entry, Vec<u8>)> {
        self.images.iter().find(|(e, _)| e.reference() == bytes)
    }
    fn commit(&mut self) -> Vec<u8> {
        assert_eq!(self.staged.len(), self.size);
        assert_eq!(crc32fast::hash(&self.staged), self.crc);
        let m = device::image_meta(&self.staged).unwrap();
        let old = self
            .images
            .iter()
            .position(|(e, _)| e.identity == m.identity);
        let (slot, gen) = old
            .map(|i| {
                let e = &self.images[i].0;
                (e.slot, e.generation + 1)
            })
            .unwrap_or_else(|| {
                (
                    (0..self.capacity)
                        .find(|slot| !self.images.iter().any(|(e, _)| e.slot == *slot))
                        .unwrap(),
                    1,
                )
            });
        let entry = Entry {
            slot,
            kind: m.kind,
            count: m.count,
            generation: gen,
            crc: self.crc,
            size: self.size as u32,
            identity: m.identity,
            name: m.name,
            active: self.selected == Some(slot),
        };
        if let Some(i) = old {
            self.images.remove(i);
        }
        self.images.push((entry.clone(), self.staged.clone()));
        self.images.sort_by_key(|(e, _)| e.slot);
        status(Some(&entry))
    }
    fn wall_dir(&self) -> Vec<u8> {
        let mut b = vec![8, self.wall.is_some() as u8, 1, 0];
        for i in 0..8 {
            b.extend([i, (i == 0 && self.wall.is_some()) as u8, 0, 0]);
            put32(&mut b, if i == 0 { self.wall_gen } else { 0 });
            if let Some((name, pixels)) = self.wall.as_ref().filter(|_| i == 0) {
                put32(&mut b, crc32fast::hash(pixels));
                layout::fixed(&mut b, name, 32);
            } else {
                put32(&mut b, 0);
                b.extend([0; 32]);
            }
        }
        b
    }
    fn appearance_bytes(&self) -> Vec<u8> {
        let mut b = self.appearance.to_vec();
        b.push(1);
        b.extend(self.appearance);
        b.push(0);
        put32(&mut b, self.appearance_gen);
        b
    }
    fn power_bytes(&self) -> Vec<u8> {
        let mut b = self.power.encode().unwrap();
        put32(&mut b, self.generation);
        b.extend([1 | (if self.dirty { 2 } else { 0 }), 0, 0, 0]);
        b
    }
    fn runtime(&self) -> Vec<u8> {
        let mut b = vec![self.fixed as u8, 1, 0, 0, 0, 0, 0, 0];
        put32(&mut b, 125000000);
        put32(&mut b, 125000000);
        b
    }
    fn radio(&self) -> Vec<u8> {
        let mut r = vec![
            0,
            32 | 64 | 128,
            1,
            self.radio_wifi,
            self.radio_ble,
            self.radio_led,
        ];
        put16(&mut r, 0);
        put16(&mut r, if self.radio_ble == 3 { 2 } else { 0 });
        put32(&mut r, 0);
        r
    }
    fn call(&mut self, op: u8, q: &[u8]) -> Vec<u8> {
        self.log.push(op);
        match op {
            1 => info(),
            2 => partitions(),
            12 => vec![0; 24],
            32 => vec![0, 8, 0x74, 0x0e, 50, 1, 1, 7],
            33 => status(self.current()),
            34 => {
                assert_eq!(q.len(), 1);
                let mut b = vec![
                    self.images.len() as u8,
                    self.capacity,
                    self.selected.unwrap_or(255),
                    255,
                ];
                if let Some((e, _)) = self.images.iter().find(|(e, _)| e.slot >= q[0]) {
                    b[3] = if e.slot + 1 < self.capacity {
                        e.slot + 1
                    } else {
                        255
                    };
                    b.extend([e.slot, e.kind]);
                    put16(&mut b, e.count);
                    put32(&mut b, e.generation);
                    put32(&mut b, e.crc);
                    put32(&mut b, e.size);
                    b.extend(e.identity);
                    layout::fixed(&mut b, &e.name, 32);
                }
                b
            }
            47 => {
                let e = self.entry(&q[..21]).unwrap();
                let off = u32le(q, 21) as usize;
                let n = u16le(q, 25) as usize;
                let mut b = e.1[off..off + n].to_vec();
                if self.corrupt_read || self.corrupt_slot == Some(q[0]) {
                    b[0] ^= 1;
                }
                b
            }
            48 => {
                self.selected = Some(self.entry(q).unwrap().0.slot);
                vec![]
            }
            35 => {
                let slot = self.entry(q).unwrap().0.slot;
                self.images.retain(|(e, _)| e.slot != slot);
                if self.selected == Some(slot) {
                    self.selected = None;
                }
                vec![]
            }
            66 => vec![
                4, 0, 1, 0, 0, 144, 0, 0, 8, 30, 33, 5, 8, 32, 128, 0, 16, 48, 0, 25,
            ],
            4 | 67 => {
                assert_eq!(q.len(), 16);
                if op == 67 {
                    assert_eq!(&q[..4], b"PDP4");
                } else {
                    assert!(matches!(&q[..4], b"PDP2" | b"PDP3"));
                }
                self.token = u32le(q, 4);
                self.size = u32le(q, 8) as usize;
                self.crc = u32le(q, 12);
                self.staged.clear();
                self.validated = false;
                vec![]
            }
            5 | 68 => {
                assert_eq!(u32le(q, 0), self.token);
                assert_eq!(u32le(q, 4) as usize, self.staged.len());
                self.staged.extend(&q[8..]);
                (if self.bad_chunk {
                    0
                } else {
                    self.staged.len() as u32
                })
                .to_le_bytes()
                .to_vec()
            }
            7 | 70 => {
                assert_eq!(u32le(q, 0), self.token);
                self.staged.clear();
                vec![]
            }
            69 => {
                assert_eq!(u32le(q, 0), self.token);
                let p = layout::Project::decode(&self.staged).unwrap();
                self.validated = true;
                let mut b = vec![];
                put32(&mut b, self.size as u32);
                put32(&mut b, self.crc);
                put16(&mut b, p.pages.iter().map(|p| p.widgets.len() as u16).sum());
                b.extend([p.pages.len() as u8, p.icons.len() as u8]);
                b
            }
            71 => {
                assert!(self.validated);
                assert_eq!(u32le(q, 0), self.token);
                assert_eq!(u32le(q, 4), self.crc);
                self.commit()
            }
            6 => {
                assert_eq!(u32le(q, 0), self.token);
                self.commit()
            }
            38 => self.appearance_bytes(),
            39 => {
                assert_eq!(q.len(), 8);
                assert_eq!(u32le(q, 4), self.appearance_gen);
                self.appearance.copy_from_slice(&q[..3]);
                self.appearance_gen += 1;
                self.appearance_bytes()
            }
            40 => self.wall_dir(),
            41 => {
                assert_eq!(q[0], 0);
                assert_eq!(u32le(q, 4), self.wall_gen);
                self.token = u32le(q, 8);
                self.crc = u32le(q, 12);
                self.wall_name = text(&q[16..]);
                self.staged.clear();
                vec![]
            }
            42 => {
                assert_eq!(u32le(q, 0), self.token);
                assert_eq!(u32le(q, 4) as usize, self.staged.len());
                self.staged.extend(&q[8..]);
                (self.staged.len() as u32).to_le_bytes().to_vec()
            }
            43 => {
                assert_eq!(u32le(q, 0), self.token);
                assert_eq!(crc32fast::hash(&self.staged), self.crc);
                assert_eq!(self.staged.len(), crate::appearance::SIZE);
                self.wall_gen += 1;
                self.wall = Some((self.wall_name.clone(), self.staged.clone()));
                self.wall_dir()
            }
            44 => {
                self.staged.clear();
                vec![]
            }
            45 => {
                assert_eq!(q[0], 0);
                assert_eq!(u32le(q, 4), self.wall_gen);
                self.wall_gen += 1;
                self.wall = None;
                self.wall_dir()
            }
            46 => {
                assert_eq!(q[0], 0);
                assert_eq!(u32le(q, 4), self.wall_gen);
                let bytes = &self.wall.as_ref().unwrap().1;
                assert_eq!(u32le(q, 8), crc32fast::hash(bytes));
                let off = u32le(q, 12) as usize;
                bytes[off..off + u16le(q, 2) as usize].to_vec()
            }
            36 => self.power_bytes(),
            49 => self.runtime(),
            50 => {
                assert_eq!(q.len(), 17);
                self.power = Power {
                    brightness: q[0],
                    dim: u32le(q, 4),
                    sleep: u32le(q, 8),
                    idle: u32le(q, 12),
                };
                self.fixed = q[16] != 0;
                self.generation += 1;
                self.runtime()
            }
            60 => {
                self.bridge_open = true;
                vec![]
            }
            62 => {
                assert!(self.bridge_open);
                let mut b = vec![
                    1,
                    1,
                    0,
                    0,
                    self.bridge_seq,
                    self.bridge_op,
                    self.bridge_reply.len() as u8,
                    0,
                ];
                b.extend(self.radio());
                b.extend([0; 6]);
                b.extend(&self.bridge_reply);
                b
            }
            61 => {
                assert!(self.bridge_open);
                self.bridge_op = q[0];
                self.bridge_seq = self.bridge_seq.wrapping_add(1);
                match q[0] {
                    5 => self.radio_ble = 3,
                    7 => self.radio_led = q[1],
                    9 => self.radio_ble = 0,
                    11 => self.radio_wifi = 8,
                    8 => self.radio_wifi = 0,
                    12 => {
                        assert_eq!(q.len(), 8);
                        self.radio_ble = 8;
                    }
                    13 => assert_eq!(self.radio_wifi, 8),
                    14 => {
                        assert_eq!(self.radio_ble, 8);
                        assert!(q.len() >= 4);
                    }
                    24 => {}
                    _ => panic!("Unexpected modem opcode {q:?}"),
                }
                let mut r = self.radio();
                if q[0] == 24 {
                    r.push(q[1]);
                    match q[1] {
                        1 => {
                            r.extend([1, 2]);
                            put32(&mut r, 1);
                            r.extend([1, 1, 1, 1]);
                            put16(&mut r, 256);
                            put16(&mut r, 1024);
                            put32(&mut r, 115200);
                        }
                        2 => r.extend([0; 36]),
                        _ => panic!("unknown extension"),
                    }
                }
                self.bridge_reply = r;
                vec![self.bridge_seq]
            }
            63 => {
                self.bridge_open = false;
                vec![]
            }
            64 => {
                let mut b = self.radio();
                b.extend([0; 26]);
                b
            }
            8 => vec![],
            _ => panic!("Unexpected opcode {op}"),
        }
    }
}
struct Wire {
    state: Arc<Mutex<Fake>>,
    rx: VecDeque<u8>,
}
impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        assert_eq!(crc32fast::hash(&b[..b.len() - 4]), u32le(b, b.len() - 4));
        let op = b[5];
        let id = u32le(b, 8);
        let n = u32le(b, 12) as usize;
        assert_eq!(n + 20, b.len());
        let mut state = self.state.lock().unwrap();
        let payload = state.call(op, &b[16..16 + n]);
        if op == 47 && state.drop_large_profile_read && n == 27 && u16le(b, 16 + 25) > 256 {
            state.drop_large_profile_read = false;
            return Ok(b.len());
        }
        drop(state);
        let mut p = vec![0, 0];
        p.extend(payload);
        let mut reply = frame(op, id, &p).unwrap();
        reply[6] = 1;
        let end = reply.len() - 4;
        let crc = crc32fast::hash(&reply[..end]);
        reply[end..].copy_from_slice(&crc.to_le_bytes());
        self.rx.extend(reply);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        panic!("No serial flush permitted")
    }
}
impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.rx.len().min(b.len()).min(43);
        if n == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        for v in &mut b[..n] {
            *v = self.rx.pop_front().unwrap();
        }
        Ok(n)
    }
}
fn client() -> (Client, Arc<Mutex<Fake>>) {
    let state = Arc::new(Mutex::new(Fake {
        capacity: 24,
        appearance: [0, 1, 255],
        ..Default::default()
    }));
    (
        Client {
            ep: Endpoint::Usb("test".into()),
            serial: Some(Box::new(Wire {
                state: state.clone(),
                rx: VecDeque::new(),
            })),
            id: 1,
            transport_details: "PRM1 test double".into(),
            usb_needs_verification: false,
        },
        state,
    )
}
fn profile() -> Vec<u8> {
    let ir=crate::ir::encode(&serde_json::json!({"kind":"parameters","protocol":"nec1","parameters":{"device":1,"function":2}})).unwrap();
    let mut b = layout::make_base("Test television", &[("Power".into(), 0, ir)]).unwrap();
    b[40] = 0;
    b
}
#[test]
fn inspect_empty_then_install_legacy_exact_select_delete() {
    let (mut c, s) = client();
    let d = device::inspect(&mut c).unwrap();
    assert!(d.directory.unwrap().entries.is_empty());
    assert_eq!(d.battery.unwrap().percent, Some(50));
    assert_eq!(d.info.version, "0.18.1");
    let b = profile();
    let (dir, review) = device::review(&mut c, &[b.clone()]).unwrap();
    assert_eq!(review[0].keys[0].change, "Added");
    device::install_reviewed(&mut c, &[b.clone()], &dir, true).unwrap();
    let e = c.profiles().unwrap().remove(0);
    assert!(e.active);
    assert_eq!(c.read_profile(&e).unwrap(), b);
    assert!(s.lock().unwrap().log.contains(&6));
    assert!(!s.lock().unwrap().log.contains(&71));
    c.delete(&e).unwrap();
    assert!(c.profiles().unwrap().is_empty());
}
#[test]
fn pdp4_validation_read_only_and_exact_install() {
    let (mut c, s) = client();
    let b = layout::Project::from_base(&profile())
        .unwrap()
        .compile()
        .unwrap();
    c.transfer(&b, false).unwrap();
    assert!(s.lock().unwrap().images.is_empty());
    assert!(!s.lock().unwrap().log.contains(&71));
    c.transfer(&b, true).unwrap();
    let e = c.profiles().unwrap().remove(0);
    assert_eq!(c.read_profile(&e).unwrap(), b);
    assert!(s.lock().unwrap().log.contains(&71));
    assert!(!s.lock().unwrap().log.contains(&6));
}
#[test]
fn capacity_and_stale_review_block_before_upload() {
    let (mut c, s) = client();
    let b = profile();
    let (d, _) = device::review(&mut c, &[b.clone()]).unwrap();
    s.lock().unwrap().capacity = 0;
    assert!(device::install_reviewed(&mut c, &[b], &d, false).is_err());
    assert!(!s
        .lock()
        .unwrap()
        .log
        .iter()
        .any(|op| [4, 67, 6, 71].contains(op)));
}
#[test]
fn chunk_failure_aborts_and_readback_crc_failure_is_reported() {
    let (mut c, s) = client();
    let b = profile();
    s.lock().unwrap().bad_chunk = true;
    assert!(c.transfer(&b, true).is_err());
    {
        let f = s.lock().unwrap();
        assert!(f.log.contains(&7));
        assert!(!f.log.contains(&6));
    }
    s.lock().unwrap().bad_chunk = false;
    s.lock().unwrap().corrupt_read = true;
    assert!(c.transfer(&b, true).is_err());
    assert_eq!(s.lock().unwrap().images.len(), 1);
}
#[test]
fn persistent_power_readback_including_dirty_flag() {
    let (mut c, s) = client();
    let p = Power {
        brightness: 77,
        dim: 15,
        sleep: 45,
        idle: 120,
    };
    let (v, r) = device::apply_power(&mut c, &p, Some(true)).unwrap();
    assert_eq!(v.policy, p);
    assert!(r.unwrap().fixed);
    s.lock().unwrap().dirty = true;
    assert!(device::apply_power(&mut c, &p, Some(false)).is_err());
}
#[test]
fn review_matches_signal_not_index_or_label_only() {
    let b = profile();
    let mut a = b.clone();
    let i = layout::base_info(&a).unwrap();
    let offset = i.offsets[0];
    // Substitute a different valid signal while keeping name and key index.
    let ir=crate::ir::encode(&serde_json::json!({"kind":"parameters","protocol":"nec1","parameters":{"device":1,"function":3}})).unwrap();
    let n = u16le(&a, offset + 24) as usize;
    assert_eq!(ir.len(), n);
    a[offset + 28..offset + 28 + n].copy_from_slice(&ir);
    assert_eq!(
        device::compare(&a, Some(&b)).unwrap().keys[0].change,
        "Changed"
    );
    assert_eq!(
        device::compare(&b, Some(&b)).unwrap().keys[0].change,
        "Unchanged"
    );
}
#[test]
fn python_backup_interoperability_and_crc_rejection() {
    let (mut c, _) = client();
    let b = profile();
    c.transfer(&b, true).unwrap();
    let e = c.profiles().unwrap().remove(0);
    let s = crate::backup::Snapshot {
        format: "PicoRem-device-native-1".into(),
        profiles: vec![b.clone()],
        entries: vec![e],
        selected: None,
        walls: vec![],
        theme: 0,
        boot: true,
        active_wall: 255,
        power: [60, 10, 30, 60],
        cpu_fixed: false,
    };
    let python = crate::backup::encode_python(&s).unwrap();
    let restored = crate::backup::decode_snapshot(&python).unwrap();
    assert_eq!(restored.profiles, vec![b]);
    let mut x: serde_json::Value = serde_json::from_slice(&python).unwrap();
    x["profiles"][0]["entry"]["crc"] = serde_json::json!(0);
    assert!(crate::backup::decode_snapshot(&serde_json::to_vec(&x).unwrap()).is_err());
}
#[test]
fn legacy_custom_tiles_and_pdp1_recovery() {
    let mut b = profile();
    let i = layout::base_info(&b).unwrap();
    b[i.ext + 21] = 1;
    b[i.ext + 23] = 1;
    b.extend([0, 0]);
    layout::fixed(&mut b, "My custom power tile", 48);
    let p = layout::Project::from_base(&b).unwrap();
    assert_eq!(p.pages[0].widgets[0].label, "My custom power tile");
    let mut v = b[..i.ext].to_vec();
    v[..6].copy_from_slice(b"PDP1\x01\0");
    let a = layout::recover_legacy(&v).unwrap();
    let b = layout::recover_legacy(&v).unwrap();
    assert_eq!(a.base, b.base);
    assert_eq!(device::image_meta(&v).unwrap().identity, [0; 16]);
    assert_eq!(a.base[40], 0);
}

#[test]
fn python_generated_backup_restore_capture_and_export() {
    let raw = include_bytes!("../tests/fixtures/python-device-backup.json");
    let backup = crate::backup::decode_snapshot(raw).unwrap();
    assert_eq!(&backup.profiles[0][..4], b"PDP2");
    assert_eq!(&backup.profiles[1][..4], b"PDP3");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(raw).unwrap(),
        serde_json::from_slice::<serde_json::Value>(
            &crate::backup::encode_python(&backup).unwrap()
        )
        .unwrap()
    );
    let expected = backup.profiles.clone();
    let (mut c, state) = client();
    // Existing unrelated profile must remain after the restore.
    c.transfer(&profile(), true).unwrap();
    crate::backup::restore(&mut c, backup).unwrap();
    let captured = crate::backup::capture(&mut c).unwrap();
    assert_eq!(captured.profiles.len(), 3);
    assert!(expected.iter().all(|b| captured.profiles.contains(b)));
    assert_eq!(captured.power, [70, 10, 30, 60]);
    assert!(captured.cpu_fixed);
    assert_eq!(captured.theme, 1);
    assert_eq!(state.lock().unwrap().selected, Some(1));
}

#[test]
fn wallpaper_roundtrip_and_appearance_readback() {
    let (mut c, _) = client();
    let pixels: Vec<u8> = (0..crate::appearance::SIZE)
        .map(|n| (n % 251) as u8)
        .collect();
    let blank = crate::appearance::directory(&mut c).unwrap().remove(0);
    let entry = crate::appearance::upload(&mut c, &blank, "Fixture wall", &pixels).unwrap();
    assert_eq!(crate::appearance::download(&mut c, &entry).unwrap(), pixels);
    let a = crate::appearance::Appearance::decode(&c.request(38, &[]).unwrap()).unwrap();
    let b = a.apply(&mut c, 2, false, 0).unwrap();
    assert_eq!(b.slot, 0);
    assert_eq!(b.theme, 2);
    b.apply(&mut c, 2, false, 255).unwrap();
    crate::appearance::delete(&mut c, &entry).unwrap();
    assert!(!crate::appearance::directory(&mut c).unwrap()[0].used);
}

#[test]
fn bridge_diagnostics_ble_and_udp_single_write_paths() {
    let (mut c, s) = client();
    assert!(crate::wireless::diagnostic(&mut c)
        .unwrap()
        .contains("Modem ABI 1.2"));
    assert!(crate::wireless::scan_ble(&mut c)
        .unwrap()
        .contains("2 discovery"));
    crate::wireless::led(&mut c, 3).unwrap();
    let ble = [0, 1, 2, 3, 4, 5, 6, 1, 0, 0x42];
    crate::wireless::send_route(&mut c, 2, &ble).unwrap();
    assert_eq!(s.lock().unwrap().radio_ble, 0);
    let udp = [192, 168, 1, 10, 0x39, 0x30, 1];
    crate::wireless::test_udp(&mut c, b"Test network", b"password", &udp).unwrap();
    let state = s.lock().unwrap();
    assert_eq!(state.radio_wifi, 0);
    assert!(!state.bridge_open);
}

#[test]
fn cdc_compatibility_requires_verified_info_before_other_requests() {
    let (mut c, s) = client();
    c.usb_needs_verification = true;
    assert!(c.request(6, &[]).is_err());
    assert!(c.request(1, &[1]).is_err());
    assert!(c.request(34, &[0]).is_err());
    assert!(s.lock().unwrap().log.is_empty());
    // Raw GET_INFO is insufficient: only info() validates the contract.
    assert!(c.request(1, &[]).is_ok());
    assert!(c.usb_needs_verification);
    assert!(c.request(34, &[0]).is_err());
    assert!(c.info().is_ok());
    assert!(!c.usb_needs_verification);
    assert!(c.transport_details().contains("GET_INFO verified"));
    assert!(c.profiles().unwrap().is_empty());
    assert_eq!(s.lock().unwrap().log, [1, 1, 34]);
}

/// Real PRM1 frames generated by unchanged r0.18.1 C prm_feed/pdp_read_chunk
/// and directory serializer. Every outgoing Rust request must match exactly.
struct FirmwareReplay {
    exchanges: VecDeque<(Vec<u8>, Vec<u8>)>,
    rx: VecDeque<u8>,
}
impl Write for FirmwareReplay {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let (expected, reply) = self.exchanges.pop_front().expect("unexpected request");
        assert_eq!(b, expected, "Rust request differs from firmware capture");
        assert!(self.rx.is_empty());
        self.rx.extend(reply);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        panic!("No USB flush")
    }
}
impl Read for FirmwareReplay {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.rx.len().min(b.len()).min(37);
        for dst in &mut b[..n] {
            *dst = self.rx.pop_front().unwrap();
        }
        Ok(n)
    }
}
#[test]
fn recover_python_devices_and_firmware_pdp4_over_exact_prm1_replay() {
    let bytes = include_bytes!("../tests/fixtures/firmware-recovery-replay.bin");
    let mut pos = 0;
    let mut pairs = VecDeque::new();
    while pos < bytes.len() {
        let req = u16le(bytes, pos) as usize;
        pos += 2;
        let q = bytes[pos..pos + req].to_vec();
        pos += req;
        let reply = u16le(bytes, pos) as usize;
        pos += 2;
        let r = bytes[pos..pos + reply].to_vec();
        pos += reply;
        pairs.push_back((q, r));
    }
    let mut c = Client {
        ep: Endpoint::Usb("firmware replay".into()),
        serial: Some(Box::new(FirmwareReplay {
            exchanges: pairs,
            rx: VecDeque::new(),
        })),
        transport_details: "r0.18.1 actual C replay".into(),
        usb_needs_verification: true,
        id: 1,
    };
    let r = crate::recovery::read(&mut c, None).unwrap();
    assert_eq!(r.directory.selected, Some(7));
    assert_eq!(
        r.records.iter().map(|r| r.entry.slot).collect::<Vec<_>>(),
        [0, 7, 23]
    );
    let backup = crate::backup::decode_snapshot(include_bytes!(
        "../tests/fixtures/python-device-backup.json"
    ))
    .unwrap();
    assert_eq!(r.records[0].raw.as_ref().unwrap(), &backup.profiles[0]);
    assert_eq!(r.records[1].raw.as_ref().unwrap(), &backup.profiles[1]);
    for row in &r.records {
        assert!(row.project.is_some(), "{:?}", row.error);
        assert_eq!(crc32fast::hash(row.raw.as_ref().unwrap()), row.entry.crc);
    }
    assert!(r.records[2].raw.as_ref().unwrap().starts_with(b"PDP4"));
    let mut ws = crate::workspace::Workspace::default();
    let result = crate::recovery::import_selected(&mut ws, &r, &[true, true, true], false).unwrap();
    assert_eq!(result.imported.len(), 3);
    assert_eq!(ws.contexts.iter().filter(|c| c.activity()).count(), 1);
    assert_eq!(ws.contexts.iter().filter(|c| !c.activity()).count(), 2);
    assert_eq!(ws.selected, result.first_id);
    // Save and reopen the native workspace. Preserve all command bytes,
    // physical mappings, activity and existing identity after import.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("studio-workspace.json");
    ws.save(&path).unwrap();
    let mut restored = crate::workspace::Workspace::load(&path).unwrap();
    assert_eq!(restored.contexts.len(), 3);
    for (context, row) in restored.contexts.iter().zip(&r.records) {
        assert_eq!(context.project, row.project.clone().unwrap());
    }
    let before = serde_json::to_vec(&restored).unwrap();
    let repeated =
        crate::recovery::import_selected(&mut restored, &r, &[true, true, true], false).unwrap();
    assert_eq!(repeated.skipped.len(), 3);
    assert_eq!(before, serde_json::to_vec(&restored).unwrap());
    let copies =
        crate::recovery::import_selected(&mut restored, &r, &[false, true, false], true).unwrap();
    assert_eq!(copies.imported.len(), 1);
    assert_eq!(restored.contexts.len(), 4);
    let original = &restored.contexts[1].project;
    let copy = &restored.contexts[3].project;
    let i = layout::base_info(&copy.base).unwrap();
    assert_eq!(original.base[..i.ext + 4], copy.base[..i.ext + 4]);
    assert_ne!(
        original.base[i.ext + 4..i.ext + 20],
        copy.base[i.ext + 4..i.ext + 20]
    );
    assert_eq!(original.base[i.ext + 20..], copy.base[i.ext + 20..]);
}

#[test]
fn recovery_retains_valid_records_and_crc_verified_uneditable_bytes() {
    let (mut c, state) = client();
    let b = profile();
    c.transfer(&b, true).unwrap();
    let mut b2 = layout::Project::from_base(&b).unwrap();
    b2.fork_identity().unwrap();
    let b2 = b2.base;
    c.transfer(&b2, true).unwrap();
    {
        let mut state = state.lock().unwrap();
        // Simulate a valid transport CRC on an editor-unknown package.
        let (entry, blob) = &mut state.images[1];
        blob[0..4].copy_from_slice(b"PDP9");
        entry.crc = crc32fast::hash(blob);
        state.log.clear();
    }
    let report = crate::recovery::read(&mut c, None).unwrap();
    assert_eq!(report.records.len(), 2);
    assert!(report.records[0].project.is_some());
    assert!(report.records[1].project.is_none());
    assert!(report.records[1].raw.is_some());
    assert!(report.records[1]
        .error
        .as_deref()
        .unwrap()
        .contains("CRC verified"));
    assert!(state
        .lock()
        .unwrap()
        .log
        .iter()
        .all(|x| [1, 34, 47].contains(x)));
    let mut ws = crate::workspace::Workspace::default();
    let r = crate::recovery::import_selected(&mut ws, &report, &[true, false], false).unwrap();
    assert_eq!(r.imported.len(), 1);
    assert_eq!(ws.contexts.len(), 1);
    assert!(crate::recovery::import_selected(&mut ws, &report, &[false, true], false).is_err());
}

#[test]
fn recovery_empty_directory_is_not_a_transport_failure() {
    let (mut c, state) = client();
    let r = crate::recovery::read(&mut c, None).unwrap();
    assert!(r.directory.entries.is_empty());
    assert!(r.records.is_empty());
    assert_eq!(state.lock().unwrap().log, [1, 34, 34]);
}

#[test]
fn corrupted_profile_does_not_prevent_recovery_of_other_profiles() {
    let (mut c, state) = client();
    c.transfer(&profile(), true).unwrap();
    let mut p = layout::Project::from_base(&profile()).unwrap();
    p.fork_identity().unwrap();
    c.transfer(&p.base, true).unwrap();
    state.lock().unwrap().corrupt_slot = Some(0);
    let report = crate::recovery::read(&mut c, None).unwrap();
    assert!(report.records[0].raw.is_none());
    assert!(report.records[0]
        .error
        .as_deref()
        .unwrap()
        .contains("CRC mismatch"));
    assert!(report.records[1].project.is_some());
}
#[test]
fn recovery_reduces_read_chunk_after_usb_timeout() {
    let (mut c, state) = client();
    let image = include_bytes!("../tests/fixtures/firmware-pdp4-synthetic.bin");
    c.transfer(image, true).unwrap();
    state.lock().unwrap().drop_large_profile_read = true;
    let report = crate::recovery::read(&mut c, None).unwrap();
    assert_eq!(report.records[0].raw.as_deref(), Some(&image[..]));
    assert!(report.records[0].project.is_some());
    assert!(!state.lock().unwrap().drop_large_profile_read);
}
