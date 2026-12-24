//! Native HTTP staging for the RP2040 r0.19.0 OTA mailbox.
//! This is deliberately independent of Studio's USB, PRM1 and LAN discovery.
use crate::{maintenance, protocol::local_ip, Result};
use serde::Deserialize;
use std::{
    io::{BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MAX_PACKAGE: usize = 0x17f040;
const CHUNK: usize = 1024;
const POLLS: usize = 40;
const RETRIES: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub received: usize,
    pub total: usize,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ready,
    Cancelled,
}

pub fn prepare(blob: Vec<u8>) -> Result<Vec<u8>> {
    if blob.starts_with(b"PICOREM1") {
        if blob.len() < 576
            || blob.len() > MAX_PACKAGE
            || maintenance::package(&blob[64..])? != blob
        {
            return Err("Invalid PicoRem update package".into());
        }
        Ok(blob)
    } else {
        maintenance::package(&blob)
    }
}

pub fn valid_code(code: &str) -> bool {
    code.len() == 8 && code.bytes().all(|b| b.is_ascii_hexdigit()) && code != "00000000"
}

#[derive(Clone, Debug, Deserialize)]
struct Status {
    ok: bool,
    state: String,
    processing: bool,
    received: usize,
    total: usize,
    error: String,
}

#[derive(Debug)]
struct Failure {
    message: String,
    retry: bool,
}
impl Failure {
    fn fatal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry: false,
        }
    }
    fn retry(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry: true,
        }
    }
}
type Attempt<T> = std::result::Result<T, Failure>;
type Request<'a> = dyn FnMut(&str, Option<&[u8]>) -> Attempt<Status> + 'a;

fn parse_reply(code: u16, body: &[u8]) -> Attempt<Status> {
    let status = serde_json::from_slice::<Status>(body);
    if code != 200 && code != 202 {
        let detail = status
            .as_ref()
            .ok()
            .map(|s| s.error.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(match code {
                403 => "Update not enabled or invalid update code",
                503 => "Remote busy or installation pending",
                _ => "Request rejected",
            });
        let message = format!("HTTP {code}: {detail}");
        return Err(if code >= 500 || code == 409 && detail == "update_busy" {
            Failure::retry(message)
        } else {
            Failure::fatal(message)
        });
    }
    let s = status
        .map_err(|_| Failure::fatal("Invalid update response (r0.19.0 or newer required)"))?;
    if !s.ok
        || !matches!(
            s.state.as_str(),
            "idle" | "armed" | "receiving" | "ready" | "failed"
        )
        || s.received > s.total
        || s.total > MAX_PACKAGE - 64
    {
        return Err(Failure::fatal("Invalid update status"));
    }
    Ok(s)
}

// The remote always sends a bounded Content-Length response and closes.
// Never log the URL: it contains the one-time authorization code.
fn request(ip: Ipv4Addr, path: &str, body: Option<&[u8]>) -> Attempt<Status> {
    request_at(SocketAddr::from((ip, 80)), path, body)
}

fn request_at(addr: SocketAddr, path: &str, body: Option<&[u8]>) -> Attempt<Status> {
    let ip = addr.ip();
    let timeout = Duration::from_secs(25);
    let io = |e: std::io::Error| Failure::retry(format!("Update connection: {e}"));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(io)?;
    stream.set_read_timeout(Some(timeout)).map_err(io)?;
    stream.set_write_timeout(Some(timeout)).map_err(io)?;
    if let Some(bytes) = body {
        write!(stream, "POST {path} HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n", bytes.len()).map_err(io)?;
        stream.write_all(bytes).map_err(io)?;
    } else {
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\n\r\n"
        )
        .map_err(io)?;
    }
    let deadline = Instant::now() + timeout;
    let mut r = BufReader::new(stream);
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 8192 || Instant::now() >= deadline {
            return Err(Failure::retry("Update HTTP header limit or timeout"));
        }
        let mut b = [0; 1];
        r.read_exact(&mut b).map_err(io)?;
        header.push(b[0]);
    }
    let header = std::str::from_utf8(&header).map_err(|_| Failure::fatal("Invalid HTTP header"))?;
    let code = header
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse::<u16>().ok())
        .ok_or_else(|| Failure::fatal("Invalid HTTP status"))?;
    let len = header
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .filter(|n| *n <= 4096)
        .ok_or_else(|| Failure::fatal("Invalid HTTP body length"))?;
    let mut out = vec![0; len];
    r.read_exact(&mut out).map_err(io)?;
    Ok(parse_reply(code, &out)?)
}

