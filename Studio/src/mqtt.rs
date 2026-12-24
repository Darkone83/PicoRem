//! MQTT profile records (PDP3/4 route 5), matching RP2040 r0.22.1 and
//! Modem v1.7. Credentials never form part of a catalog/profile record.
use crate::{catalog::Model, u16le, Result};
use serde_json::{json, Value};

pub const ROUTE: u16 = 5;
pub const CAP: u32 = 0x0100_0000;
pub const FEATURE: u32 = 0x0000_4000;
pub const SOURCE: &str = "picorem-mqtt";
pub const CATEGORY: &str = "MQTT";
pub const SLOTS: u8 = 4;
pub const MAX_TOPIC: usize = 160;
pub const MAX_PAYLOAD: usize = 768;
pub const MAX_PART: usize = 121;

fn wire_text(s: &str, topic: bool) -> bool {
    s.chars().all(|c| {
        let n = c as u32;
        !c.is_control() && !(0xfdd0..=0xfdef).contains(&n) && (n & 0xffff) < 0xfffe
            && (!topic || (c != '+' && c != '#'))
    })
}
pub fn host_valid(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}
pub fn valid(b: &[u8]) -> bool {
    if b.len() < 8 || b[0] != 1 || b[1] >= SLOTS || b[2] > 1 || b[3] > 1 { return false; }
    let t = u16le(b, 4) as usize;
    let d = u16le(b, 6) as usize;
    (1..=MAX_TOPIC).contains(&t) && d <= MAX_PAYLOAD && b.len() == 8 + t + d
        && std::str::from_utf8(&b[8..8+t]).is_ok_and(|s| wire_text(s, true))
}
pub fn hex(b: &[u8]) -> String { b.iter().map(|v| format!("{v:02x}")).collect() }
pub fn parse_hex(s: &str) -> Result<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if s.len() > MAX_PAYLOAD*2 || s.len()%2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("MQTT binary payload must contain 0–768 bytes of hexadecimal".into());
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i+2],16).map_err(|_| "Invalid hex".into())).collect()
}
pub fn publish(slot: u8, qos: u8, retain: bool, topic: &str, payload: &[u8]) -> Result<Vec<u8>> {
    if slot >= SLOTS || qos > 1 || !(1..=MAX_TOPIC).contains(&topic.len())
        || payload.len() > MAX_PAYLOAD || !wire_text(topic, true) {
        return Err("MQTT requires slot 1–4, QoS 0/1, a valid 1–160 byte topic (no wildcards/control characters), and 0–768 payload bytes".into());
    }
    let mut b = vec![1,slot,qos,retain as u8];
    b.extend((topic.len() as u16).to_le_bytes());
    b.extend((payload.len() as u16).to_le_bytes());
    b.extend(topic.as_bytes());
    b.extend(payload);
    Ok(b)
}
pub fn encode(v: &Value) -> Result<Vec<u8>> {
    if v["kind"] != "mqtt" { return Err("Not an MQTT command".into()); }
    // Only command fields are serialized to firmware; do not accept broker
    // configuration/credentials masquerading as a publish record.
    let allowed = ["kind","id","name","broker_slot","qos","retain","topic","data_hex"];
    if !v.as_object().is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str()))) {
        return Err("Unexpected MQTT command fields; broker login is configured separately".into());
    }
    let slot = v["broker_slot"].as_u64().filter(|n| *n < SLOTS as u64).ok_or("Invalid broker slot")? as u8;
    let qos = v["qos"].as_u64().filter(|n| *n <= 1).ok_or("Invalid QoS")? as u8;
    let retain = v["retain"].as_bool().ok_or("Invalid retain flag")?;
    let topic = v["topic"].as_str().ok_or("Missing MQTT topic")?;
    let data = parse_hex(v["data_hex"].as_str().ok_or("Missing MQTT payload")?)?;
    publish(slot, qos, retain, topic, &data)
}
pub fn record(name: &str, id: &str, b: &[u8]) -> Result<Value> {
    if !valid(b) { return Err("Invalid MQTT publish record".into()); }
    let t = u16le(b,4) as usize;
    Ok(json!({"kind":"mqtt","name":name,"id":id,"broker_slot":b[1],
        "qos":b[2],"retain":b[3]!=0,"topic":std::str::from_utf8(&b[8..8+t]).unwrap(),
        "data_hex":hex(&b[8+t..])}))
}
pub fn model(brand: &str, name: &str, command: Value) -> Result<Model> {
    let (brand,name) = (brand.trim(),name.trim());
    if brand.is_empty() || name.is_empty() || brand.chars().count()>100 || name.chars().count()>100 {
        return Err("Enter manufacturer and device name (1–100 characters each)".into());
    }
    crate::interop::validate_command(&command)?;
    encode(&command)?;
    Ok(Model { brand:brand.into(), model:name.into(), category:CATEGORY.into(), source:SOURCE.into(),
        path:format!("mqtt/{}",uuid::Uuid::new_v4()), commands:vec![command],
        original:json!({"transport":"mqtt","revision":"User-defined topic and payload"}) })
}

