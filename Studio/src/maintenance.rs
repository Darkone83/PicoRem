//! Existing on-demand LAN discovery and explicit update staging. Final install
//! still requires confirmation on the RP2040; no firmware is changed here.
use crate::{protocol::local_ip, put32, u32le, Result};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, UdpSocket},
    time::Duration,
};
fn http(
    ip: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
    limit: usize,
) -> Result<Vec<u8>> {
    let ip = local_ip(ip)?;
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((ip, 80)), timeout)
        .map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    if let Some(data) = body {
        write!(s,"POST {path} HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",data.len()).map_err(|e|e.to_string())?;
        s.write_all(data).map_err(|e| e.to_string())?;
    } else {
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\n\r\n"
        )
        .map_err(|e| e.to_string())?;
    }
    let mut h = vec![];
    while !h.ends_with(b"\r\n\r\n") {
        if h.len() >= 8192 {
            return Err("HTTP header too large".into());
        }
        let mut b = [0];
        s.read_exact(&mut b).map_err(|e| e.to_string())?;
        h.push(b[0]);
    }
    let header = String::from_utf8(h).map_err(|e| e.to_string())?;
    if header
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        != Some("200")
    {
        return Err("PicoRem HTTP request rejected".into());
    }
    let len = header
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .ok_or("Missing HTTP length")?;
    if len > limit {
        return Err("HTTP reply too large".into());
    }
    let mut out = vec![0; len];
    s.read_exact(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}
pub fn discover() -> Result<Vec<String>> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect("192.0.2.1:9").map_err(|e| e.to_string())?;
    let addr = socket
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .to_string();
    let net = local_ip(&addr)?.octets();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        for n in 0..32 {
            let tx = tx.clone();
            scope.spawn(move || {
                for i in (1 + n..255).step_by(32) {
                    let ip = format!("{}.{}.{}.{}", net[0], net[1], net[2], i);
                    if let Ok(b) = http(&ip, "/api/discover", None, Duration::from_millis(450), 512)
                    {
                        if serde_json::from_slice::<Value>(&b).is_ok_and(|v| {
                            v["device"] == "PicoRem"
                                && v["protocol"] == "PRM1"
                                && v["lan_rpc"] == true
                        }) {
                            let _ = tx.send(ip);
                        }
                    }
                }
            });
        }
    });
    drop(tx);
    let mut found: Vec<_> = rx.into_iter().collect();
    found.sort();
    Ok(found)
}
pub fn package(image: &[u8]) -> Result<Vec<u8>> {
    let max = 0x17f000;
    if !(512..=max).contains(&image.len()) {
        return Err("Firmware image size invalid".into());
    }
    let mut crc = 0xffffffffu32;
    for &b in &image[..252] {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x80000000 != 0 { 0x04c11db7 } else { 0 };
        }
    }
    if crc != u32le(image, 252) {
        return Err("RP2040 boot2 CRC mismatch".into());
    }
    let sp = u32le(image, 256);
    let reset = u32le(image, 260);
    if sp & 7 != 0
        || sp <= 0x20000000
        || sp > 0x20042000
        || reset & 1 == 0
        || !(0x10000108..0x10000000 + image.len() as u32).contains(&(reset & !1))
    {
        return Err("Invalid RP2040 vector table".into());
    }
    let mut marker = b"PICOREM-IMAGE-V1".to_vec();
    for v in [1, 1, max as u32, 0x481000] {
        put32(&mut marker, v);
    }
    if !image[264..].windows(marker.len()).any(|w| w == marker) {
        return Err("Missing PicoRem image identity".into());
    }
    let mut b = b"PICOREM1".to_vec();
    for v in [
        1,
        1,
        1,
        image.len() as u32,
        crc32fast::hash(image),
        0x10000000,
        0,
    ] {
        put32(&mut b, v);
    }
    b.resize(64, 0);
    let crc = crc32fast::hash(&b);
    b[32..36].copy_from_slice(&crc.to_le_bytes());
    b.extend(image);
    Ok(b)
}
pub fn upload_update(ip: &str, code: &str, blob: Vec<u8>) -> Result<String> {
    crate::firmware_update::upload(
        ip,
        code,
        blob,
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .map(|_| "Firmware staged and verified. Confirm install and restart on PicoRem.".into())
}
