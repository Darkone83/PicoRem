use crate::{
    device::{Directory, ProfileStatus},
    err,
    layout::{base_info, MAX},
    put16, put32, text, u16le, u32le, Result,
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};
pub const VALIDATE: u32 = 0x200000;
pub const INSTALL: u32 = 0x400000;
#[derive(Clone)]
pub enum Endpoint {
    Usb(String),
    Wifi { ip: String, key: String },
}
pub fn frame(op: u8, id: u32, payload: &[u8]) -> Result<Vec<u8>> {
    if id == 0 || payload.len() > 4096 {
        return err("Invalid request ID or payload size");
    }
    let mut b = b"PRM1\x01".to_vec();
    b.push(op);
    put16(&mut b, 0);
    put32(&mut b, id);
    put32(&mut b, payload.len() as u32);
    b.extend(payload);
    let crc = crc32fast::hash(&b);
    put32(&mut b, crc);
    Ok(b)
}
pub fn response(b: &[u8], op: u8, id: u32) -> Result<Vec<u8>> {
    if b.len() < 22
        || b.len() > 4116
        || &b[..5] != b"PRM1\x01"
        || b[5] != op
        || u16le(b, 6) != 1
        || u32le(b, 8) != id
        || u32le(b, 12) as usize != b.len() - 20
        || crc32fast::hash(&b[..b.len() - 4]) != u32le(b, b.len() - 4)
    {
        return err("PRM1 response integrity or identity mismatch");
    }
    let s = u16le(b, 16);
    if s != 0 {
        return Err(format!(
            "Remote status {s}: {}",
            match s {
                1 => "bad frame",
                2 => "unsupported",
                3 => "bad argument",
                4 => "out of bounds",
                5 => "busy",
                6 => "bad CRC",
                7 => "flash error",
                8 => "bad state",
                9 => "no space",
                10 => "bad version",
                11 => "timeout",
                _ => "unknown",
            }
        ));
    }
    Ok(b[18..b.len() - 4].to_vec())
}
/// Streaming PRM1 parser: reject corrupted frames, ignore unrelated replies,
/// retain partial magic/header/payload across serial reads.
#[derive(Default)]
pub struct FrameReader {
    buf: Vec<u8>,
}
impl FrameReader {
    pub fn push(&mut self, b: &[u8]) {
        self.buf.extend(b);
    }
    pub fn take(&mut self, op: u8, id: u32) -> Option<Vec<u8>> {
        loop {
            let Some(pos) = self.buf.windows(4).position(|w| w == b"PRM1") else {
                let keep = self.buf.len().min(3);
                self.buf.drain(..self.buf.len() - keep);
                return None;
            };
            self.buf.drain(..pos);
            if self.buf.len() < 16 {
                return None;
            }
            let n = u32le(&self.buf, 12) as usize;
            if self.buf[4] != 1 || !(2..=4096).contains(&n) {
                self.buf.drain(..1);
                continue;
            }
            let end = n + 20;
            if self.buf.len() < end {
                return None;
            }
            if crc32fast::hash(&self.buf[..end - 4]) != u32le(&self.buf, end - 4) {
                self.buf.drain(..1);
                continue;
            }
            let raw: Vec<_> = self.buf.drain(..end).collect();
            if raw[5] == op && u32le(&raw, 8) == id && u16le(&raw, 6) == 1 {
                return Some(raw);
            }
        }
    }
}
pub fn local_ip(s: &str) -> Result<Ipv4Addr> {
    let ip: Ipv4Addr = s
        .trim()
        .parse()
        .map_err(|_| "Enter the IPv4 address shown on PicoRem")?;
    if !(ip.is_private() || ip.is_link_local()) {
        return err("A private local IPv4 address is required");
    }
    Ok(ip)
}
trait UsbIo: Read + Write + Send {}
impl<T: Read + Write + Send> UsbIo for T {}
pub struct Client {
    ep: Endpoint,
    serial: Option<Box<dyn UsbIo>>,
    transport_details: String,
    usb_needs_verification: bool,
    id: u32,
}
fn ioerr(e: std::io::Error) -> String {
    format!("Transport failed: {e}. Inspect before retrying a write.")
}
impl Client {
    pub fn open(ep: Endpoint) -> Result<Self> {
        let mut transport_details = "Wi-Fi PRM1".to_string();
        #[cfg(windows)]
        let mut usb_needs_verification = false;
        #[cfg(not(windows))]
        let usb_needs_verification = false;
        let serial: Option<Box<dyn UsbIo>> = match &ep {
            Endpoint::Usb(port) => {
                if port.is_empty() {
                    return err("Select a USB port");
                }
                #[cfg(windows)]
                {
                    let (p, details, verify) = crate::win_usb::WinUsb::open(port)?;
                    usb_needs_verification = verify;
                    transport_details = details;
                    Some(Box::new(p))
                }
                #[cfg(not(windows))]
                {
                    let p = serialport::new(port, 115200)
                        .timeout(Duration::from_millis(50))
                        .dtr_on_open(true)
                        .open()
                        .map_err(|e| format!("USB open {port}: {e}"))?;
                    let _ = p.clear(serialport::ClearBuffer::Input);
                    transport_details = format!("{port}: serialport / 115200 8N1");
                    Some(Box::new(p))
                }
            }
            Endpoint::Wifi { ip, key } => {
                local_ip(ip)?;
                if key.len() != 8
                    || !key.bytes().all(|b| b.is_ascii_hexdigit())
                    || key == "00000000"
                {
                    return err("Enter the current eight-digit Studio code");
                }
                None
            }
        };
        let id =
            u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()).max(1);
        Ok(Self {
            ep,
            serial,
            id,
            transport_details,
            usb_needs_verification,
        })
    }
    pub fn is_usb(&self) -> bool {
        matches!(self.ep, Endpoint::Usb(_))
    }
    pub fn transport_details(&self) -> &str {
        &self.transport_details
    }
    pub fn request(&mut self, op: u8, payload: &[u8]) -> Result<Vec<u8>> {
        // A Windows serial open proves only that a handle exists.
        // Only an empty read-only GET_INFO may be sent until info() validates
        // a real PRM1 response and the PicoRem memory/protocol contract.
        if self.usb_needs_verification && (op != 1 || !payload.is_empty()) {
            return err("USB session is unverified; Inspect before any other request");
        }
        let id = self.id;
        self.id = self.id.wrapping_add(1).max(1);
        let b = frame(op, id, payload)?;
        let raw = if let Some(p) = self.serial.as_mut() {
            // One write per frame, just as in the Python backend. Never
            // replay bytes after an uncertain completion.
            let sent = p.write(&b).map_err(|e| {
                format!(
                    "USB write opcode {op}: {e}; inspect before retrying. [{}]",
                    self.transport_details
                )
            })?;
            if sent != b.len() {
                return Err(format!(
                    "USB partial write (opcode {op}, {sent}/{} bytes); inspect before retrying",
                    b.len()
                ));
            }
            let deadline = Instant::now()
                + Duration::from_secs(if op == 1 {
                    3
                } else if op == 47 {
                    4
                } else {
                    25
                });
            let mut parser = FrameReader::default();
            let mut chunk = [0; 256];
            let mut received = 0usize;
            let mut last_byte = Instant::now();
            loop {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "USB response timeout (opcode {op}, received {received} bytes). [{}]",
                        self.transport_details
                    ));
                }
                match p.read(&mut chunk) {
                    Ok(n) => {
                        if last_byte.elapsed() >= Duration::from_secs(1) {
                            parser = FrameReader::default();
                        }
                        if n > 0 {
                            last_byte = Instant::now();
                        }
                        received += n;
                        parser.push(&chunk[..n]);
                        if let Some(raw) = parser.take(op, id) {
                            break raw;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::TimedOut
                                | std::io::ErrorKind::Interrupted
                                | std::io::ErrorKind::WouldBlock
                        ) => {}
                    Err(e) => {
                        return Err(format!(
                            "USB read opcode {op}: {e}. [{}]",
                            self.transport_details
                        ))
                    }
                }
            }
        } else if let Endpoint::Wifi { ip, key } = &self.ep {
            http(ip, key, &b)?
        } else {
            return err("No connection");
        };
        response(&raw, op, id)
    }
    pub fn info(&mut self) -> Result<Info> {
        let b = self.request(1, &[])?;
        if b.len() != 32
            || u16le(&b, 0) != 1
            || u16le(&b, 12) != 1
            || u16le(&b, 14) != 1
            || !(2..=4096).contains(&u32le(&b, 28))
            || u32le(&b, 16) & 1 == 0
            || u32le(&b, 20) != 16777216
            || u32le(&b, 24) != 270336
        {
            return Err(format!(
                "Unexpected PicoRem memory/protocol contract [{}]",
                self.transport_details
            ));
        }
        if self.usb_needs_verification {
            self.usb_needs_verification = false;
            self.transport_details
                .push_str("; GET_INFO verified (read/write enabled)");
        }
        Ok(Info {
            version: format!("{}.{}.{}", u16le(&b, 6), u16le(&b, 8), u16le(&b, 10)),
            caps: u32le(&b, 16),
        })
    }
    pub fn profiles(&mut self) -> Result<Vec<Entry>> {
        Ok(self.directory()?.entries)
    }
    pub fn directory(&mut self) -> Result<Directory> {
        let mut out = vec![];
        let mut cursor = 0;
        let mut expected = None;
        for _ in 0..25 {
            let b = self.request(34, &[cursor])?;
            if !(b.len() == 4 || b.len() == 68)
                || b[1] > 24
                || b[0] > b[1]
                || (b[2] != 255 && b[2] >= b[1])
            {
                return err("Invalid directory page");
            }
            if let Some(e) = expected {
                if e != (b[0], b[1], b[2]) {
                    return err("Directory changed during read");
                }
            } else {
                expected = Some((b[0], b[1], b[2]))
            }
            if b.len() == 68 {
                let x = &b[4..];
                let mut identity = [0; 16];
                identity.copy_from_slice(&x[16..32]);
                let e = Entry {
                    slot: x[0],
                    kind: x[1],
                    count: u16le(x, 2),
                    generation: u32le(x, 4),
                    crc: u32le(x, 8),
                    size: u32le(x, 12),
                    identity,
                    name: text(&x[32..64]),
                    active: x[0] == b[2],
                };
                if e.slot < cursor
                    || e.slot >= b[1]
                    || e.kind > 1
                    || e.count == 0
                    || e.count > 128
                    || e.generation == 0
                    || e.name.is_empty()
                    || !x[32..64].contains(&0)
                    || e.size < 56
                    || out.iter().any(|v: &Entry| {
                        v.slot == e.slot || (e.identity != [0; 16] && v.identity == e.identity)
                    })
                    || e.size as usize > MAX
                {
                    return err("Invalid profile metadata");
                }
                out.push(e);
            }
            if b[3] == 255 {
                if out.len() != b[0] as usize {
                    return err("Directory count changed");
                }
                if b[2] != 255 && !out.iter().any(|e| e.slot == b[2]) {
                    return err("Selected profile missing from directory");
                }
                return Ok(Directory {
                    capacity: b[1],
                    selected: (b[2] != 255).then_some(b[2]),
                    entries: out,
                });
            }
            if b.len() != 68 || b[3] <= cursor || b[3] >= b[1] || b[3] != b[4] + 1 {
                return err("Invalid profile cursor");
            }
            cursor = b[3];
        }
        err("Directory did not terminate")
    }
    /// Read the committed bytes with identity/generation on every request
    /// and CRC over the complete image. Decoding is a separate operation.
    pub fn read_profile_raw(&mut self, e: &Entry) -> Result<Vec<u8>> {
        if !(56..=MAX).contains(&(e.size as usize)) {
            return err("Invalid installed profile size");
        }
        let mut b = Vec::with_capacity(e.size as usize);
        let mut chunk_limit = 1024;
        while b.len() < e.size as usize {
            let n = (e.size as usize - b.len()).min(chunk_limit);
            let mut p = e.reference();
            put32(&mut p, b.len() as u32);
            put16(&mut p, n as u16);
            let chunk = match self.request(47, &p) {
                Ok(chunk) => chunk,
                // The SDK CDC response may be truncated or stalled by a
                // Windows USB driver. Retrying a READ at the same offset
                // with a smaller size is safe; never retry a write.
                Err(e) if self.is_usb() && n > 256 && e.starts_with("USB response timeout") => {
                    chunk_limit = 256;
                    continue;
                }
                Err(error) => {
                    return Err(format!(
                        "PROFILE_READ {} (slot {}, offset {}, {} bytes): {error}",
                        e.name,
                        e.slot,
                        b.len(),
                        n
                    ))
                }
            };
            if chunk.len() != n {
                return Err(format!(
                    "PROFILE_READ {} (slot {}, offset {}): expected {n} bytes, got {}",
                    e.name,
                    e.slot,
                    b.len(),
                    chunk.len()
                ));
            }
            b.extend(chunk);
        }
        if crc32fast::hash(&b) != e.crc {
            return Err(format!(
                "{} (slot {}): installed profile CRC mismatch",
                e.name, e.slot
            ));
        }
        Ok(b)
    }
    /// Strict readback for write verification. Recovery may save CRC-verified
    /// bytes independently of whether the editor understands their contents.
    pub fn read_profile(&mut self, e: &Entry) -> Result<Vec<u8>> {
        let b = self.read_profile_raw(e)?;
        crate::device::verify_image(e, &b)
            .map_err(|err| format!("{} (slot {}): {err}", e.name, e.slot))?;
        Ok(b)
    }
    pub fn select(&mut self, e: &Entry) -> Result<()> {
        if self.info()?.caps & crate::device::SELECT_PROFILE == 0 {
            return err("Profile selection unsupported");
        }
        if !self.request(48, &e.reference())?.is_empty() {
            return err("Unexpected selection reply");
        }
        if !self.profiles()?.iter().any(|x| {
            x == &Entry {
                active: true,
                ..e.clone()
            }
        }) {
            return err("Selection not verified");
        }
        Ok(())
    }
    pub fn delete(&mut self, e: &Entry) -> Result<()> {
        if !self.request(35, &e.reference())?.is_empty() {
            return err("Unexpected deletion reply");
        }
        if self
            .profiles()?
            .iter()
            .any(|x| x.slot == e.slot || (e.identity != [0; 16] && x.identity == e.identity))
        {
            return err("Deletion not verified");
        }
        Ok(())
    }
    pub fn transfer(&mut self, b: &[u8], install: bool) -> Result<String> {
        if !b.starts_with(b"PDP4") {
            return self.transfer_legacy(b, install);
        }
        let p = crate::layout::Project::decode(b)?;
        let base = base_info(&p.base)?;
        let identity = &p.base[base.ext + 4..base.ext + 20];
        let info = self.info()?;
        if info.caps & VALIDATE == 0
            || (install
                && (info.caps & INSTALL == 0 || info.caps & 16 == 0 || info.caps & 4096 == 0))
        {
            return err("Firmware lacks the required PDP4 / persistent readback capability");
        }
        if install {
            crate::device::preflight(self, &[b.to_vec()])?;
        }
        let lim = self.request(66, &[])?;
        let expected = [
            4, 0, 1, 0, 0, 144, 0, 0, 8, 30, 33, 5, 8, 32, 128, 0, 16, 48, 0, 25,
        ];
        if lim != expected {
            return err("PDP4 limit contract differs from the Studio encoder");
        }
        let crc = crc32fast::hash(b);
        let token =
            u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()).max(1);
        let mut begin = b"PDP4".to_vec();
        put32(&mut begin, token);
        put32(&mut begin, b.len() as u32);
        put32(&mut begin, crc);
        if !self.request(67, &begin)?.is_empty() {
            return err("Invalid begin acknowledgement");
        }
        let result = (|| {
            for (idx, c) in b.chunks(1024).enumerate() {
                let mut data = token.to_le_bytes().to_vec();
                put32(&mut data, (idx * 1024) as u32);
                data.extend(c);
                let ack = self.request(68, &data)?;
                if ack.len() != 4 || u32le(&ack, 0) as usize != idx * 1024 + c.len() {
                    return err("Chunk acknowledgement mismatch");
                }
            }
            let r = self.request(69, &token.to_le_bytes())?;
            if r.len() != 12
                || u32le(&r, 0) as usize != b.len()
                || u32le(&r, 4) != crc
                || u16le(&r, 8) as usize != p.pages.iter().map(|p| p.widgets.len()).sum::<usize>()
                || r[10] as usize != p.pages.len()
                || r[11] as usize != p.icons.len()
            {
                return err("Validation summary mismatch");
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = self.request(70, &token.to_le_bytes());
            return Err(e);
        }
        if !install {
            return Ok(format!(
                "Firmware validated {} bytes · CRC {:08X}. No flash write.",
                b.len(),
                crc
            ));
        }
        let mut request = token.to_le_bytes().to_vec();
        put32(&mut request, crc);
        let commit = ProfileStatus::decode(&self.request(71, &request)?)?;
        self.verify_commit(b, &commit, identity)
    }
    fn verify_commit(
        &mut self,
        b: &[u8],
        commit: &ProfileStatus,
        identity: &[u8],
    ) -> Result<String> {
        let m = crate::device::image_meta(b)?;
        let crc = crc32fast::hash(b);
        if commit.flags & 3 != 3
            || commit.crc != crc
            || commit.size as usize != b.len()
            || commit.name != m.name
            || commit.count != m.count
        {
            return err("Commit metadata/persistence not verified; inspect remote");
        }
        let d = self.directory()?;
        let e = d
            .entries
            .iter()
            .find(|e| {
                e.identity.as_slice() == identity
                    && e.crc == crc
                    && e.size as usize == b.len()
                    && e.generation == commit.generation
                    && e.name == m.name
                    && e.kind == m.kind
                    && e.count == m.count
            })
            .ok_or("Committed profile not found")?;
        if self.read_profile(e)? != b {
            return err("Full readback differs from uploaded bytes");
        }
        if self.directory()? != d {
            return err("Directory changed during readback; inspect remote");
        }
        Ok(format!(
            "Installed and byte-for-byte verified: {} ({} bytes).",
            e.name,
            b.len()
        ))
    }
    // Preserve the exact Python package and use its original upload opcodes.
    // A legacy END_UPLOAD commits; never call it during validation-only.
    fn transfer_legacy(&mut self, b: &[u8], install: bool) -> Result<String> {
        if !(b.starts_with(b"PDP2") || b.starts_with(b"PDP3")) {
            return err("Only PDP2/3/4 persistent packages supported; recover PDP1 first");
        }
        let meta = crate::device::image_meta(b)?;
        if !install {
            // Firmware exposes no legacy validate-only endpoint. Never wrap
            // the package in PDP4: a valid near-capacity legacy image could
            // become oversized, and legacy END_UPLOAD is a real flash write.
            return Ok("Legacy package and signal records checked locally; firmware validates legacy at commit. No flash write.".into());
        }
        crate::device::preflight(self, &[b.to_vec()])?;
        let crc = crc32fast::hash(b);
        let token =
            u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()).max(1);
        let mut begin = b[..4].to_vec();
        put32(&mut begin, token);
        put32(&mut begin, b.len() as u32);
        put32(&mut begin, crc);
        if !self.request(4, &begin)?.is_empty() {
            return err("Unexpected legacy begin acknowledgement");
        }
        let result = (|| {
            for (idx, chunk) in b.chunks(1024).enumerate() {
                let mut q = token.to_le_bytes().to_vec();
                put32(&mut q, (idx * 1024) as u32);
                q.extend(chunk);
                if self.request(5, &q)? != ((idx * 1024 + chunk.len()) as u32).to_le_bytes() {
                    return err("Legacy chunk acknowledgement mismatch");
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = self.request(7, &token.to_le_bytes());
            return Err(e);
        }
        // Commit may have happened even if its response was lost. Do not
        // retry the mutating request or imply rollback.
        let commit = ProfileStatus::decode(&self.request(6, &token.to_le_bytes())?)?;
        self.verify_commit(b, &commit, &meta.identity)
    }
}
fn http(ip: &str, key: &str, b: &[u8]) -> Result<Vec<u8>> {
    let ip = local_ip(ip)?;
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((ip, 80)), Duration::from_secs(5))
        .map_err(ioerr)?;
    s.set_read_timeout(Some(Duration::from_secs(25)))
        .map_err(ioerr)?;
    s.set_write_timeout(Some(Duration::from_secs(25)))
        .map_err(ioerr)?;
    write!(s,"POST /api/prm HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nX-PicoRem-Key: {}\r\nContent-Length: {}\r\n\r\n",key.to_ascii_uppercase(),b.len()).map_err(ioerr)?;
    s.write_all(b).map_err(ioerr)?;
    let mut header = vec![];
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 8192 {
            return err("HTTP header too large");
        }
        let mut a = [0];
        s.read_exact(&mut a).map_err(ioerr)?;
        header.push(a[0]);
    }
    let h = std::str::from_utf8(&header).map_err(|_| "Malformed HTTP header")?;
    let mut lines = h.lines();
    if !lines
        .next()
        .is_some_and(|x| x.split_whitespace().nth(1) == Some("200"))
    {
        return err("PicoRem HTTP request rejected; check Studio code");
    }
    let mut len = None;
    let mut mime = false;
    for l in lines {
        if let Some((a, v)) = l.split_once(':') {
            if a.eq_ignore_ascii_case("content-length") {
                if len.is_some() {
                    return err("Duplicate content length");
                }
                len = Some(
                    v.trim()
                        .parse::<usize>()
                        .map_err(|_| "Invalid HTTP content length")?,
                )
            }
            if a.eq_ignore_ascii_case("content-type") {
                mime = v.trim().split(';').next() == Some("application/octet-stream")
            }
        }
    }
    let n = len.ok_or("Missing body length")?;
    if !mime || !(22..=4116).contains(&n) {
        return err("Invalid HTTP body type or length");
    }
    let mut data = vec![0; n];
    s.read_exact(&mut data).map_err(ioerr)?;
    Ok(data)
}
#[derive(Clone, Debug)]
pub struct Info {
    pub version: String,
    pub caps: u32,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub slot: u8,
    pub kind: u8,
    pub count: u16,
    pub generation: u32,
    pub crc: u32,
    pub size: u32,
    pub identity: [u8; 16],
    pub name: String,
    pub active: bool,
}
impl Entry {
    fn reference(&self) -> Vec<u8> {
        let mut b = vec![self.slot];
        put32(&mut b, self.generation);
        b.extend(self.identity);
        b
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Power {
    pub brightness: u8,
    pub dim: u32,
    pub sleep: u32,
    pub idle: u32,
}
impl Default for Power {
    fn default() -> Self {
        Self {
            brightness: 60,
            dim: 10,
            sleep: 30,
            idle: 60,
        }
    }
}
impl Power {
    pub fn encode(&self) -> Result<Vec<u8>> {
        if !(10..=100).contains(&self.brightness)
            || [self.dim, self.sleep, self.idle].iter().any(|x| *x > 86400)
            || [self.dim, self.sleep, self.idle]
                .into_iter()
                .filter(|x| *x != 0)
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w[0] > w[1])
        {
            return err("Invalid brightness or timeout ordering");
        }
        let mut b = vec![self.brightness, 0, 0, 0];
        for x in [self.dim, self.sleep, self.idle] {
            put32(&mut b, x)
        }
        Ok(b)
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() != 24
            || b[1..4] != [0, 0, 0]
            || b[20] & !3 != 0
            || b[21] > 3
            || b[22..24] != [0, 0]
        {
            return err("Invalid power response");
        }
        let p = Self {
            brightness: b[0],
            dim: u32le(b, 4),
            sleep: u32le(b, 8),
            idle: u32le(b, 12),
        };
        p.encode()?;
        Ok(p)
    }
}

/// Minimal side-by-side diagnostic. One fixed GET_INFO request, no profile
/// or settings traffic. The exact same Client and WinUsb as the desktop app.
pub fn probe_usb_handshake(port: &str) -> (bool, String) {
    use std::fmt::Write as _;
    const ID: u32 = 0x50524344;
    let mut report = format!(
        "PicoRem Studio r{} native handshake probe\nPort: {port}\nRequest ID: {ID:08x}\n",
        env!("CARGO_PKG_VERSION")
    );
    #[cfg(windows)]
    crate::win_usb::begin_trace();
    let result = (|| -> Result<Info> {
        let mut c = Client::open(Endpoint::Usb(port.to_owned()))?;
        let _ = writeln!(report, "Open: PASS — {}", c.transport_details());
        c.id = ID;
        c.info()
    })();
    let ok = match result {
        Ok(info) => {
            let _ = writeln!(
                report,
                "GET_INFO: PASS — firmware {}, capabilities 0x{:08X}",
                info.version, info.caps
            );
            true
        }
        Err(e) => {
            let _ = writeln!(report, "GET_INFO: FAIL — {e}");
            false
        }
    };
    #[cfg(windows)]
    {
        let _ = writeln!(report, "\nNative Win32 call trace:");
        for line in crate::win_usb::end_trace() {
            let _ = writeln!(report, "{line}");
        }
    }
    (ok, report)
}

// Read-only diagnostic: the same Client and serial configuration as My PicoRem.
// No profile installs, transmissions, settings or firmware changes.
pub fn probe_usb(port: &str) -> (bool, String) {
    use std::fmt::Write as _;
    let mut report = format!(
        "PicoRem Studio r{} USB probe\nPort: {port}\n",
        env!("CARGO_PKG_VERSION")
    );
    let mut client = match Client::open(Endpoint::Usb(port.to_owned())) {
        Ok(client) => client,
        Err(e) => {
            let _ = writeln!(report, "Open: FAIL — {e}");
            return (false, report);
        }
    };
    let _ = writeln!(report, "Open: PASS — {}", client.transport_details());
    let info = match client.info() {
        Ok(i) => {
            let _ = writeln!(
                report,
                "GET_INFO: PASS — firmware {}, capabilities 0x{:08X}",
                i.version, i.caps
            );
            i
        }
        Err(e) => {
            let _ = writeln!(report, "GET_INFO: FAIL — {e}");
            return (false, report);
        }
    };
    let mut ok = true;
    if info.caps & 1 != 0 {
        for (op, label, size) in [(2, "GET_PARTITIONS", 64), (12, "GET_STATUS", 24)] {
            match client.request(op, &[]) {
                Ok(b) if b.len() == size => {
                    let _ = writeln!(report, "{label}: PASS — {} bytes", b.len());
                }
                Ok(b) => {
                    ok = false;
                    let _ = writeln!(report, "{label}: FAIL — unexpected {} bytes", b.len());
                }
                Err(e) => {
                    ok = false;
                    let _ = writeln!(report, "{label}: FAIL — {e}");
                }
            }
            if !ok {
                return (false, report);
            }
        }
    }
    if info.caps & 32 != 0 {
        match client.profiles() {
            Ok(entries) => {
                let _ = writeln!(
                    report,
                    "GET_PROFILE_LIST: PASS — {} profiles",
                    entries.len()
                );
            }
            Err(e) => {
                let _ = writeln!(report, "GET_PROFILE_LIST: FAIL — {e}");
                return (false, report);
            }
        }
    }
    if info.caps & 4 != 0 {
        match client.request(32, &[]) {
            Ok(b) if b.len() == 8 => {
                let _ = writeln!(report, "GET_BATTERY: PASS — {} bytes", b.len());
            }
            Ok(b) => {
                ok = false;
                let _ = writeln!(report, "GET_BATTERY: FAIL — unexpected {} bytes", b.len());
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(report, "GET_BATTERY: FAIL — {e}");
            }
        }
    }
    if info.caps & (crate::device::MULTI | crate::device::READ_PROFILE)
        == (crate::device::MULTI | crate::device::READ_PROFILE)
    {
        match crate::recovery::read(&mut client, None) {
            Ok(recovery) => {
                let _ = writeln!(
                    report,
                    "RECOVERY: {} stored profiles",
                    recovery.records.len()
                );
                for row in recovery.records {
                    if let Some(e) = row.error {
                        ok = false;
                        let _ = writeln!(
                            report,
                            "Slot {} / {}: FAIL — {e}",
                            row.entry.slot, row.entry.name
                        );
                    } else {
                        let _ = writeln!(
                            report,
                            "Slot {} / {}: PASS — {} bytes CRC verified and editable",
                            row.entry.slot, row.entry.name, row.entry.size
                        );
                    }
                }
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(report, "RECOVERY: FAIL — {e}");
            }
        }
    }
    (ok, report)
}

#[cfg(test)]
mod usb_tests {
    use super::*;
    use std::{
        collections::VecDeque,
        io,
        sync::{Arc, Mutex},
    };