/// Ephemeral body, intentionally not serializable or Debug. Best-effort
/// clearing of owned bytes; the existing PRM transport has transient copies.
pub struct BrokerBody(Vec<u8>);
impl BrokerBody {
    pub fn bytes(&self) -> &[u8] { &self.0 }
}
impl Drop for BrokerBody {
    fn drop(&mut self) { self.0.fill(0); }
}
pub fn broker(slot: u8, flags: u8, host: &str, port: u16, user: &str, password: &str) -> Result<BrokerBody> {
    if slot>=SLOTS || flags & !7 != 0 || port==0 || !host_valid(host)
        || user.len()>64 || password.len()>128 || !wire_text(user,false) || password.contains('\0')
        || (flags&4!=0 && flags&1==0) || flags&3==3 || (!password.is_empty() && user.is_empty())
        || ((!user.is_empty() || !password.is_empty()) && flags&3==0) {
        return Err("Invalid broker settings. Use host/IPv4 (no URI), nonzero port, valid login and TLS or explicit plaintext login consent.".into());
    }
    let mut b=vec![1,slot,flags];
    b.extend(port.to_le_bytes());
    b.extend([host.len() as u8,user.len() as u8,password.len() as u8]);
    b.extend(host.as_bytes()); b.extend(user.as_bytes()); b.extend(password.as_bytes());
    Ok(BrokerBody(b))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerMeta {
    pub slot: u8, pub present: bool, pub flags: u8, pub auth: bool, pub port: u16, pub host: String,
}
impl BrokerMeta {
    pub fn decode(slot: u8,b: &[u8]) -> Result<Self> {
        if slot>=SLOTS || b.len()<7 || b[0]!=slot || b[1]>1 || b[2]&!7!=0 || b[3]>1
            || b.len()!=7+b[6] as usize { return Err("Invalid broker metadata".into()); }
        let host=std::str::from_utf8(&b[7..]).map_err(|_| "Invalid broker host")?;
        let port=u16le(b,4);
        if (b[1]==0 && b[2..].iter().any(|&x|x!=0)) ||
           (b[1]==1 && (!host_valid(host) || port==0 || (b[2]&4!=0 && b[2]&1==0) || b[2]&3==3
             || (b[3]!=0 && b[2]&3==0))) {
            return Err("Invalid broker metadata".into());
        }
        Ok(Self{slot,present:b[1]!=0,flags:b[2],auth:b[3]!=0,port,host:host.into()})
    }
    pub fn matches(&self, body:&BrokerBody) -> bool {
        let b=body.bytes();
        self.present && self.slot==b[1] && self.flags==b[2] && self.port==u16le(b,3)
            && self.auth==(b[6]!=0 || b[7]!=0) && self.host.as_bytes()==&b[8..8+b[5] as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_roundtrip() {
        let b=publish(3,1,true,"room/灯",&[0,255,32]).unwrap();
        assert_eq!(&b[..8],&[1,3,1,1,8,0,3,0]);
        assert_eq!(encode(&record("Light","test",&b).unwrap()).unwrap(),b);
        assert!(publish(0,0,false,"x",&[]).is_ok());
        assert!(publish(3,1,false,&"x".repeat(160),&[0;768]).is_ok());
        assert!(publish(0,0,false,"a/#",&[]).is_err());
        assert!(publish(0,0,false,"a\u{ffff}",&[]).is_err());
        assert!(publish(0,0,false,"a\u{7f}",&[]).is_err());
        assert!(publish(4,0,false,"a",&[]).is_err());
        assert!(publish(0,2,false,"a",&[]).is_err());
        assert!(publish(0,0,false,"a",&[0;769]).is_err());
        let mut bad=b.clone();bad[4]=255;assert!(!valid(&bad));
    }
    #[test]
    fn provision_metadata_no_secret() {
        assert!(broker(0,0,"localhost",1883,"u","pw").is_err());
        assert!(broker(0,4,"localhost",8883,"","").is_err());
        let b=broker(0,1,"broker",8883,"u","pw").unwrap();
        assert_eq!(b.bytes(), &[1,0,1,0xb3,0x22,6,1,2,b'b',b'r',b'o',b'k',b'e',b'r',b'u',b'p',b'w']);
        let m=BrokerMeta::decode(0,&[0,1,1,1,0xb3,0x22,6,b'b',b'r',b'o',b'k',b'e',b'r']).unwrap();
        assert!(m.matches(&b));
        assert!(BrokerMeta::decode(1,&[0,0,0,0,0,0,0]).is_err());
    }
}
