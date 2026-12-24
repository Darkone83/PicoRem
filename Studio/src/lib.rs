pub mod appearance;
pub mod backup;
pub mod ble_hid;
pub mod catalog;
pub mod catalog_db;
pub mod command_manager;
pub mod designer_tools;
pub mod device;
pub mod discovery;
pub mod firmware_update;
pub mod hybrid_layout;
pub mod interop;
pub mod ir;
pub mod jp1;
pub mod layout;
pub mod learned;
pub mod maintenance;
pub mod mqtt;
pub mod mqtt_bridge;
pub mod native_backup;
pub mod profile_review;
pub mod protocol;
pub mod recovery;
pub mod simulation;
pub mod source_metadata;
pub mod sources;
pub mod studio_tools;
pub mod svg_icon;
#[cfg(windows)]
mod win_usb;
pub mod wireless;
pub mod workspace;
pub type Result<T> = std::result::Result<T, String>;
pub fn u16le(b: &[u8], n: usize) -> u16 {
    u16::from_le_bytes([b[n], b[n + 1]])
}
pub fn u32le(b: &[u8], n: usize) -> u32 {
    u32::from_le_bytes([b[n], b[n + 1], b[n + 2], b[n + 3]])
}
pub fn put16(b: &mut Vec<u8>, n: u16) {
    b.extend(n.to_le_bytes());
}
pub fn put32(b: &mut Vec<u8>, n: u32) {
    b.extend(n.to_le_bytes());
}
pub fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|x| *x == 0).next().unwrap_or_default()).into_owned()
}
pub fn err<T>(s: &str) -> Result<T> {
    Err(s.into())
}
