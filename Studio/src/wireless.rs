//! Existing RP2040 <-> ESP32 bridge session, no change to either firmware.
use crate::{protocol::Client, u16le, u32le, Result};
use std::time::{Duration, Instant};
#[derive(Clone, Debug)]
pub struct Ap {
    pub ssid: Vec<u8>,
    pub rssi: i8,
    pub auth: u8,
    pub channel: u8,
}
fn status(c: &mut Client) -> Result<Vec<u8>> {
    let b = c.request(62, &[])?;
    if b.len() < 28
        || b[6] > 128
        || b.len() != 28 + b[6] as usize
        || b[..4].iter().any(|v| *v > 1)
        || b[7] > 1
        || b[8] > 6
        || b[10] > 2
        || b[13] > 6
        || b[26] > 4
        || b[27] != 0
        || b[11] > 8
        || b[12] > 8
    {
        return Err("Invalid bridge status".into());
    }
    Ok(b)
}
fn ready(c: &mut Client) -> Result<Vec<u8>> {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        let b = status(c)?;
        if b[..4] == [1, 1, 0, 0] {
            return Ok(b);
        }
        if Instant::now() >= end {
            return Err("ESP32 bridge not ready; check power and UART".into());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}
fn request(c: &mut Client, op: u8, payload: &[u8]) -> Result<Vec<u8>> {
    ready(c)?;
    let mut p = vec![op];
    p.extend(payload);
    let ack = c.request(61, &p)?;
    if ack.len() != 1 {
        return Err("Invalid bridge acknowledgement".into());
    }
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        let b = status(c)?;
        if b[4] == ack[0] && b[5] == op && b[6] >= 14 {
            let r = &b[28..];
            if r[0] != 0 {
                return Err(format!(
                    "ESP32 rejected command: result {}, native error {:08X}",
                    r[0],
                    u32le(r, 10)
                ));
            }
            let expected = if op == 24 {
                match payload.first() {
                    Some(1) => 33,
                    Some(2) => 51,
                    Some(5) => 40,
                    _ => return Err("Invalid extension selector".into()),
                }
            } else if op == 16 {
                56
            } else {
                14
            };
            if r.len() != expected || (op == 24 && r.get(14) != payload.first()) {
                return Err("Invalid correlated bridge reply".into());
            }
            return Ok(r.to_vec());
        }
        if b[7] != 0 || Instant::now() >= end {
            return Err("No matching ESP32 response; inspect before retrying".into());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}
fn session<T>(c: &mut Client, f: impl FnOnce(&mut Client) -> Result<T>) -> Result<T> {
    if !c.is_usb() {
        return Err("Use USB for bridge provisioning and diagnostic tests".into());
    }
    let info = c.info()?;
    if info.caps & 1024 == 0 {
        return Err("Wireless bridge capability unavailable".into());
    }
    if !c.request(60, &[])?.is_empty() {
        return Err("Unexpected bridge open reply".into());
    }
    let r = (|| {
        let b = ready(c)?;
        if b[9] & 32 == 0 {
            return Err("Bridge connection commands unsupported".into());
        }
        if b[10] != 1 {
            request(c, 3, &[1])?;
        }
        f(c)
    })();
    let close = (|| {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            let b = status(c)?;
            if b[2] == 0 {
                if !c.request(63, &[])?.is_empty() {
                    return Err("Unexpected bridge close reply".into());
                }
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Err("Bridge close timeout".to_owned())
    })();
    match (r, close) {
        (Ok(v), Ok(())) => Ok(v),
        (Err(e), _) => Err(e),
        (Ok(_), Err(e)) => Err(e),
    }
}
fn wait_radio(c: &mut Client, idx: usize, want: u8, secs: u64) -> Result<Vec<u8>> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let b = status(c)?;
        if b[idx] == want {
            return Ok(b);
        }
        if b[7] != 0 || b[1] != 1 || b[idx] == 5 {
            return Err(format!(
                "ESP32 connection failed: native error {:08X}",
                u32le(&b, 18)
            ));
        }
        if Instant::now() >= end {
            return Err("Radio operation timed out".into());
        }
        std::thread::sleep(Duration::from_millis(350));
    }
}
pub fn scan(c: &mut Client) -> Result<Vec<Ap>> {
    session(c, |c| {
        request(c, 4, &[])?;
        let b = wait_radio(c, 11, 3, 20)?;
        let count = u16le(&b, 14);
        if count > 32 {
            return Err("Invalid access point count".into());
        }
        let mut out = vec![];
        for i in 0..count {
            let r = request(c, 16, &[i as u8])?;
            if r.len() != 56 || r[23] > 32 || r[16] == 0 {
                return Err("Invalid AP response".into());
            }
            out.push(Ap {
                ssid: r[24..24 + r[23] as usize].to_vec(),
                rssi: r[14] as i8,
                auth: r[15],
                channel: r[16],
            });
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.rssi));
        Ok(out)
    })
}
pub fn provision(c: &mut Client, ssid: &[u8], password: &[u8]) -> Result<String> {
    if ssid.is_empty()
        || ssid.len() > 32
        || ssid.contains(&0)
        || password.contains(&0)
        || (!password.is_empty() && !(8..=63).contains(&password.len()))
    {
        return Err("Use SSID 1–32 bytes and blank or 8–63 byte password".into());
    }
    session(c, |c| {
        let mut b = vec![ssid.len() as u8, password.len() as u8];
        b.extend(ssid);
        b.extend(password);
        let result = (|| {
            request(c, 11, &b)?;
            wait_radio(c, 11, 8, 42)?;
            let end = Instant::now() + Duration::from_secs(8);
            loop {
                let s = c.request(65, &[0])?;
                if s.len() < 2 || s.len() != 2 + s[0] as usize || s[1] > 2 {
                    return Err("Invalid saved network status".into());
                }
                if s[1] == 1 && &s[2..] == ssid {
                    return Ok("Network saved and verified. Enable Wi-Fi on PicoRem to start a LAN session.".into());
                }
                if s[1] == 2 || Instant::now() >= end {
                    return Err("Network joined but saved configuration was not verified".into());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        })();
        let _ = request(c, 8, &[]);
        result
    })
}
pub fn saved(c: &mut Client, forget: bool) -> Result<String> {
    session(c, |c| {
        let b = c.request(65, &[forget as u8])?;
        if b.len() < 2 || b.len() != 2 + b[0] as usize || b[0] > 32 || b[1] > 2 {
            return Err("Invalid saved Wi-Fi status".into());
        }
        if forget && b[0] != 0 {
            return Err("Forget network not verified".into());
        }
        Ok(if b[0] == 0 {
            "No saved network".into()
        } else {
            format!(
                "Saved network: {} · state {}",
                String::from_utf8_lossy(&b[2..]),
                b[1]
            )
        })
    })
}
/// One explicitly selected BLE or UDP diagnostic write. BLE peer addresses
/// are the same documented public/random addresses accepted by Python's test.
pub fn send_route(c: &mut Client, kind: u16, payload: &[u8]) -> Result<String> {
    session(c, |c| match kind {
        1 => {
            if payload.len() < 7
                || payload.len() > 128
                || payload[0] == 0
                || payload[0] == 127
                || payload[0] >= 224
                || u16le(payload, 4) == 0
            {
                return Err("Invalid UDP route".into());
            }
            if status(c)?[11] != 8 {
                return Err("Wi-Fi is not joined. Use the remote's installed profile or the explicit network test.".into());
            }
            request(c, 13, payload)?;
            Ok("UDP datagram accepted; target action unverified".into())
        }
        2 => {
            if payload.len() < 10
                || payload.len() > 29
                || payload[0] > 1
                || payload[1..7].iter().all(|b| *b == 0)
                || u16le(payload, 7) == 0
            {
                return Err("BLE diagnostic requires a known public/random address and characteristic; identity routes remain supported in installed profiles".into());
            }
            let r = (|| {
                request(c, 12, &payload[..7])?;
                wait_radio(c, 12, 8, 25)?;
                request(c, 14, &payload[7..])?;
                Ok("BLE characteristic write submitted once; target action unverified".into())
            })();
            let off = request(c, 9, &[]);
            match (r, off) {
                (Ok(s), Ok(_)) => Ok(s),
                (Ok(s), Err(e)) => Err(format!("{s}; BLE shutdown not verified: {e}")),
                (Err(e), _) => Err(e),
            }
        }
        _ => Err("Invalid wireless route".into()),
    })
}
pub fn diagnostic(c: &mut Client) -> Result<String> {
    let ext = c.info()?.caps & 2048 != 0;
    session(c, |c| {
        let s = status(c)?;
        let mut report=format!("ESP32 online · power {} · Wi-Fi {} · BLE {} · LED {} · APs {} · peers {} · native error {:08X} · UART wake {} · timer wake {}",
            s[10],s[11],s[12],s[13],u16le(&s,14),u16le(&s,16),u32le(&s,18),u16le(&s,22),u16le(&s,24));
        if ext {
            let r = request(c, 24, &[1])?;
            let x = &r[15..];
            if x[0] != 1 || x[6] == 0 || x[7] == 0 || u16le(x, 10) == 0 || u32le(x, 14) == 0 {
                return Err("Invalid modem v1 ABI info".into());
            }
            report.push_str(&format!(
                " · Modem ABI {}.{} · features {:08X} · baud {}",
                x[0],
                x[1],
                u32le(x, 2),
                u32le(x, 14)
            ));
            let diag = request(c, 24, &[2])?;
            report.push_str(&format!(
                "
Extended diagnostic bytes: {}",
                diag[15..]
                    .iter()
                    .map(|v| format!("{v:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        if s[9] & 64 != 0 {
            let detail = c.request(64, &[])?;
            if detail.len() != 40 || detail[26] > 12 || detail[27] > 3 || detail[32] > 7 {
                return Err("Invalid bridge network details".into());
            }
            report.push_str(&format!(
                "
IP {}.{}.{}.{} · LAN lease {} s",
                detail[20],
                detail[21],
                detail[22],
                detail[23],
                u16le(&detail, 24)
            ));
        }
        Ok(report)
    })
}
pub fn scan_ble(c: &mut Client) -> Result<String> {
    session(c, |c| {
        request(c, 5, &[])?;
        let b = wait_radio(c, 12, 3, 20)?;
        Ok(format!(
            "Bluetooth LE scan: {} discovery reports. Radio off.",
            u16le(&b, 16)
        ))
    })
}
pub fn led(c: &mut Client, color: u8) -> Result<String> {
    if color > 6 {
        return Err("Invalid LED color".into());
    }
    session(c, |c| {
        request(c, 7, &[color])?;
        Ok("LED test acknowledged".into())
    })
}
/// Explicit test join may persist the supplied SSID in the same way as
/// Python Studio; the UI must disclose and approve this before calling.
pub fn test_udp(c: &mut Client, ssid: &[u8], password: &[u8], data: &[u8]) -> Result<String> {
    if ssid.is_empty()
        || ssid.len() > 32
        || ssid.contains(&0)
        || password.contains(&0)
        || (!password.is_empty() && !(8..=63).contains(&password.len()))
    {
        return Err("Invalid Wi-Fi test credentials".into());
    }
    if data.len() < 7
        || data.len() > 128
        || data[0] == 0
        || data[0] == 127
        || data[0] >= 224
        || u16le(data, 4) == 0
    {
        return Err("Invalid UDP test route".into());
    }
    session(c, |c| {
        let mut p = vec![ssid.len() as u8, password.len() as u8];
        p.extend(ssid);
        p.extend(password);
        let r = (|| {
            request(c, 11, &p)?;
            wait_radio(c, 11, 8, 42)?;
            request(c, 13, data)?;
            Ok("UDP datagram accepted; target action unverified. Network join may have updated saved SSID.".into())
        })();
        let off = request(c, 8, &[]);
        match (r, off) {
            (Ok(v), Ok(_)) => Ok(v),
            (Ok(v), Err(e)) => Err(format!("{v}; Wi-Fi shutdown not verified: {e}")),
            (Err(e), _) => Err(e),
        }
    })
}
