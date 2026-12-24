//! Windows CDC transport using the same overlapped COM configuration as
//! Python Studio's pyserial backend. No synchronous serialport open or flush.
use std::{
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
    time::Duration,
};
use windows_sys::Win32::{
    Devices::Communication::*,
    Foundation::{
        ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
        OPEN_EXISTING,
    },
    System::{
        Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
    },
};

fn port_path(port: &str) -> Result<String, String> {
    let p = port.trim().to_ascii_uppercase();
    let p = p.strip_prefix(r"\\.\").unwrap_or(&p);
    let n = p
        .strip_prefix("COM")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| "Select a Windows COM port".to_string())?;
    Ok(if n <= 8 {
        format!("COM{n}")
    } else {
        format!(r"\\.\COM{n}")
    })
}

fn timeouts() -> COMMTIMEOUTS {
    COMMTIMEOUTS {
        ReadTotalTimeoutConstant: 50,
        WriteTotalTimeoutConstant: 2000,
        ..Default::default()
    }
}

fn configure(mut dcb: DCB) -> DCB {
    dcb.BaudRate = 115200;
    dcb.ByteSize = 8;
    dcb.Parity = NOPARITY;
    dcb.StopBits = ONESTOPBIT;
    // DCB bitfield: binary, parity, CTS, DSR, DTR(2), DSR sensitivity,
    // TX continue on XOFF, OutX, InX, ErrorChar, Null, RTS(2), AbortOnError.
    // Preserve fields pyserial does not change; enable DTR/RTS in SetCommState.
    let mask = 0x3f | (0x7f << 8);
    dcb._bitfield = (dcb._bitfield & !mask) | 1 | (1 << 4) | (1 << 12);
    dcb.XonChar = 17;
    dcb.XoffChar = 19;
    dcb
}

// Diagnostic capture is enabled only by the standalone handshake probe.
// The GUI uses these same calls with no tracing or formatting in the I/O path.
thread_local! {
    static TRACE: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}