fn settled(
    request: &mut Request<'_>,
    stop: &AtomicBool,
    mut s: Option<Status>,
    pause: &mut dyn FnMut(Duration),
) -> Attempt<Status> {
    for _ in 0..=POLLS {
        if stop.load(Ordering::Relaxed) {
            return Err(Failure::fatal("Cancellation requested"));
        }
        if let Some(status) = s.take() {
            if !status.processing {
                if !status.error.is_empty() || status.state == "failed" {
                    return Err(Failure::fatal(format!("Remote update: {}", status.error)));
                }
                return Ok(status);
            }
        }
        pause(Duration::from_millis(180));
        s = Some(request("/api/update/status", None)?);
    }
    Err(Failure::retry("Remote update job is still busy"))
}

enum Op<'a> {
    Begin(&'a [u8]),
    Chunk(usize, &'a [u8]),
    Finish,
}
impl Op<'_> {
    fn path(&self, code: &str) -> String {
        match self {
            Self::Begin(_) => format!("/api/update/begin/{code}"),
            Self::Chunk(offset, _) => format!("/api/update/chunk/{code}/{offset}"),
            Self::Finish => format!("/api/update/finish/{code}"),
        }
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Begin(b) | Self::Chunk(_, b) => b,
            Self::Finish => &[],
        }
    }
    fn validate(&self, s: &Status, n: usize) -> Attempt<()> {
        if s.total != n || s.received > n || s.received != n && s.received % 256 != 0 {
            return Err(Failure::fatal("Remote package size or offset mismatch"));
        }
        let valid = match self {
            Self::Begin(_) => s.state == "receiving" || s.state == "ready" && s.received == n,
            Self::Chunk(p, b) => s.state == "receiving" && s.received == p + b.len(),
            Self::Finish => s.state == "ready" && s.received == n,
        };
        if valid {
            Ok(())
        } else {
            Err(Failure::fatal(
                "Unexpected committed update state or offset",
            ))
        }
    }
}

