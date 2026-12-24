use picorem_studio::{
    catalog::{self, Catalog},
    catalog_db,
    discovery::{self, Search},
    source_metadata, sources,
};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use zip::write::SimpleFileOptions;

const CSV: &str =
    "functionname,protocol,device,subdevice,function\nPower,NEC1,1,,2\nVolume Down,NEC1,1,,3\n";
const IR:&str="Filetype: IR signals file\nVersion: 1\n#\nname: Power\ntype: parsed\nprotocol: NEC\naddress: 01 00 00 00\ncommand: 02 00 00 00\n";
fn zipfile(path: &Path, files: &[(&str, &str)]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in files {
        z.start_file(*name, SimpleFileOptions::default()).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}
fn db(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT);CREATE TABLE duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL);").unwrap();
    db
}
fn insert(db: &Connection, id: &str, brand: &str, model: &str, category: &str, source: &str) {
    db.execute("INSERT INTO models VALUES (?1,?2,'test','fixture',?3,?4,?5,'[]','Power Volume Down','test')",params![id,source,category,brand,model]).unwrap();
}
#[test]
fn exact_rank_literal_search_and_facets() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("db");
    let db = db(&p);
    insert(&db, "a", "Samsung", "UN65TU7000BXZA", "TV", "A");
    insert(&db, "b", "Samsung", "UN65-TU7000-BXZA", "Television", "B");
    insert(&db, "c", "Samsung", "UN65TU7000", "TVs", "B");
    insert(&db, "d", "Other", "UN65TU7000BXZA", "TV", "B");
    insert(&db, "e", "Test", "100%_model", "Imported", "A");
    insert(&db, "f", "Test", "100ABmodel", "Imported", "A");
    db.execute(
        "INSERT INTO duplicate_index VALUES ('a','same'),('b','same')",
        [],
    )
    .unwrap();
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "Samsung UN65TU7000**BXZA".into(),
            brand: "samsung".into(),
            category: "TVs".into(),
            collapse: true,
            related: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.count, 1);
    assert_eq!(page.rows[0].id, "a");
    assert!(page.family.is_none());
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "UN65TU7000BXZA".into(),
            source: "B".into(),
            brand: "Samsung".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.count, 1);
    assert_eq!(page.rows[0].id, "b");
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "%_".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.count, 1);
    assert_eq!(page.rows[0].id, "e");
    assert_eq!(catalog_db::filters(&p).unwrap().0, vec!["Imported", "TVs"]);
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "Volume Down".into(),
            category: "TVs".into(),
            brand: "Samsung".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.count, 3);
}
#[test]
fn family_candidates_are_explicit_and_do_not_cross_brand() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("db");
    let db = db(&p);
    for (id, b, m) in [
        ("1", "Hisense", "50A6H"),
        ("2", "Hisense", "65A6H"),
        ("3", "Other", "55A6H"),
        ("4", "Samsung", "UN55TU7000"),
        ("5", "Apple", "Apple TV 4K"),
        ("6", "Apple", "Apple TV (4th Generation)"),
    ] {
        insert(&db, id, b, m, "TVs", "A");
    }
    let s = Search {
        query: "Hisense 55A6H".into(),
        related: true,
        ..Default::default()
    };
    let page = catalog_db::discover(&p, &s).unwrap();
    assert_eq!(page.count, 2);
    assert_eq!(page.family.as_deref(), Some("A6H"));
    assert!(page.rows.iter().all(|r| r.brand == "Hisense"));
    assert_eq!(
        catalog_db::discover(
            &p,
            &Search {
                related: false,
                ..s
            }
        )
        .unwrap()
        .count,
        0
    );
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "Samsung UN65TU7000BXZA".into(),
            related: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.rows[0].id, "4");
    assert_eq!(page.family.as_deref(), Some("TU7000"));
    let page = catalog_db::discover(
        &p,
        &Search {
            query: "A1625".into(),
            related: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.family.as_deref(), Some("Apple TV"));
    assert_eq!(page.rows[0].id, "6");
    assert!(discovery::family("Hisense 55A6H", "Samsung").is_none());
}
#[test]
fn large_catalog_pages_are_not_capped_or_duplicated() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("db");
    let mut db = db(&p);
    // Synthetic fixture only: no external data or command codes.
    let tx = db.transaction().unwrap();
    {
        let mut stmt=tx.prepare("INSERT INTO models VALUES (?1,'test','r','fixture','TVs','Fixture',?2,'[]','Power','test')").unwrap();
        for n in 0..120_005 {
            stmt.execute(params![format!("{n:06}"), format!("MODEL-{n:06}")])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    let s = Search {
        brand: "Fixture".into(),
        category: "TVs".into(),
        collapse: true,
        ..Default::default()
    };
    let first = catalog_db::discover(&p, &s).unwrap();
    let second = catalog_db::discover(
        &p,
        &Search {
            offset: 100,
            ..s.clone()
        },
    )
    .unwrap();
    let last = catalog_db::discover(
        &p,
        &Search {
            offset: 120_000,
            ..s
        },
    )
    .unwrap();
    assert_eq!(first.count, 120_005);
    assert_eq!(first.rows.len(), 100);
    assert_eq!(second.rows[0].id, "000100");
    assert_eq!(last.rows.len(), 5);
    assert_eq!(
        catalog_db::discover(
            &p,
            &Search {
                query: "MODEL120001".into(),
                ..Default::default()
            }
        )
        .unwrap()
        .rows[0]
            .id,
        "120001"
    );
}
#[test]
fn archive_source_paths_and_target_identity() {
    assert_eq!(
        source_metadata::accepted_entry("irdb", "repo-abc/codes/Samsung/TV/NEC1.csv", true),
        Some("codes/Samsung/TV/NEC1.csv")
    );
    assert!(source_metadata::accepted_entry("irdb", "repo-abc/docs/data.csv", true).is_none());
    assert!(source_metadata::accepted_entry("community", "repo/TV/../fake.ir", true).is_none());
    let models =
        sources::parse_archive_entry("irdb", "codes/Samsung/TV/NEC1.csv", CSV, "native-irdb")
            .unwrap();
    assert_eq!(
        (&*models[0].brand, &*models[0].category, &*models[0].model),
        ("Samsung", "TVs", "NEC1 (code set)")
    );
    let m = sources::parse_archive_entry(
        "official",
        "database/categories/TV/Sony/KDL-40/buttons/power.ir",
        IR,
        "native-official",
    )
    .unwrap()
    .remove(0);
    assert_eq!(
        (&*m.brand, &*m.category, &*m.model),
        ("Sony", "TVs", "KDL-40")
    );
    let m = sources::parse_archive_entry(
        "community",
        "_Converted_/csv/codes/Samsung/TV/NEC1.ir",
        IR,
        "native-community",
    )
    .unwrap()
    .remove(0);
    assert_eq!((&*m.brand, &*m.category), ("Samsung", "TVs"));
    let rmdu="Description=Upgrade\nDeviceType=Cable\nProtocol.name=NEC1\nProtocol=00 5A\nFixedData=00 7F 00\nFunction.0.name=Power\nFunction.0.hex=BF\n";
    let m = sources::parse_archive_entry("jp1", "TV/Samsung_UN65TU7000.rmdu", rmdu, "native-jp1")
        .unwrap()
        .remove(0);
    assert_eq!(
        (&*m.brand, &*m.category, &*m.model),
        ("Samsung", "TVs", "UN65TU7000")
    );
    assert!(catalog::encode(&m.commands[0]).is_ok());
}
#[test]
fn jp1_km_tables_and_unknown_source_references() {
    let km="Name,Hisense TV\nDevices,NEC1,1,\nSetup,,,,OBC,,\nManual,,0 = 1-byte,\nFFunctions,FOBC\nPower,2\nNotes,\n";
    let m = sources::parse_archive_entry("jp1", "TV/Hisense_55A6H.txt", km, "native-jp1")
        .unwrap()
        .remove(0);
    assert_eq!(
        (&*m.brand, &*m.category, &*m.model),
        ("Hisense", "TVs", "55A6H")
    );
    assert_eq!(m.commands[0]["parameters"]["function"], 2);
    assert!(catalog::encode(&m.commands[0]).is_ok());
    let custom = km.replace("NEC1", "Custom Unknown");
    let m = sources::parse_archive_entry("jp1", "TV/Hisense_55A6H.txt", &custom, "native-jp1")
        .unwrap()
        .remove(0);
    assert_eq!(m.commands[0]["kind"], "encoded");
    assert!(catalog::encode(&m.commands[0]).is_err());
}
#[test]
fn transactional_source_import_and_metadata_repair() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("catalog.sqlite3");
    let z = t.path().join("zip");
    zipfile(
        &z,
        &[
            ("irdb-main/codes/Samsung/TV/NEC1.csv", CSV),
            ("irdb-main/docs/rejected.csv", "not data"),
        ],
    );
    let cancel = AtomicBool::new(false);
    sources::index_archive(
        &z,
        "irdb",
        &path,
        "native-irdb",
        "r1",
        "test",
        true,
        &cancel,
    )
    .unwrap();
    let s = Search {
        brand: "Samsung".into(),
        category: "TVs".into(),
        ..Default::default()
    };
    let page = catalog_db::discover(&path, &s).unwrap();
    assert_eq!(page.count, 1);
    let id = page.rows[0].id.clone();
    let raw = catalog_db::get(&path, &id, None).unwrap().commands;
    let inv = catalog_db::inventory(&path).unwrap();
    assert_eq!(inv[0].models, 1);
    assert_eq!(inv[0].revision, "r1");
    zipfile(&z, &[("irdb-main/codes/Samsung/TV/broken.csv", "garbage")]);
    assert!(sources::index_archive(
        &z,
        "irdb",
        &path,
        "native-irdb",
        "r2",
        "test",
        true,
        &cancel
    )
    .is_err());
    assert_eq!(catalog_db::discover(&path, &s).unwrap().rows[0].id, id);
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE models SET brand='TV',category='Samsung',model='NEC1',path='irdb-0123456789abcdef0123456789abcdef01234567/codes/Samsung/TV/NEC1.csv' WHERE id=?1",[&id]).unwrap();
    drop(db);
    assert_eq!(catalog_db::discover(&path, &s).unwrap().count, 0);
    assert_eq!(
        catalog_db::rebuild_discovery_index(&path, &cancel).unwrap(),
        1
    );
    assert_eq!(catalog_db::discover(&path, &s).unwrap().rows[0].id, id);
    assert_eq!(catalog_db::get(&path, &id, None).unwrap().commands, raw);
    cancel.store(true, Ordering::Relaxed);
    assert!(catalog_db::rebuild_discovery_index(&path, &cancel).is_err());
}
#[test]
fn harmony_lazy_mount_dedup_dangling_records_and_refresh() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("catalog.sqlite3");
    let z = t.path().join("archive.zip");
    let record=json!({"manufacturer":"Hisense","model":"55A6H","deviceType":1,"codeset":"codesets/ab/0123456789abcdef.json"}).to_string();
    let bad=json!({"manufacturer":"Hisense","model":"Missing","deviceType":1,"codeset":"codesets/ab/ffffffffffffffff.json"}).to_string();
    let commands=json!({"commands":[{"name":"Power","protocol":"NEC1","pronto":"0000 006D 0001 0000 0010 0020"},{"name":"Toggle","protocol":"RC6","pronto":"0000 006D 0001 0000 0010 0020"}]}).to_string();
    let manifest = "{\"schemaVersion\":2}";
    zipfile(
        &z,
        &[
            ("root/manifest.json", manifest),
            ("root/devices/ab/one.json", &record),
            ("root/devices/ab/two.json", &record),
            ("root/devices/ab/bad.json", &bad),
            ("root/codesets/ab/0123456789abcdef.json", &commands),
        ],
    );
    let cancel = AtomicBool::new(false);
    assert_eq!(
        catalog_db::mount_harmony_managed(&z, &path, &cancel, "r1").unwrap(),
        2
    );
    let page = catalog_db::discover(
        &path,
        &Search {
            query: "55A6H".into(),
            collapse: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.count, 1);
    assert_eq!(
        catalog_db::alternatives(&path, &page.rows[0].id)
            .unwrap()
            .len(),
        1
    );
    let m = catalog_db::get(&path, &page.rows[0].id, None).unwrap();
    assert_eq!(m.commands.len(), 2);
    assert!(catalog::encode(&m.commands[1]).is_err());
    assert_eq!(catalog_db::inventory(&path).unwrap()[0].deferred, 2);
    assert_eq!(
        catalog_db::discover(
            &path,
            &Search {
                query: "Missing".into(),
                ..Default::default()
            }
        )
        .unwrap()
        .count,
        0
    );
    assert_eq!(
        catalog_db::mount_harmony_managed(&z, &path, &cancel, "r2").unwrap(),
        2
    );
    assert_eq!(catalog_db::inventory(&path).unwrap().len(), 1);
    assert_eq!(catalog_db::inventory(&path).unwrap()[0].revision, "r2");
    let standalone = sources::parse("TV/Hisense/55A6H.json", &commands, "local").unwrap();
    assert_eq!(standalone[0].commands.len(), 2);
}
#[test]
fn smartir_aliases_and_local_import_index() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("local.sqlite3");
    let raw=json!({"manufacturer":"Vizio","supportedModels":["Soundbar A","Soundbar B"],"supportedController":"Unverified","commands":{"Power":"data"}}).to_string();
    let models = sources::parse("codes/media_player/1.json", &raw, "local SmartIR").unwrap();
    let mut catalog = Catalog::default();
    assert_eq!(catalog.add_models(models.clone()).unwrap(), 2);
    assert_eq!(catalog.add_models(models.clone()).unwrap(), 0);
    let s = Search {
        query: "Vizio Soundbar B".into(),
        related: true,
        ..Default::default()
    };
    assert_eq!(discovery::local_matches(&catalog.models, &s).0, vec![1]);
    let cancel = AtomicBool::new(false);
    assert_eq!(
        catalog_db::index_imported(&path, &catalog.models, &cancel).unwrap(),
        2
    );
    assert_eq!(
        catalog_db::index_imported(&path, &catalog.models, &cancel).unwrap(),
        0
    );
    let p = catalog_db::discover(&path, &s).unwrap();
    assert_eq!(p.count, 1);
    assert_eq!(p.rows[0].model, "Soundbar B");
}
#[test]
fn local_archive_stays_separate_from_downloaded_source() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("catalog.sqlite3");
    let archive = t.path().join("irdb.zip");
    zipfile(&archive, &[("codes/Samsung/TV/NEC1.csv", CSV)]);
    let cancel = AtomicBool::new(false);
    sources::index_archive(
        &archive,
        "irdb",
        &path,
        "native-irdb",
        "tested",
        "test",
        false,
        &cancel,
    )
    .unwrap();
    sources::import_local_archive(&archive, "irdb", &path, &cancel).unwrap();
    let sources = catalog_db::inventory(&path).unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().any(|s| s.source == "native-irdb"));
    assert!(sources
        .iter()
        .any(|s| s.source.starts_with("local-native-irdb:")));
    let rows = catalog_db::discover(
        &path,
        &Search {
            query: "Samsung".into(),
            collapse: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rows.count, 1);
}

#[test]
fn command_search_resolves_legacy_control_aliases() {
    let c = json!({"name":"key_voldwn","protocol":"NEC1","kind":"parameters"});
    assert!(discovery::command_matches("Volume Down", &c));
    assert!(discovery::command_matches("Vol- NEC1", &c));
    assert!(!discovery::command_matches("Volume Up", &c));
}