pub(crate) fn begin_trace() {
    TRACE.with(|t| *t.borrow_mut() = Some(Vec::new()));
}
pub(crate) fn end_trace() -> Vec<String> {
    TRACE.with(|t| t.borrow_mut().take().unwrap_or_default())
}
fn trace(f: impl FnOnce() -> String) {
    TRACE.with(|t| {
        if let Some(lines) = t.borrow_mut().as_mut() {
            lines.push(f());
        }
    });
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
}
// Explicit serialization matches the Win32 DCB layout including reserved fields.
fn dcb_bytes(dcb: &DCB) -> String {
    let mut b = Vec::with_capacity(28);
    for v in [dcb.DCBlength, dcb.BaudRate, dcb._bitfield] {
        b.extend(v.to_le_bytes());
    }
    for v in [dcb.wReserved, dcb.XonLim, dcb.XoffLim] {
        b.extend(v.to_le_bytes());
    }
    b.extend([
        dcb.ByteSize,
        dcb.Parity,
        dcb.StopBits,
        dcb.XonChar as u8,
        dcb.XoffChar as u8,
        dcb.ErrorChar as u8,
        dcb.EofChar as u8,
        dcb.EvtChar as u8,
    ]);
    b.extend(dcb.wReserved1.to_le_bytes());
    hex(&b)
}
fn timeout_desc(t: &COMMTIMEOUTS) -> String {
    format!(
        "{},{},{},{},{}",
        t.ReadIntervalTimeout,
        t.ReadTotalTimeoutMultiplier,
        t.ReadTotalTimeoutConstant,
        t.WriteTotalTimeoutMultiplier,
        t.WriteTotalTimeoutConstant
    )
}
fn api_result(name: &str, ok: i32) -> io::Result<()> {
    // Capture GetLastError before logging or allocating.
    let error = (ok == 0).then(io::Error::last_os_error);
    trace(|| {
        format!(
            "{name}: return={ok} error={}",
            error.as_ref().and_then(|e| e.raw_os_error()).unwrap_or(0)
        )
    });
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn error_at(stage: &str, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{stage}: {e}"))
}

fn warn(warnings: &mut Vec<String>, stage: &str, ok: i32) -> bool {
    match api_result(stage, ok) {
        Ok(()) => true,
        Err(e) => {
            warnings.push(format!("{stage}: {e}"));
            false
        }
    }
}
fn event(manual: bool) -> io::Result<OwnedHandle> {
    let h = unsafe { CreateEventW(null(), manual as i32, 0, null()) };
    let error = h.is_null().then(io::Error::last_os_error);
    trace(|| {
        format!(
            "CreateEventW(manual={}, initial=0): return={} error={}",
            manual as u8,
            !h.is_null(),
            error.as_ref().and_then(|e| e.raw_os_error()).unwrap_or(0)
        )
    });
    if let Some(e) = error {
        Err(error_at("CreateEventW", e))
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
}

pub(crate) struct WinUsb {
    port: OwnedHandle,
    read_event: OwnedHandle,
    write_event: OwnedHandle,
    previous: Option<COMMTIMEOUTS>,
    timeout_applied: bool,
}

impl WinUsb {
    pub(crate) fn open(port: &str) -> Result<(Self, String, bool), String> {
        let path = port_path(port)?;
        let mut name: Vec<u16> = path.encode_utf16().collect();
        name.push(0);
        let mut warnings = Vec::new();
        // Match pyserial's low COM DOS names and overlapped open mode.
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        let open_error = (h == INVALID_HANDLE_VALUE).then(io::Error::last_os_error);
        trace(|| {
            format!("CreateFileW({path}, access=0xc0000000, share=0, disposition=3, flags=0x40000080): return={} error={}",
            h != INVALID_HANDLE_VALUE, open_error.as_ref().and_then(|e| e.raw_os_error()).unwrap_or(0))
        });
        if let Some(e) = open_error {
            return Err(format!("USB open {port} / CreateFileW(overlapped): {e}"));
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(h) };
        let mut serial = Self {
            port: handle,
            read_event: event(true).map_err(|e| format!("USB open {port} / read {e}"))?,
            write_event: event(false).map_err(|e| format!("USB open {port} / write {e}"))?,
            previous: None,
            timeout_applied: false,
        };
        unsafe {
            warn(
                &mut warnings,
                "SetupComm(4096,4096)",
                SetupComm(h, 4096, 4096),
            );
            let mut previous = COMMTIMEOUTS::default();
            if warn(
                &mut warnings,
                "GetCommTimeouts",
                GetCommTimeouts(h, &mut previous),
            ) {
                serial.previous = Some(previous);
                trace(|| format!("GetCommTimeouts output: {}", timeout_desc(&previous)));
            }
            trace(|| format!("SetCommTimeouts input: {}", timeout_desc(&timeouts())));
            serial.timeout_applied = warn(
                &mut warnings,
                "SetCommTimeouts",
                SetCommTimeouts(h, &timeouts()),
            );
            warn(&mut warnings, "SetCommMask", SetCommMask(h, EV_ERR));
            // pyserial 3.5 constructs a zeroed DCB, calls GetCommState,
            // changes the documented fields, and uses the driver's length.
            let mut dcb = DCB::default();
            trace(|| format!("GetCommState input DCB: {}", dcb_bytes(&dcb)));
            if let Err(e) = api_result("GetCommState", GetCommState(h, &mut dcb)) {
                return Err(format!(
                    "USB open {port} / GetCommState: {e}; warnings: {}",
                    warnings.join("; ")
                ));
            }
            trace(|| format!("GetCommState output DCB: {}", dcb_bytes(&dcb)));
            let desired = configure(dcb);
            trace(|| format!("SetCommState input DCB: {}", dcb_bytes(&desired)));
            if let Err(e) = api_result(
                "SetCommState(115200 8N1 DTR+RTS)",
                SetCommState(h, &desired),
            ) {
                // The previous retained-DCB/DTR bypass was disproved by the
                // user's error 121. Do not send data on a failed open.
                return Err(format!("USB open {port} / SetCommState (115200 8N1 DTR+RTS): {e}; initial DCB {}; requested DCB {}; warnings: {}",
                    dcb_bytes(&dcb), dcb_bytes(&desired), warnings.join("; ")));
            }
            // Same best-effort purge as pyserial and Python Studio's explicit
            // reset_input_buffer; CDC drivers may not implement all purges.
            warn(
                &mut warnings,
                "PurgeComm(all)",
                PurgeComm(
                    h,
                    PURGE_TXCLEAR | PURGE_TXABORT | PURGE_RXCLEAR | PURGE_RXABORT,
                ),
            );
            warn(
                &mut warnings,
                "PurgeComm(input)",
                PurgeComm(h, PURGE_RXCLEAR | PURGE_RXABORT),
            );
        }
        let mut detail =
            format!("{path}: native Win32 / reference pyserial settings / 115200 8N1 DTR+RTS");
        if !warnings.is_empty() {
            detail.push_str(&format!("; warnings: {}", warnings.join("; ")));
        }
        // Verify real PicoRem GET_INFO on every native handle before writes.
        Ok((serial, detail, true))
    }

    // The borrowed buffer and stack OVERLAPPED must remain alive until the
    // OS finishes, including cancellation. Do not return with pending IO.
    unsafe fn finish(
        h: HANDLE,
        ov: &mut OVERLAPPED,
        ok: i32,
        limit: u32,
        stage: &str,
        is_read: bool,
    ) -> io::Result<usize> {
        let immediate_error = (ok == 0).then(io::Error::last_os_error);
        trace(|| {
            format!(
                "{stage}: return={ok} error={}",
                immediate_error
                    .as_ref()
                    .and_then(|e| e.raw_os_error())
                    .unwrap_or(0)
            )
        });
        if let Some(e) = immediate_error {
            if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error_at(stage, e));
            }
        }
        if ok == 0 {
            let wait = WaitForSingleObject(ov.hEvent, limit);
            if wait == WAIT_OBJECT_0 {
                trace(|| format!("WaitForSingleObject({stage}): signaled"));
            }
            if wait != WAIT_OBJECT_0 {
                let wait_error = if wait == WAIT_TIMEOUT {
                    None
                } else {
                    Some(error_at("WaitForSingleObject", io::Error::last_os_error()))
                };
                // Cancellation can race completion. Always drain, even when
                // CancelIoEx reports that the operation already completed.
                CancelIoEx(h, ov);
                let mut count = 0;
                let completed = GetOverlappedResult(h, ov, &mut count, 1);
                let completion_error = if completed == 0 {
                    Some(io::Error::last_os_error())
                } else {
                    None
                };
                if let Some(e) = wait_error {
                    return Err(e);
                }
                if completed != 0 {
                    return Ok(count as usize);
                }
                let e = completion_error.unwrap();
                if e.raw_os_error() == Some(ERROR_OPERATION_ABORTED as i32) {
                    return if is_read && count == 0 {
                        Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "ReadFile canceled after deadline",
                        ))
                    } else {
                        Err(io::Error::other(format!(
                            "{stage} canceled after deadline; transfer may be incomplete"
                        )))
                    };
                }
                return Err(error_at("GetOverlappedResult after cancellation", e));
            }
        }
        let mut count = 0;
        let result = api_result(
            &format!("{stage}/GetOverlappedResult"),
            GetOverlappedResult(h, ov, &mut count, 1),
        );
        trace(|| format!("{stage} completed bytes: {count}"));
        result.map_err(|e| error_at(&format!("{stage}/GetOverlappedResult"), e))?;
        Ok(count as usize)
    }
}

