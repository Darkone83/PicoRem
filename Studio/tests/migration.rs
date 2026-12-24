use picorem_studio::{catalog, catalog_db, layout, protocol, workspace};
use serde_json::{json, Value};
#[test]
fn python_ir_wire_vectors() {
    let vectors: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/python-ir-wire-vectors.json")).unwrap();
    let mut errors = vec![];
    for v in vectors {
        let p = v["command"]["protocol"].as_str().unwrap();
        match catalog::encode(&v["command"]) {
            Ok((_, b)) => {
                let actual = b.iter().map(|v| format!("{v:02x}")).collect::<String>();
                if actual != v["payload"].as_str().unwrap() {
                    errors.push(format!("{p}: byte mismatch"));
                }
            }
            Err(e) => errors.push(format!("{p}: {e}")),
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
}
#[test]
fn fragmented_stale_corrupt_usb() {
    fn reply(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = protocol::frame(1, id, payload).unwrap();
        b[6] = 1;
        let n = b.len();
        let crc = crc32fast::hash(&b[..n - 4]);
        b[n - 4..].copy_from_slice(&crc.to_le_bytes());
        b
    }
    let good = reply(42, &[0, 0, 7]);
    let mut bad = good.clone();
    bad[16] ^= 1;
    let raw = [b"stray".to_vec(), reply(44, &[0, 0, 1]), bad, good.clone()].concat();
    let mut parser = protocol::FrameReader::default();
    let mut found = None;
    for chunk in raw.chunks(3) {
        parser.push(chunk);
        if let Some(r) = parser.take(1, 42) {
            found = Some(r);
        }
    }
    assert_eq!(found, Some(good));
}
#[test]
fn workspace_migration_and_identity() {
    let ir = json!({"installed":{"tv":{"source":"irdb","commands":[{"id":"p","name":"Power","kind":"parameters","protocol":"nec1","parameters":{"device":1,"subdevice":null,"function":2}}]}},"learned":{}});
    let settings = json!({"profiles":{"test":{"name":"TV","routes":{"Power":["tv","p"]},"layout":[{"control":"Power","label":"On/off"}]}},"activities":{},"active":"test","preferences":{},"background":null});
    let (mut w, errors) = workspace::Workspace::import_legacy(settings, ir).unwrap();
    assert!(errors.is_empty());
    assert_eq!(w.contexts[0].project.base[43], 0);
    assert_eq!(w.contexts[0].project.pages[0].widgets[0].label, "On/off");
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("ws.json");
    w.save(&p).unwrap();
    assert_eq!(
        workspace::Workspace::load(&p).unwrap().contexts[0].project,
        w.contexts[0].project
    );
    let old = w.contexts[0].project.base.clone();
    w.contexts[0].project.fork_identity().unwrap();
    let i = layout::base_info(&old).unwrap();
    assert_ne!(
        &w.contexts[0].project.base[i.ext + 4..i.ext + 20],
        &old[i.ext + 4..i.ext + 20]
    );
}
#[test]
fn whole_catalog_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source.db");
    let dst = dir.path().join("target.db");
    let db = rusqlite::Connection::open(&src).unwrap();
    db.execute_batch("CREATE TABLE models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,license TEXT);").unwrap();
    for n in 0..705 {
        db.execute(
            "INSERT INTO models VALUES(?1,'test','rev','path','TV','Example',?2,'[]','license')",
            rusqlite::params![n.to_string(), format!("Model {n:04}")],
        )
        .unwrap();
    }
    assert_eq!(catalog_db::snapshot(&src, &dst).unwrap(), 705);
    let (count, rows) = catalog_db::search(&dst, "Example TV", 700).unwrap();
    assert_eq!(count, 705);
    assert_eq!(rows.len(), 5);
}