    struct TestUsb {
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        reply: VecDeque<u8>,
        mode: u8,
    }
    impl Read for TestUsb {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = b.len().min(3).min(self.reply.len());
            for v in &mut b[..n] {
                *v = self.reply.pop_front().unwrap();
            }
            Ok(n)
        }
    }
    impl Write for TestUsb {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.writes.lock().unwrap().push(b.to_vec());
            match self.mode {
                1 => Ok(b.len() - 1),
                2 => Err(io::Error::new(io::ErrorKind::TimedOut, "uncertain")),
                _ => Ok(b.len()),
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            panic!("USB must not flush");
        }
    }
    fn mock(mode: u8) -> (Client, Arc<Mutex<Vec<Vec<u8>>>>) {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let mut payload = vec![0, 0, 11, 22, 33];
        let mut reply = frame(1, 42, &payload).unwrap();
        reply[6] = 1;
        let n = reply.len() - 4;
        let crc = crc32fast::hash(&reply[..n]).to_le_bytes();
        reply[n..].copy_from_slice(&crc);
        payload.clear();
        let client = Client {
            ep: Endpoint::Usb("test".into()),
            serial: Some(Box::new(TestUsb {
                writes: writes.clone(),
                reply: reply.into(),
                mode,
            })),
            transport_details: "mock USB".into(),
            usb_needs_verification: false,
            id: 42,
        };
        (client, writes)
    }
    #[test]
    fn usb_request_handles_fragmented_response() {
        let (mut c, writes) = mock(0);
        assert_eq!(c.request(1, &[]).unwrap(), [11, 22, 33]);
        assert_eq!(*writes.lock().unwrap(), vec![frame(1, 42, &[]).unwrap()]);
    }
    #[test]
    fn compatibility_rejects_invalid_info_and_never_permits_write() {
        let (mut c, writes) = mock(0);
        c.usb_needs_verification = true;
        assert!(c.info().is_err());
        assert!(c.request(6, &[]).is_err());
        assert_eq!(writes.lock().unwrap().len(), 1);
        assert!(c.usb_needs_verification);
    }
    #[test]
    fn usb_never_retries_partial_or_timed_out_write() {
        for mode in [1, 2] {
            let (mut c, writes) = mock(mode);
            assert!(c.request(1, &[]).is_err());
            assert_eq!(writes.lock().unwrap().len(), 1);
        }
    }
}

#[cfg(test)]
#[path = "protocol_parity_tests.rs"]
mod parity_tests;

#[cfg(test)]
#[test]
fn diagnostic_get_info_matches_python_reference() {
    assert_eq!(
        frame(1, 0x50524344, &[]).unwrap(),
        [0x50, 0x52, 0x4d, 0x31, 0x01, 0x01, 0x00, 0x00,
         0x44, 0x43, 0x52, 0x50, 0x00, 0x00, 0x00, 0x00,
         0xf9, 0x33, 0x1b, 0xd5]
    );
}