impl Read for WinUsb {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let h = self.port.as_raw_handle();
        let event = self.read_event.as_raw_handle();
        unsafe {
            api_result("ResetEvent(read)", ResetEvent(event))
                .map_err(|e| error_at("ResetEvent(read)", e))?;
            let mut flags = 0;
            let mut stat = COMSTAT::default();
            api_result("ClearCommError", ClearCommError(h, &mut flags, &mut stat))
                .map_err(|e| error_at("ClearCommError", e))?;
            trace(|| {
                format!(
                    "ClearCommError output: flags={flags:#x} queued={}",
                    stat.cbInQue
                )
            });
            let mut count = data.len().min(u32::MAX as usize) as u32;
            // If driver rejected timeouts, only request queued bytes instead
            // of waiting indefinitely for an entire read buffer to fill.
            if !self.timeout_applied {
                count = count.min(stat.cbInQue);
                if count == 0 {
                    std::thread::sleep(Duration::from_millis(50));
                    return Ok(0);
                }
            }
            let mut ov = OVERLAPPED {
                hEvent: event,
                ..Default::default()
            };
            let mut immediate = 0;
            let ok = ReadFile(h, data.as_mut_ptr(), count, &mut immediate, &mut ov);
            let result = Self::finish(h, &mut ov, ok, 250, "ReadFile", true);
            if let Ok(n) = result.as_ref() {
                trace(|| format!("ReadFile data: {}", hex(&data[..*n])));
            }
            result
        }
    }
}