fn operate(
    request: &mut Request<'_>,
    code: &str,
    op: Op<'_>,
    n: usize,
    stop: &AtomicBool,
    pause: &mut dyn FnMut(Duration),
    retrying: &mut dyn FnMut(),
) -> Attempt<Status> {
    let mut last = Failure::retry("Update request failed");
    for attempt in 0..RETRIES {
        if stop.load(Ordering::Relaxed) {
            return Err(Failure::fatal("Cancellation requested"));
        }
        if attempt != 0 {
            retrying();
            pause(Duration::from_millis(500 * attempt as u64));
            match settled(request, stop, None, pause) {
                Ok(s) => {
                    // Begin must always receive an authenticated acknowledgement.
                    // For subsequent jobs a lost ACK can be recovered from the committed offset.
                    match &op {
                        Op::Begin(_) => {}
                        Op::Chunk(p, _) => {
                            if op.validate(&s, n).is_ok() {
                                return Ok(s);
                            }
                            if s.state != "receiving" || s.total != n || s.received != *p {
                                return Err(Failure::fatal(
                                    "Remote progress changed; retry with the same file and code",
                                ));
                            }
                        }
                        Op::Finish => {
                            if op.validate(&s, n).is_ok() {
                                return Ok(s);
                            }
                            if s.state != "receiving" || s.total != n || s.received != n {
                                return Err(Failure::fatal(
                                    "Remote is not ready to verify this package",
                                ));
                            }
                        }
                    }
                }
                Err(e) if !e.retry => return Err(e),
                Err(e) => {
                    last = e;
                    continue;
                }
            }
        }
        let result = request(&op.path(code), Some(op.bytes()))
            .and_then(|s| settled(request, stop, Some(s), pause));
        match result {
            Ok(s) => {
                op.validate(&s, n)?;
                return Ok(s);
            }
            Err(e) if !e.retry => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn cancel(request: &mut Request<'_>, code: &str) -> Attempt<Outcome> {
    let s = request(&format!("/api/update/cancel/{code}"), Some(&[]))?;
    if s.state != "idle" || s.processing || s.received != 0 || s.total != 0 || !s.error.is_empty() {
        return Err(Failure::fatal("Cancellation was not confirmed on PicoRem"));
    }
    Ok(Outcome::Cancelled)
}

fn transfer(
    request: &mut Request<'_>,
    code: &str,
    b: &[u8],
    stop: &AtomicBool,
    mut progress: impl FnMut(Progress),
    pause: &mut dyn FnMut(Duration),
) -> Attempt<Outcome> {
    let n = b.len() - 64;
    let emit = |received, message: &str, progress: &mut dyn FnMut(Progress)| {
        progress(Progress {
            received,
            total: n,
            message: message.into(),
        });
    };
    let result = (|| {
        emit(0, "Preparing staging area on PicoRem…", &mut progress);
        let s = operate(
            request,
            code,
            Op::Begin(&b[..64]),
            n,
            stop,
            pause,
            &mut || emit(0, "Checking interrupted request…", &mut progress),
        )?;
        let mut p = s.received;
        emit(p, "Transferring firmware…", &mut progress);
        while p < n {
            let end = (p + CHUNK).min(n);
            let s = operate(
                request,
                code,
                Op::Chunk(p, &b[64 + p..64 + end]),
                n,
                stop,
                pause,
                &mut || emit(p, "Checking committed bytes; retrying…", &mut progress),
            )?;
            p = s.received;
            emit(p, "Transferring firmware…", &mut progress);
        }
        emit(n, "Verifying staged image on PicoRem…", &mut progress);
        operate(request, code, Op::Finish, n, stop, pause, &mut || {
            emit(n, "Checking verification status…", &mut progress)
        })?;
        Ok(Outcome::Ready)
    })();
    if stop.load(Ordering::Relaxed) {
        emit(0, "Cancelling staging on PicoRem…", &mut progress);
        return cancel(request, code);
    }
    result
}

pub fn upload(
    ip: &str,
    code: &str,
    blob: Vec<u8>,
    stop: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<Outcome> {
    let ip = local_ip(ip)?;
    if !valid_code(code) {
        return Err("Enter the separate eight-digit update code from PicoRem".into());
    }
    let b = prepare(blob)?;
    transfer(
        &mut |path, body| request(ip, path, body),
        code,
        &b,
        stop,
        progress,
        &mut std::thread::sleep,
    )
    .map_err(|e| e.message)
}

pub fn cancel_remote(ip: &str, code: &str) -> Result<Outcome> {
    let ip = local_ip(ip)?;
    if !valid_code(code) {
        return Err("Enter the separate update code from PicoRem".into());
    }
    cancel(&mut |path, body| request(ip, path, body), code).map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    fn image(n: usize) -> Vec<u8> {
        let mut image = vec![0; n];
        let mut crc = 0xffffffffu32;
        for &b in &image[..252] {
            crc ^= u32::from(b) << 24;
            for _ in 0..8 {
                crc = (crc << 1) ^ if crc & 0x80000000 != 0 { 0x04c11db7 } else { 0 };
            }
        }
        image[252..256].copy_from_slice(&crc.to_le_bytes());
        image[256..260].copy_from_slice(&0x20041000u32.to_le_bytes());
        image[260..264].copy_from_slice(&0x10000109u32.to_le_bytes());
        image[264..280].copy_from_slice(b"PICOREM-IMAGE-V1");
        for (i, v) in [1u32, 1, 0x17f000, 0x481000].into_iter().enumerate() {
            image[280 + 4 * i..284 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        image
    }
    fn stat(state: &str, processing: bool, received: usize, total: usize) -> Status {
        Status {
            ok: true,
            state: state.into(),
            processing,
            received,
            total,
            error: String::new(),
        }
    }
    fn queued(status: &Status) -> Status {
        Status {
            processing: true,
            ..status.clone()
        }
    }

    #[test]
    fn package_validation_rejects_corruption_wrong_identity_and_bad_code() {
        let img = image(2601);
        let b = prepare(img.clone()).unwrap();
        assert_eq!(b.len(), img.len() + 64);
        assert_eq!(prepare(b.clone()).unwrap(), b);
        let mut damaged = b.clone();
        damaged[1024] ^= 1;
        assert!(prepare(damaged).is_err());
        let mut wrong = img.clone();
        wrong[280] = 2;
        assert!(prepare(wrong).is_err());
        assert!(prepare(vec![0; 512]).is_err());
        assert!(valid_code("a1b2C3D4"));
        assert!(!valid_code("00000000"));
        assert!(!valid_code("1234/567"));
    }

    #[test]
    fn parse_accepted_busy_and_error_responses() {
        let pending =
            br#"{"ok":true,"state":"armed","processing":true,"received":0,"total":0,"error":""}"#;
        assert!(parse_reply(202, pending).unwrap().processing);
        let busy = br#"{"ok":false,"state":"receiving","processing":true,"received":0,"total":2048,"error":"update_busy"}"#;
        assert!(parse_reply(409, busy).unwrap_err().retry);
        assert!(!parse_reply(403, b"Invalid update code").unwrap_err().retry);
        assert!(parse_reply(503, b"Application busy").unwrap_err().retry);
        assert!(parse_reply(200, b"{}").is_err());
        let fail = br#"{"ok":true,"state":"failed","processing":false,"received":0,"total":0,"error":"usb_power_lost"}"#;
        assert_eq!(parse_reply(200, fail).unwrap().error, "usb_power_lost");
    }

    #[test]
    fn native_http_post_accepts_fragmented_202_response() {
        use std::{io::BufRead, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut r = BufReader::new(stream);
            let mut header = String::new();
            loop {
                let mut line = String::new();
                assert!(r.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                header.push_str(&line);
            }
            assert!(header.starts_with("POST /api/update/begin/1234abcd HTTP/1.1\r\n"));
            assert!(header.contains("Content-Type: application/octet-stream"));
            assert!(header.contains("Content-Length: 64"));
            let mut b = [0; 64];
            r.read_exact(&mut b).unwrap();
            assert_eq!(b, [42; 64]);
            let body = br#"{"ok":true,"state":"armed","processing":true,"received":0,"total":0,"error":""}"#;
            let stream = r.get_mut();
            write!(
                stream,
                "HTTP/1.1 202 Accepted\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            for chunk in body.chunks(9) {
                stream.write_all(chunk).unwrap();
            }
        });
        let status = request_at(addr, "/api/update/begin/1234abcd", Some(&[42; 64])).unwrap();
        assert!(status.processing);
        t.join().unwrap();
    }

    struct Mock {
        status: Status,
        pending: Option<Status>,
        bytes: Vec<u8>,
        requests: Vec<String>,
        lost: VecDeque<&'static str>,
        polls: usize,
    }

    impl Mock {
        fn new(resume: &[u8], n: usize) -> Self {
            Self {
                status: if resume.is_empty() {
                    stat("armed", false, 0, 0)
                } else {
                    stat("receiving", false, resume.len(), n)
                },
                pending: None,
                bytes: resume.to_vec(),
                requests: vec![],
                lost: VecDeque::new(),
                polls: 0,
            }
        }
        fn request(&mut self, path: &str, body: Option<&[u8]>, package: &[u8]) -> Attempt<Status> {
            self.requests.push(path.into());
            let n = package.len() - 64;
            if path == "/api/update/status" {
                assert!(body.is_none());
                self.polls += 1;
                if let Some(next) = self.pending.take() {
                    let old = queued(&self.status);
                    self.status = next; // only commit after returning the first busy status
                    return Ok(old);
                }
                return Ok(self.status.clone());
            }
            if path == "/api/update/cancel/1234abcd" {
                assert_eq!(body, Some(&[][..]));
                self.pending = None;
                self.bytes.clear();
                self.status = stat("idle", false, 0, 0);
                return Ok(self.status.clone());
            }
            if self.pending.is_some() {
                return Err(Failure::retry("update_busy"));
            }
            let body = body.expect("POST bytes");
            let op = if path == "/api/update/begin/1234abcd" {
                assert_eq!(body, &package[..64]);
                self.pending = Some(stat("receiving", false, self.bytes.len(), n));
                "begin"
            } else if let Some(offset) = path.strip_prefix("/api/update/chunk/1234abcd/") {
                let offset: usize = offset.parse().unwrap();
                assert_eq!(offset, self.status.received);
                assert_eq!(body, &package[64 + offset..64 + offset + body.len()]);
                assert!(body.len() <= CHUNK);
                self.bytes.extend_from_slice(body);
                self.pending = Some(stat("receiving", false, self.bytes.len(), n));
                "chunk"
            } else if path == "/api/update/finish/1234abcd" {
                assert!(body.is_empty());
                assert_eq!(self.bytes, &package[64..]);
                self.pending = Some(stat("ready", false, n, n));
                "finish"
            } else {
                panic!("Unexpected operation {path}");
            };
            if self.lost.front() == Some(&op) {
                self.lost.pop_front();
                return Err(Failure::retry("Simulated lost acknowledgement"));
            }
            Ok(queued(&self.status))
        }
    }

    #[test]
    fn async_commit_and_lost_ack_resume_from_confirmed_offset() {
        let b = prepare(image(2601)).unwrap();
        let stop = AtomicBool::new(false);
        let mut mock = Mock::new(&b[64..320], b.len() - 64); // a previously committed 256-byte block
        mock.lost = VecDeque::from(["begin", "chunk", "finish"]);
        let mut progress = vec![];
        let result = transfer(
            &mut |p, bytes| mock.request(p, bytes, &b),
            "1234abcd",
            &b,
            &stop,
            |p| progress.push(p),
            &mut |_| {},
        );
        assert_eq!(result.unwrap(), Outcome::Ready);
        assert_eq!(mock.status.state, "ready");
        assert_eq!(mock.bytes, b[64..]);
        assert_eq!(
            mock.requests
                .iter()
                .filter(|p| p.contains("/begin/"))
                .count(),
            2
        );
        assert_eq!(
            mock.requests
                .iter()
                .filter(|p| p.contains("/chunk/"))
                .count(),
            3
        );
        assert_eq!(
            mock.requests
                .iter()
                .filter(|p| p.contains("/finish/"))
                .count(),
            1
        );
        assert!(mock.polls >= 8);
        assert!(progress.iter().any(|p| p.received == 256));
        assert_eq!(progress.last().unwrap().received, b.len() - 64);
    }
    #[test]
    fn busy_wait_does_not_repost_or_send_next_chunk_early() {
        let b = prepare(image(2048)).unwrap();
        let mut mock = Mock::new(&[], b.len() - 64);
        let mut first = true;
        let result = transfer(
            &mut |p, bytes| {
                if first && p.contains("/begin/") {
                    first = false;
                    let _ = mock.request(p, bytes, &b)?;
                    return Err(Failure::retry("update_busy"));
                }
                mock.request(p, bytes, &b)
            },
            "1234abcd",
            &b,
            &AtomicBool::new(false),
            |_| {},
            &mut |_| {},
        );
        assert_eq!(result.unwrap(), Outcome::Ready);
        assert_eq!(mock.bytes, b[64..]);
    }
    #[test]
    fn invalid_code_or_async_failure_stops_without_automatic_cancel() {
        let b = prepare(image(1024)).unwrap();
        let paths = RefCell::new(vec![]);
        let result = transfer(
            &mut |p, _| {
                paths.borrow_mut().push(p.to_string());
                Err(Failure::fatal("HTTP 403: Invalid update code"))
            },
            "1234abcd",
            &b,
            &AtomicBool::new(false),
            |_| {},
            &mut |_| {},
        );
        assert!(result.unwrap_err().message.contains("403"));
        assert_eq!(paths.borrow().len(), 1);

        let mut request = |p: &str, _: Option<&[u8]>| -> Attempt<Status> {
            if p.contains("/begin/") {
                return Ok(stat("armed", true, 0, 0));
            }
            assert_eq!(p, "/api/update/status");
            let mut s = stat("failed", false, 0, 0);
            s.error = "usb_power_lost".into();
            Ok(s)
        };
        let e = transfer(
            &mut request,
            "1234abcd",
            &b,
            &AtomicBool::new(false),
            |_| {},
            &mut |_| {},
        )
        .unwrap_err();
        assert!(e.message.contains("usb_power_lost"));
    }
    #[test]
    fn inconsistent_commit_is_not_accepted_even_when_http_succeeds() {
        let b = prepare(image(2048)).unwrap();
        let result = transfer(
            &mut |p, _| {
                if p.contains("/begin/") {
                    Ok(stat("receiving", false, 0, 2048))
                } else if p.contains("/chunk/") {
                    Ok(stat("receiving", false, 256, 2048))
                } else {
                    panic!("Must never finish a mismatched transfer")
                }
            },
            "1234abcd",
            &b,
            &AtomicBool::new(false),
            |_| {},
            &mut |_| {},
        );
        assert!(result.unwrap_err().message.contains("Unexpected committed"));
    }
    #[test]
    fn cancel_is_explicit_and_verified_after_current_request() {
        let b = prepare(image(2500)).unwrap();
        let mut mock = Mock::new(&[], b.len() - 64);
        let stop = AtomicBool::new(false);
        let outcome = transfer(
            &mut |p, bytes| mock.request(p, bytes, &b),
            "1234abcd",
            &b,
            &stop,
            |p| {
                if p.received >= 1024 {
                    stop.store(true, Ordering::Relaxed);
                }
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(outcome, Outcome::Cancelled);
        assert_eq!(mock.status.state, "idle");
        assert_eq!(mock.requests.last().unwrap(), "/api/update/cancel/1234abcd");
        assert!(!mock.requests.iter().any(|p| p.contains("/finish/")));
    }
}
