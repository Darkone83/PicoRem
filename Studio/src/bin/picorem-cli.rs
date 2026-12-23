//! Native console counterpart to Python Studio's read-only CLI.
//! Deliberately use Client::open and device::inspect, not a separate USB driver.
use picorem_studio::{
    device, interop,
    protocol::{Client, Endpoint},
    Result,
};
use serde_json::{json, Value};
use std::{io::Read, path::Path};

fn ports() -> Result<Value> {
    let mut ports = serialport::available_ports().map_err(|e| e.to_string())?;
    ports.sort_by_key(|p|(!matches!(&p.port_type,serialport::SerialPortType::UsbPort(u) if u.vid==0xcafe && u.pid==0x4001),p.port_name.clone()));
    Ok(json!(ports.into_iter().map(|p|match p.port_type {
        serialport::SerialPortType::UsbPort(u)=>json!({"port":p.port_name,"description":u.product.or(u.manufacturer).unwrap_or_else(||"USB serial".into()),"vid":u.vid,"pid":u.pid,"serial":u.serial_number,"likely_picorem":u.vid==0xcafe && u.pid==0x4001}),
        t=>json!({"port":p.port_name,"description":format!("{t:?}"),"vid":null,"pid":null,"serial":null,"likely_picorem":false})
    }).collect::<Vec<_>>()))
}
fn inspect(ep: Endpoint) -> Result<Value> {
    let mut c = Client::open(ep)?;
    let i = device::inspect(&mut c)?;
    // The shared inspection has already passed the GET_INFO gate. Read the
    // remaining raw metadata for compatibility with Python's JSON CLI.
    use picorem_studio::{u16le, u32le};
    let raw = c.request(1, &[])?;
    if raw.len() != 32
        || u16le(&raw, 0) != 1
        || u16le(&raw, 12) != 1
        || u16le(&raw, 14) != 1
        || format!("{}.{}.{}", u16le(&raw, 6), u16le(&raw, 8), u16le(&raw, 10)) != i.info.version
        || u32le(&raw, 16) != i.info.caps
        || u32le(&raw, 20) != 16777216
        || u32le(&raw, 24) != 270336
        || !(2..=4096).contains(&u32le(&raw, 28))
    {
        return Err("Device info changed during inspection".into());
    }
    let partitions = c.request(2, &[])?;
    let status = c.request(12, &[])?;
    device::partition_report(&partitions, &status)?;
    let names = ["APP", "ASSETS", "IRDB", "LEARNED", "CONFIG"];
    let mut v = json!({"info":{"firmware":i.info.version,"hardware":format!("{}.{}",u16le(&raw,2),u16le(&raw,4)),"capabilities":i.info.caps,"flash_bytes":u32le(&raw,20),"sram_bytes":u32le(&raw,24),"schema":1,"wire_version":1,"layout_version":1,"max_payload":u32le(&raw,28)},
        "partitions":partitions[4..].chunks_exact(12).map(|p|json!({"id":p[0],"name":names[p[0] as usize-1],"policy":p[1],"validity":u16le(p,2),"offset":u32le(p,4),"size":u32le(p,8)})).collect::<Vec<_>>(),
        "status":{"uptime_ms":u32le(&status,0),"valid_requests":u32le(&status,4),"crc_errors":u32le(&status,8),"format_errors":u32le(&status,12),"partial_timeouts":u32le(&status,16),"flags":u32le(&status,20)},"report":i.report});
    if let Some(p) = i.profile {
        v["profile"] = json!({"generation":p.generation,"crc":p.crc,"size":p.size,"count":p.count,"flags":p.flags,"valid":p.flags&1!=0,"name":p.name,"available":p.available(),"persistent":p.persistent(),"uploading":p.uploading()});
    }
    if let Some(d) = i.directory {
        v["profiles"] = json!({"count":d.entries.len(),"capacity":d.capacity,"selected":d.selected,"entries":d.entries.into_iter().map(|e|json!({"slot":e.slot,"kind":e.kind,"count":e.count,"generation":e.generation,"crc":e.crc,"size":e.size,"identity":e.identity.iter().map(|b|format!("{b:02x}")).collect::<String>(),"name":e.name,"active":e.active})).collect::<Vec<_>>()});
    }
    if i.battery.is_some() {
        let raw = c.request(32, &[])?;
        let b = device::BatteryState::decode(&raw)?;
        v["battery"] = json!({"adc_raw":b.raw,"voltage_mv":b.mv,"estimate_percent":b.percent,"adc_ok":b.mv.is_some(),"fitted_confirmed":b.fitted,"charger_pins_valid":b.charger_valid,"flash_match":raw[7]&8!=0,"usb_present":b.usb,"charging":b.charging,"standby":b.standby,"raw_pins":raw[6]});
    }
    if let Some(p) = i.power {
        v["power"] = json!({"prefs":{"brightness":p.policy.brightness,"dim_seconds":p.policy.dim,"sleep_seconds":p.policy.sleep,"dormant_seconds":p.policy.idle},"generation":p.generation,"persistent":p.persistent,"dirty":p.dirty,"stage":p.stage});
    }
    if let Some(r) = i.runtime {
        v["runtime"] = json!({"fixed":r.fixed,"available":r.available,"stage":r.stage,"bridge":r.bridge,"wifi":r.wifi,"ble":r.ble,"saved_wifi":r.saved_wifi,"route_busy":r.route_busy,"current_hz":r.current_hz,"boot_hz":r.boot_hz});
    }
    Ok(v)
}
fn read(path: &str, max: usize) -> Result<Vec<u8>> {
    let f = std::fs::File::open(Path::new(path)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err("File exceeds resource limit".into());
    }
    Ok(bytes)
}
fn run(args: &[String]) -> Result<Value> {
    match args {
        [cmd] if cmd=="ports"=>ports(),
        [cmd,port] if cmd=="inspect"=>{
            if let Some(ip)=port.strip_prefix("wifi://") {
                let key=std::env::var("PICOREM_STUDIO_CODE").map_err(|_|"Set PICOREM_STUDIO_CODE to the current eight-character Studio code before Wi-Fi inspection")?;
                inspect(Endpoint::Wifi{ip:ip.to_owned(),key})
            } else {inspect(Endpoint::Usb(port.clone()))}
        },
        [cmd,file] if cmd=="validate-staging"=>{
            let b=read(file,interop::STAGING_CAPACITY)?;let q=interop::Queue::decode(&b)?;
            Ok(json!({"valid":true,"models":q.models.len(),"commands":q.command_count(),"bytes":b.len(),"capacity":interop::STAGING_CAPACITY,"device_access":false}))
        },
        [cmd,file] if cmd=="validate-native-workspace"=>{
            use picorem_studio::native_backup;
            let b=native_backup::bounded(Path::new(file),native_backup::MAX_BACKUP)?;
            let w=native_backup::Bundle::decode(&b)?;
            Ok(json!({"valid":true,"contexts":w.workspace.contexts.len(),"local_models":w.models.len(),"learned":w.workspace.learned.len(),"staged_models":w.staging.models.len(),"device_access":false}))
        },
        [cmd,file] if cmd=="validate-python-workspace"=>{
            let b=read(file,48*1024*1024)?;let (w,errors)=interop::decode_python_bundle(&b)?;
            Ok(json!({"valid":true,"migratable_contexts":w.contexts.len(),"migration_errors":errors,"device_access":false}))
        },
        _=>Err("Usage: PicoRem-CLI ports | inspect COM4 | inspect wifi://192.168.x.x | validate-staging FILE | validate-python-workspace FILE | validate-native-workspace FILE".into()),
    }
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(),[a] if a=="--version") {
        println!("PicoRem Studio CLI r{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if matches!(args.as_slice(),[a] if a=="--help" || a=="-h") {
        println!("PicoRem Studio read-only diagnostics\nports\ninspect PORT (USB or wifi://IP; set PICOREM_STUDIO_CODE for Wi-Fi)\nvalidate-staging FILE\nvalidate-python-workspace FILE\nvalidate-native-workspace FILE");
        return;
    }
    match run(&args) {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
        Err(e) => {
            eprintln!("PicoRem: {e}");
            std::process::exit(1);
        }
    }
}