impl Write for WinUsb {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let h = self.port.as_raw_handle();
        let event = self.write_event.as_raw_handle();
        unsafe {
            let mut ov = OVERLAPPED {
                hEvent: event,
                ..Default::default()
            };
            let mut immediate = 0;
            trace(|| format!("WriteFile input: {}", hex(data)));
            let ok = WriteFile(
                h,
                data.as_ptr(),
                data.len().min(u32::MAX as usize) as u32,
                &mut immediate,
                &mut ov,
            );
            Self::finish(h, &mut ov, ok, 2200, "WriteFile", false)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for WinUsb {
    fn drop(&mut self) {
        if let Some(previous) = &self.previous {
            unsafe {
                let _ = api_result(
                    "SetCommTimeouts(restore)",
                    SetCommTimeouts(self.port.as_raw_handle(), previous),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pyserial_com_names() {
        assert_eq!(port_path("com4").unwrap(), "COM4");
        assert_eq!(port_path("COM8").unwrap(), "COM8");
        assert_eq!(port_path("COM9").unwrap(), r"\\.\COM9");
        assert_eq!(port_path(r"\\.\COM42").unwrap(), r"\\.\COM42");
        assert!(port_path("C:\\test").is_err());
    }
    #[test]
    fn dcb_wire_bytes_for_reported_initial_state() {
        let dcb = DCB {
            DCBlength: 28,
            BaudRate: 115200,
            _bitfield: 1,
            ByteSize: 8,
            ..Default::default()
        };
        assert_eq!(
            dcb_bytes(&dcb),
            "1c00000000c201000100000000000000000008000000000000000000"
        );
        let desired = configure(dcb);
        assert_eq!(desired._bitfield, 0x1011);
        assert_eq!(
            dcb_bytes(&desired),
            "1c00000000c201001110000000000000000008000011130000000000"
        );
    }
    #[test]
    fn pyserial_line_state_and_timeouts() {
        let dcb = configure(DCB {
            DCBlength: std::mem::size_of::<DCB>() as u32,
            _bitfield: 0x7fff,
            ..Default::default()
        });
        assert_eq!(dcb.DCBlength, 28);
        assert_eq!(dcb.BaudRate, 115200);
        assert_eq!((dcb.ByteSize, dcb.Parity, dcb.StopBits), (8, 0, 0));
        assert_eq!(dcb._bitfield, 1 | (1 << 4) | (1 << 12) | (3 << 6));
        assert_eq!((dcb.XonChar, dcb.XoffChar), (17, 19));
        let t = timeouts();
        assert_eq!(
            (
                t.ReadIntervalTimeout,
                t.ReadTotalTimeoutMultiplier,
                t.ReadTotalTimeoutConstant,
                t.WriteTotalTimeoutMultiplier,
                t.WriteTotalTimeoutConstant
            ),
            (0, 0, 50, 0, 2000)
        );
    }
}
