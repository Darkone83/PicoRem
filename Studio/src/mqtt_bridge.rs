//! USB-only MQTT provisioning and explicit test. The ESP32-S3 owns all
//! network and MQTT operations. Existing transports are not modified.
use crate::{mqtt::{self, BrokerBody, BrokerMeta}, protocol::Client, u16le, u32le, Result};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
const BEGIN:u8=74; const PART:u8=75; const COMMIT:u8=76; const STATUS:u8=77;
const CANCEL:u8=78; const INFO:u8=79; const CLEAR:u8=80;

fn status(c:&mut Client)->Result<Vec<u8>> {
    let b=c.request(62,&[])?;
    if b.len()<28 || b[6]>128 || b.len()!=28+b[6] as usize ||
        b[..4].iter().any(|n|*n>1) || b[7]>1 || b[8]>6 || b[10]>2 || b[11]>8 || b[12]>8 ||
        b[13]>6 || b[26]>4 || b[27]!=0 {
        return Err("Invalid MQTT bridge status".into());
    }
    Ok(b)
}
fn ready(c:&mut Client)->Result<Vec<u8>> {
    let end=Instant::now()+Duration::from_secs(8);
    loop {
        let b=status(c)?;
        if b[..4]==[1,1,0,0] && b[7]==0 {return Ok(b);}
        if b[7]!=0 || Instant::now()>=end {return Err("Modem bridge not ready; inspect PicoRem".into());}
        std::thread::sleep(Duration::from_millis(80));
    }
}
fn request(c:&mut Client,op:u8,payload:&[u8])->Result<Vec<u8>> {
    ready(c)?;
    let mut p=vec![op];p.extend(payload);
    let response=c.request(61,&p);p.fill(0);
    let ack=response?;
    if ack.len()!=1 {return Err("Invalid bridge acknowledgement".into());}
    let end=Instant::now()+Duration::from_secs(8);
    loop {
        let b=status(c)?;
        if b[2]==0 && b[4]==ack[0] && b[5]==op && b[6]>=14 {
            let r=&b[28..];
            if r[0]!=0 {return Err(format!("Modem rejected operation (result {}, native {:08X})",r[0],u32le(r,10)));}
            if op==24 {
                if r.len()<15 || r.get(14)!=payload.first(){return Err("Uncorrelated MQTT extension response".into());}
                return Ok(r[15..].to_vec());
            }
            if r.len()!=14 {return Err("Invalid legacy bridge response".into());}
            return Ok(vec![]);
        }
        if b[7]!=0 || Instant::now()>=end {return Err("No correlated modem response; inspect before retrying".into());}
        std::thread::sleep(Duration::from_millis(80));
    }
}
fn ext(c:&mut Client,op:u8,p:&[u8])->Result<Vec<u8>>{
    let mut b=vec![op];b.extend(p);
    let r=request(c,24,&b);b.fill(0);r
}
fn empty(r:Vec<u8>)->Result<()>{
    if r.is_empty(){Ok(())}else{Err("Unexpected modem response body".into())}
}
fn close(c:&mut Client)->Result<()> {
    let end=Instant::now()+Duration::from_secs(8);
    loop {
        if status(c)?[2]==0 {return empty(c.request(63,&[])?);}
        if Instant::now()>=end{return Err("Bridge close timeout".into());}
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn session<T>(c:&mut Client,f:impl FnOnce(&mut Client)->Result<T>)->Result<T>{
    if !c.is_usb(){return Err("MQTT broker provisioning and tests require local USB".into());}
    if c.info()?.caps & mqtt::CAP==0 {return Err("MQTT requires RP2040 r0.22.1 or newer".into());}
    if let Err(e)=c.request(60,&[]).and_then(empty) {
        return Err(format!("MQTT USB bridge open not confirmed: {e}. Inspect before retrying."));
    }
    let r=(||{
        let b=ready(c)?;
        if b[9]&32==0{return Err("Modem bridge connection commands unavailable".into());}
        if b[10]!=1 {empty(request(c,3,&[1])?)?;}
        let i=ext(c,1,&[])?;
        if i.len()!=18 || i[0]!=1 || u32le(&i,2)&mqtt::FEATURE==0 {
            return Err("MQTT requires Modem v1.7 / ABI 1.4 with MQTT capability".into());
        }
        f(c)
    })();
    match (r,close(c)){
        (Ok(v),Ok(()))=>Ok(v),
        (Err(e),Ok(()))=>Err(e),
        (Err(e),Err(k))=>Err(format!("{e}; bridge close not verified: {k}")),
        (Ok(_),Err(e))=>Err(format!("Operation returned successfully, but bridge close not verified: {e}. Inspect before retrying.")),
    }
}
fn metadata(c:&mut Client,slot:u8)->Result<BrokerMeta>{
    if slot>=mqtt::SLOTS{return Err("Invalid MQTT slot".into());}
    BrokerMeta::decode(slot,&ext(c,INFO,&[slot])?)
}
pub fn read(c:&mut Client)->Result<Vec<BrokerMeta>>{
    session(c,|c|(0..mqtt::SLOTS).map(|s|metadata(c,s)).collect())
}
#[derive(Debug,PartialEq,Eq)]
struct Reply{state:u8,reason:u8,have:usize}
fn decode_reply(b:&[u8],token:u32,kind:u8,total:usize)->Result<Reply>{
    if b.len()!=12 || u32le(b,0)!=token || b[4]!=kind || !(1..=10).contains(&b[5]) ||
        b[6]>14 || b[7]!=0 || u16le(b,10) as usize!=total || u16le(b,8) as usize>total{
        return Err("Invalid MQTT transaction reply".into());
    }
    Ok(Reply{state:b[5],reason:b[6],have:u16le(b,8) as usize})
}
fn reason(n:u8)->&'static str{
    ["none","data","broker missing","storage","Wi-Fi","clock","certificate trust","resources","connect",
     "authentication","publish","timeout","cancel","shutdown","cleanup"].get(n as usize).copied().unwrap_or("unknown")
}
fn result_message(r:&Reply,kind:u8,qos:u8)->Result<String>{
    let msg=match (kind,r.state,qos){
        (1,3,_)=>"Broker configured",
        (2,4,0)=>"QoS 0 submitted by modem; broker receipt and equipment response unverified",
        (2,5,1)=>"QoS 1 acknowledged by broker; equipment response unverified",
        (_,8,_)=>return Err(format!("MQTT outcome uncertain ({}); do NOT automatically resend",reason(r.reason))),
        (_,6|7|9|10,_)=>return Err(format!("MQTT terminal state {} ({})",r.state,reason(r.reason))),
        _=>return Err("Unexpected MQTT terminal state; verify before retrying".into()),
    };
    Ok(if r.reason==0{msg.into()}else{format!("{msg}; modem reported {}",reason(r.reason))})
}
/// One commit per intentional action. A missing commit reply is never
/// treated as permission to replay; best-effort cancellation can only stop
/// unsent work. Closure allows the same lifecycle to be tested without USB.
fn transaction(mut send:impl FnMut(u8,&[u8])->Result<Vec<u8>>,token:u32,kind:u8,body:&[u8])->Result<String>{
    let total=body.len();
    let id=token.to_le_bytes();
    let mut begun=false;
    let mut committed=false;
    let mut terminal=false;
    let result=(||{
        let mut b=id.to_vec();b.push(kind);b.extend((total as u16).to_le_bytes());
        begun=true;
        let deadline=Instant::now()+Duration::from_secs(15);
        let r=decode_reply(&send(BEGIN,&b)?,token,kind,total)?;
        if r.state!=1 || r.have!=0{return Err("MQTT BEGIN did not reserve an empty staging buffer".into());}
        let mut have=0;
        for p in body.chunks(mqtt::MAX_PART){
            if Instant::now()>=deadline{return Err("MQTT staging deadline expired".into());}
            let mut b=id.to_vec();b.extend((have as u16).to_le_bytes());b.extend(p);
            let response=send(PART,&b);b.fill(0);
            have+=p.len();
            let r=decode_reply(&response?,token,kind,total)?;
            if r.state!=1 || r.have!=have{return Err("MQTT part acknowledgement mismatch".into());}
        }
        if Instant::now()>=deadline{return Err("MQTT staging deadline expired before commit".into());}
        committed=true;
        let mut r=decode_reply(&send(COMMIT,&id)?,token,kind,total)?;
        let end=Instant::now()+Duration::from_secs(25);
        loop {
            if r.have!=total{return Err("Incomplete MQTT commit/status acknowledgement".into());}
            if r.state>=3 {terminal=true;return result_message(&r,kind,if kind==2{body[2]}else{0});}
            if r.state!=2 || Instant::now()>=end{return Err("MQTT commit/status did not reach a terminal state".into());}
            std::thread::sleep(Duration::from_millis(180));
            r=decode_reply(&send(STATUS,&id)?,token,kind,total)?;
        }
    })();
    if result.is_err() && begun && !terminal {
        // No repeated COMMIT, even if BUSY. A later user action gets a new
        // token after the previous outcome is inspected.
        let _=send(CANCEL,&id);
        if committed {return result.map_err(|e|format!("{e}; outcome may be uncertain. Inspect broker/equipment before retrying."));}
    }
    result
}
fn token()->u32{
    u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()).max(1)
}
pub fn configure(c:&mut Client,body:BrokerBody)->Result<(Vec<BrokerMeta>,String)>{
    session(c,|c|{
        let msg=transaction(|op,p|ext(c,op,p),token(),1,body.bytes())?;
        let m=metadata(c,body.bytes()[1]).map_err(|e|format!("Configuration committed, readback unavailable: {e}"))?;
        if !m.matches(&body){return Err("Configuration reported committed, but metadata differs; refresh before retrying".into());}
        Ok((vec![m],format!("{msg}; broker metadata verified (login secret is not readable)")))
    })
}
pub fn clear(c:&mut Client,slot:u8)->Result<(Vec<BrokerMeta>,String)>{
    if slot>=mqtt::SLOTS{return Err("Invalid MQTT slot".into());}
    session(c,|c|{
        empty(ext(c,CLEAR,&[slot])?)?;
        let m=metadata(c,slot).map_err(|e|format!("Broker clear acknowledged, readback unavailable: {e}"))?;
        if m.present{return Err("Broker removal not verified".into());}
        Ok((vec![m],format!("Broker slot {} cleared and verified",slot+1)))
    })
}
fn clock(c:&mut Client)->Result<()>{
    let utc=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"Invalid PC UTC clock")?.as_secs();
    if !(1577836800..=4102444800).contains(&utc){return Err("Correct the PC clock before setting modem UTC".into());}
    empty(ext(c,3,&utc.to_le_bytes())?)
}
pub fn set_clock(c:&mut Client)->Result<String>{
    session(c,|c|{clock(c)?;Ok("Modem UTC set from PC clock; verify your PC clock is accurate".into())})
}
pub fn private_ca(c:&mut Client,pem:Option<Vec<u8>>)->Result<String>{
    if let Some(b)=&pem{
        if b.is_empty() || b.len()>4096 || b.contains(&0) || !std::str::from_utf8(b).is_ok_and(|s|s.contains("-----BEGIN CERTIFICATE-----") && s.contains("-----END CERTIFICATE-----") && !s.contains("PRIVATE KEY")) {
            return Err("Select a PEM CA certificate (1–4096 bytes; no private key)".into());
        }
    }
    session(c,|c|{
        if let Some(b)=pem{
            empty(ext(c,30,&(b.len() as u16).to_le_bytes())?)?;
            for (i,p) in b.chunks(125).enumerate(){
                let mut part=((i*125) as u16).to_le_bytes().to_vec();part.extend(p);
                empty(ext(c,31,&part)?)?;
            }
            empty(ext(c,32,&[])?)?;
            Ok("Private CA accepted by modem (RAM only; lost after reset)".into())
        }else{
            empty(ext(c,33,&[])?)?;
            Ok("RAM-only private CA removed from modem".into())
        }
    })
}
/// Optional explicit test join to the SAME saved SSID. The firmware's
/// established join path may replace its saved password after verification.
/// Never read credentials from the device or implicitly change the network.
pub struct TestJoin { pub ssid:String, pub password:String }
impl Drop for TestJoin {
    fn drop(&mut self){let mut b=std::mem::take(&mut self.password).into_bytes();b.fill(0);}
}
fn join_saved(c:&mut Client,j:&TestJoin,attempted:&mut bool)->Result<()>{
    let ssid=j.ssid.as_bytes();let password=j.password.as_bytes();
    let saved=c.request(65,&[0])?;
    if saved.len()<2 || saved[0]==0 || saved[0]>32 || saved.len()!=2+saved[0] as usize || saved[1]!=1 || &saved[2..]!=ssid{
        return Err("Test join requires the exact saved SSID. Use Wi-Fi setup first.".into());
    }
    if ssid.contains(&0) || password.contains(&0) || (!password.is_empty() && !(8..=63).contains(&password.len())){
        return Err("Invalid Wi-Fi test login".into());
    }
    let mut data=vec![ssid.len() as u8,password.len() as u8];data.extend(ssid);data.extend(password);
    *attempted=true;
    let res=request(c,11,&data);data.fill(0);empty(res?)?;
    let end=Instant::now()+Duration::from_secs(42);
    loop{
        let b=status(c)?;
        if b[11]==8 {
            let s=c.request(65,&[0])?;
            if s.len()==2+ssid.len() && s[0] as usize==ssid.len() && s[1]==1 && &s[2..]==ssid{return Ok(());}
        }
        if b[7]!=0 || b[11]==5 || Instant::now()>=end{return Err("Saved-network test join not verified".into());}
        std::thread::sleep(Duration::from_millis(300));
    }
}
/// One-shot test. No Wi-Fi credentials are read or changed implicitly.
pub fn test(c:&mut Client,body:&[u8],join:Option<TestJoin>)->Result<String>{
    if !mqtt::valid(body){return Err("Invalid MQTT test record".into());}
    session(c,|c|{
        let m=metadata(c,body[1])?;
        if !m.present{return Err("Configure this broker slot first".into());}
        let joined=status(c)?[11]==8;
        let mut attempted=false;
        let r=(||{
            if !joined {
                let j=join.as_ref().ok_or("Modem Wi-Fi is not joined in this USB session. Use explicit saved-network test join, or install the command and test on PicoRem.")?;
                join_saved(c,j,&mut attempted)?;
            }
            if m.flags&1!=0 {clock(c)?;}
            transaction(|op,p|ext(c,op,p),token(),2,body)
        })();
        // Only stop Wi-Fi when the user explicitly requested a test join,
        // not an existing radio connection. Session close releases lease.
        if attempted{
            let off=request(c,8,&[]).and_then(empty);
            return match (r,off){
                (Ok(msg),Ok(()))=>Ok(msg),
                (Ok(msg),Err(e))=>Err(format!("{msg}; Wi-Fi shutdown not verified: {e}. Do not resend automatically.")),
                (Err(e),Ok(()))=>Err(e),
                (Err(e),Err(k))=>Err(format!("{e}; Wi-Fi shutdown not verified: {k}")),
            };
        }
        r
    })
}
#[cfg(test)]
mod tests{
    use super::*;
    fn reply(t:u32,k:u8,state:u8,have:usize,total:usize)->Vec<u8>{
        let mut b=t.to_le_bytes().to_vec();b.extend([k,state,0,0]);b.extend((have as u16).to_le_bytes());b.extend((total as u16).to_le_bytes());b
    }
    #[test]
    fn chunk_and_commit_once(){
        let body=mqtt::publish(0,1,false,"test",&[0;768]).unwrap();
        let mut ops=vec![];let mut have=0;
        let result=transaction(|op,p|{ops.push(op);assert_eq!(u32le(p,0),9);
            let state=match op{BEGIN=>{assert_eq!(u16le(p,5) as usize,body.len());1},PART=>{assert_eq!(u16le(p,4) as usize,have);assert!(p.len()<=127);have+=p.len()-6;1},COMMIT=>2,STATUS=>5,_=>panic!("unexpected op")};
            Ok(reply(9,2,state,have,body.len()))
        },9,2,&body).unwrap();
        assert!(result.contains("acknowledged"));assert_eq!(have,body.len());assert_eq!(ops.iter().filter(|&&x|x==COMMIT).count(),1);
    }
    #[test]
    fn lost_commit_no_replay(){
        let body=mqtt::publish(0,0,false,"t",&[]).unwrap();let mut ops=vec![];
        let err=transaction(|op,_|{ops.push(op);match op{
            BEGIN=>Ok(reply(1,2,1,0,body.len())),PART=>Ok(reply(1,2,1,body.len(),body.len())),COMMIT=>Err("lost".into()),CANCEL=>Ok(vec![]),_=>panic!()
        }},1,2,&body).unwrap_err();
        assert_eq!(ops,vec![BEGIN,PART,COMMIT,CANCEL]);assert!(err.contains("uncertain"));
    }
    #[test]
    fn wrong_token_never_commits(){
        let body=mqtt::publish(0,0,false,"t",&[]).unwrap();let mut ops=vec![];
        assert!(transaction(|op,_|{ops.push(op);Ok(reply(2,2,1,0,body.len()))},1,2,&body).is_err());
        assert_eq!(ops,vec![BEGIN,CANCEL]);
    }
}
