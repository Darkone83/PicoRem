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
