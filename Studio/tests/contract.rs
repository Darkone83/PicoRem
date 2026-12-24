use picorem_studio::{
    catalog::{self, Catalog},
    layout::{self, Icon, Page, Project, Widget},
    protocol::{self, Power},
    u16le,
};
use serde_json::json;
fn project() -> Project {
    let base=layout::make_base("Contract fixture",&[("Direction up".into(),0,catalog::encode(&json!({"kind":"parsed","protocol":"NEC","address_hex":"01000000","command_hex":"02000000"})).unwrap().1),("Select".into(),0,catalog::encode(&json!({"kind":"parameters","protocol":"apple","parameters":{"device":238,"subdevice":135,"function":2}})).unwrap().1)]).unwrap();
    let mut p = Project::from_base(&base).unwrap();
    p.pages[0].widgets.clear();
    let mut pad = Widget::new(10, 0, 0);
    pad.label = "Swipe / tap".into();
    pad.icon = 5;
    pad.gesture = [0, 0, 0, 0, 1, 255];
    pad.repeat = true;
    pad.w = 30;
    pad.h = 15;
    p.pages[0].widgets.push(pad);
    let mut link = Widget::new(2, 0, 15);
    link.action = 1;
    link.label = "More".into();
    p.pages[0].widgets.push(link);
    let data = vec![0xff; 16 * 16 * 2 + 16 * 2];
    p.icons.push(Icon {
        name: "test".into(),
        w: 16,
        h: 16,
        mask: true,
        data,
    });
    let mut icon = Widget::new(4, 11, 15);
    icon.icon = 0x8000;
    icon.label = String::new();
    p.pages[0].widgets.push(icon);
    let mut b = Widget::new(1, 0, 0);
    b.action = 1;
    b.label = "Select".into();
    p.pages.push(Page {
        name: "More".into(),
        widgets: vec![b],
    });
    p
}
#[test]
fn exact_wire_roundtrip() {
    let p = project();
    let b = p.compile().unwrap();
    let decoded = Project::decode(&b).unwrap();
    assert_eq!(decoded.compile().unwrap(), b);
    assert_eq!(u16le(&b, 4), 4);
    assert_eq!(u16le(&b, 6), 1);
    assert_eq!(b[14], 2);
    assert!(b.len() < layout::MAX);
}
#[test]
fn firmware_fixture() {
    let b = include_bytes!("fixtures/firmware-pdp4-synthetic.bin");
    let p = Project::decode(b).unwrap();
    assert_eq!(p.pages.len(), 2);
    assert_eq!(p.icons[0].w, 33);
    assert_eq!(p.pages[0].widgets[0].gesture[4], 0);
    assert!(p.compile().is_ok());
    for n in [0, 7, 31, 100, b.len() - 1] {
        assert!(Project::decode(&b[..n]).is_err());
    }
}
#[test]
fn geometry_and_routes() {
    let mut p = project();
    let mut duplicate = p.pages[0].widgets[0].clone();
    p.pages[0].widgets.push(duplicate.clone());
    assert!(p.compile().is_err());
    p.pages[0].widgets.pop();
    p.pages[0].widgets[0].h = 34;
    assert!(p.compile().is_err());
    p.pages[0].widgets[0].h = 15;
    p.pages[0].widgets[0].gesture[0] = 99;
    assert!(p.compile().is_err());
    p.pages[0].widgets[0].gesture[0] = 0;
    p.pages[0].widgets[1].action = 2;
    assert!(p.compile().is_err());
    p.pages[0].widgets[1].action = 1;
    duplicate.x = 0;
    duplicate.y = 0;
    assert!(!p.valid_geometry(0, &duplicate, None));
}
#[test]
fn decoder_rejects_corrupt() {
    let b = project().compile().unwrap();
    for i in [0, 4, 6, 19, 24] {
        let mut c = b.clone();
        c[i] ^= 1;
        assert!(Project::decode(&c).is_err());
    }
    let mut b = b;
    b.push(0);
    assert!(Project::decode(&b).is_err());
}
#[test]
fn packet_and_crc() {
    let request = protocol::frame(1, 42, &[]).unwrap();
    assert_eq!(&request[..16], b"PRM1\x01\x01\0\0\x2a\0\0\0\0\0\0\0");
    let mut reply = protocol::frame(1, 42, &[0, 0, 9]).unwrap();
    reply[6] = 1;
    let n = reply.len();
    let crc = crc32fast::hash(&reply[..n - 4]);
    reply[n - 4..].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(protocol::response(&reply, 1, 42).unwrap(), vec![9]);
    assert!(protocol::response(&reply, 1, 43).is_err());
    reply[18] ^= 1;
    assert!(protocol::response(&reply, 1, 42).is_err());
}
#[test]
fn catalog_render_and_bounds() {
    let v =
        json!({"kind":"parsed","protocol":"NEC","address_hex":"01000000","command_hex":"02000000"});
    let (_, b) = catalog::encode(&v).unwrap();
    assert_eq!(u16le(&b, 6), 4);
    assert_eq!(u16le(&b, 4), 67);
    assert_eq!(u16le(&b, 16), 3);
    assert!(
        catalog::encode(&json!({"kind":"raw","carrier_hz":38000,"timings_us":[12001]})).is_err()
    );
    assert!(catalog::encode(&json!({"kind":"raw","carrier_hz":100,"timings_us":[560]})).is_err());
    assert!(catalog::encode(&json!({"kind":"parsed","protocol":"unknown","address_hex":"01000000","command_hex":"02000000"})).is_err());
}
#[test]
fn backup_cache_import() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("catalog.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE models(id TEXT,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,license TEXT);").unwrap();
    db.execute(
        "INSERT INTO models VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        rusqlite::params![
            "id",
            "test",
            "rev",
            "path",
            "TV",
            "Example",
            "Model",
            "[{\"name\":\"Power\",\"kind\":\"parsed\"}]",
            "test"
        ],
    )
    .unwrap();
    drop(db);
    let mut c = Catalog::default();
    assert_eq!(c.import_cache(&path, "example model").unwrap(), (1, 1));
    assert_eq!(c.import_cache(&path, "example model").unwrap(), (0, 1));
    assert_eq!(c.import_cache(&path, "unmatched").unwrap(), (0, 0));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn demo_import() {
    let mut c = Catalog::default();
    assert_eq!(
        c.import(std::path::Path::new("assets/reference/demo-ir.zip"))
            .unwrap(),
        3
    );
    assert!(c.models.iter().all(|m| m.source == "synthetic-demo"));
    assert_eq!(
        c.import(std::path::Path::new("assets/reference/demo-ir.zip"))
            .unwrap(),
        0
    );
}
#[test]
fn policy() {
    let p = Power::default();
    let mut b = p.encode().unwrap();
    b.extend([0; 8]);
    assert_eq!(Power::decode(&b).unwrap(), p);
    assert!(Power {
        dim: 60,
        sleep: 10,
        ..p
    }
    .encode()
    .is_err());
    assert!(protocol::local_ip("8.8.8.8").is_err());
    assert!(protocol::local_ip("192.168.1.10").is_ok());
}
#[test]
fn write_firmware_probe_fixture() {
    let b = project().compile().unwrap();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target"));
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("rust-pdp4-contract-fixture.bin"), b).unwrap();
}
#[test]
fn activity_with_tag_and_legacy_promotion() {
    let p = project();
    let step = layout::ActivityStep {
        command: 0,
        delay_ms: 800,
        retain: [1, 2, 3, 4, 5, 6, 7, 8],
    };
    let b = layout::set_activity(&p.base, true, &[step.clone()], &[step.clone()]).unwrap();
    assert_eq!(
        layout::activity_steps(&b).unwrap(),
        (vec![step.clone()], vec![step])
    );
    assert!(layout::set_activity(&b, false, &layout::activity_steps(&b).unwrap().0, &[]).is_err());
    let i = layout::base_info(&p.base).unwrap();
    let mut old = p.base.clone();
    old[3] = b'2';
    old[4] = 2;
    old[i.ext + 3] = b'2';
    assert_eq!(layout::promote(&old).unwrap(), p.base);
}
#[test]
fn offline_sample_never_transfers() {
    let p: Project =
        serde_json::from_slice(include_bytes!("../examples/Graphite-Iris-layout.json")).unwrap();
    p.validate_layout().unwrap();
    assert!(p.compile().is_err());
}
