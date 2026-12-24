use picorem_studio::{
    catalog::{self, Model},
    catalog_db,
    layout::{self, ActivityStep, Project, Widget},
    simulation::{HoldPolicy, PowerPolicy, PowerState, Simulator},
    studio_tools, workspace,
};
use serde_json::json;
fn cmd(name: &str, function: u8) -> serde_json::Value {
    json!({"name":name,"id":name,"kind":"parameters","protocol":"nec1","parameters":{"device":1,"subdevice":null,"function":function}})
}
fn profile(name: &str) -> Project {
    let records = [
        cmd("Power on", 1),
        cmd("Power off", 2),
        cmd("key_voldwn", 3),
    ]
    .iter()
    .map(|c| {
        let (k, b) = catalog::encode(c).unwrap();
        (c["name"].as_str().unwrap().to_owned(), k, b)
    })
    .collect::<Vec<_>>();
    Project::from_base(&layout::make_base(name, &records).unwrap()).unwrap()
}
fn activity(name: &str) -> Project {
    let mut p = profile(name);
    let tag = studio_tools::retain_tag("TV").unwrap();
    p.base = layout::set_activity(
        &p.base,
        true,
        &[ActivityStep {
            command: 0,
            delay_ms: 100,
            retain: tag,
        }],
        &[ActivityStep {
            command: 1,
            delay_ms: 100,
            retain: tag,
        }],
    )
    .unwrap();
    p
}
#[test]
fn simulator_repeat_sleep_wake_and_cancel() {
    let p = profile("TV");
    let mut s = Simulator::default();
    let policy = HoldPolicy {
        repeat: true,
        delay_ms: 400,
        interval_ms: 150,
    };
    s.press(&p, "Vol-", 2, false, policy).unwrap();
    s.advance(800, PowerPolicy::default());
    s.release();
    assert_eq!(s.events.iter().filter(|x| x.contains("Repeat")).count(), 3);
    assert!(s.events.iter().any(|x| x.contains("400 ms")));
    let prefs = PowerPolicy {
        dim: 1,
        sleep: 2,
        dormant: 3,
    };
    s.advance(2000, prefs);
    assert_eq!(s.power, PowerState::Sleep);
    s.press(&p, "touch", 0, true, HoldPolicy::default())
        .unwrap();
    assert!(s.events.back().unwrap().contains("wake only"));
    s.press(&p, "touch", 0, true, HoldPolicy::default())
        .unwrap();
    assert!(s.events.back().unwrap().contains("Power on"));
    s.start_activity(&activity("Watch")).unwrap();
    assert!(s.transitioning());
    s.press(&p, "Power", 0, false, HoldPolicy::default())
        .unwrap();
    assert!(!s.transitioning());
    assert!(s.events.iter().any(|x| x.contains("Activity cancelled")));
}
#[test]
fn simulator_retention_and_control_macro() {
    let mut s = Simulator::default();
    let a = activity("TV");
    let b = activity("Movie");
    s.start_activity(&a).unwrap();
    s.advance(100, PowerPolicy::default());
    assert_eq!(s.running(), Some("TV"));
    s.start_activity(&b).unwrap();
    s.advance(200, PowerPolicy::default());
    assert_eq!(s.running(), Some("Movie"));
    assert_eq!(
        s.events
            .iter()
            .filter(|x| x.contains("Retained shared equipment"))
            .count(),
        2
    );
    s.stop_activity().unwrap();
    s.advance(100, PowerPolicy::default());
    assert!(s.running().is_none());
    assert!(s
        .events
        .iter()
        .any(|x| x.contains("Shutdown: Movie / Power off")));
    let mut p = activity("Macro");
    let m = workspace::append_command(&mut p, "Sequence", 3, &[0, 0, 0, 1, 100, 0]).unwrap();
    s.press(
        &p,
        "Sequence",
        m,
        true,
        HoldPolicy {
            repeat: true,
            ..Default::default()
        },
    )
    .unwrap();
    s.advance(500, PowerPolicy::default());
    s.release();
    assert_eq!(
        s.events
            .iter()
            .filter(|x| x.contains("Sequence: macro"))
            .count(),
        2
    );
}
#[test]
fn editing_existing_macro_remaps_every_consumer() {
    let mut p = activity("Macro");
    let old = workspace::append_command(&mut p, "Sequence", 3, &[0, 0, 0]).unwrap();
    let (kind, bytes) = catalog::encode(&cmd("New leaf", 9)).unwrap();
    let leaf = workspace::append_command(&mut p, "New leaf", kind, &bytes).unwrap();
    let i = layout::base_info(&p.base).unwrap();
    p.base[43] = old;
    p.base[i.ext + 24] = old;
    p.pages[0].widgets[0].action = old as u16;
    let mut gesture = Widget::new(10, 0, 20);
    gesture.h = 10;
    gesture.gesture[0] = old;
    p.pages[0].widgets.push(gesture);
    studio_tools::replace_macro(&mut p, old as usize, "Edited", &[(leaf, 200), (1, 0)]).unwrap();
    let new = layout::base_info(&p.base).unwrap();
    let idx = new.names.iter().position(|x| x == "Edited").unwrap() as u8;
    assert_eq!(p.base[43], idx);
    assert_eq!(p.base[new.ext + 24], idx);
    assert_eq!(p.pages[0].widgets[0].action, idx as u16);
    assert_eq!(p.pages[0].widgets.last().unwrap().gesture[0], idx);
    let steps = studio_tools::macro_steps(&p, idx as usize).unwrap();
    assert_eq!(new.names[steps[0].0 as usize], "New leaf");
    assert_eq!(steps[0].1, 200);
    assert_eq!(
        layout::activity_steps(&p.base).unwrap().0[0].retain,
        studio_tools::retain_tag("TV").unwrap()
    );
    assert!(p.compile().is_ok());
}
#[test]
fn migrate_hold_and_macro_only_activity() {
    let ir = json!({"installed":{"tv":{"commands":[cmd("on",1),cmd("off",2)]}},"learned":{}});
    let settings = json!({"profiles":{"p":{"name":"TV","routes":{"Power":["tv","on"]},"hold":{"Power":{"mode":"repeat","delay_ms":350,"interval_ms":125}},"layout":[{"control":"Power","label":"Power"}]}},
    "activities":{"a":{"name":"Movie","routes":{},"control_macros":{"touch:Go":[{"route":["tv","on"],"delay_ms":50},{"route":["tv","off"],"delay_ms":100}]},"layout":[{"control":"touch:Go","label":"Go"}]}},"active":"a","preferences":{"dim_seconds":5,"sleep_seconds":12,"dormant_seconds":30}});
    let (w, e) = workspace::Workspace::import_legacy(settings, ir).unwrap();
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(w.contexts.len(), 2);
    let p = w.contexts.iter().find(|c| c.id == "p").unwrap();
    assert_eq!(p.hold["Power"].interval_ms, 125);
    assert_eq!(p.hold["touch:Power"].delay_ms, 350);
    let a = w.contexts.iter().find(|c| c.id == "a").unwrap();
    assert!(a.activity());
    assert_eq!(a.project.pages[0].widgets.len(), 1);
    assert_eq!(a.project.pages[0].widgets[0].label, "Go");
    a.project.compile().unwrap();
    assert_eq!(w.simulation_power.sleep, 12);
    let raw = serde_json::to_vec(&w).unwrap();
    assert_eq!(
        workspace::Workspace::decode(&raw).unwrap().contexts[0].hold,
        p.hold
    );
}
#[test]
fn recommended_keys_and_exact_duplicate_guard() {
    let mut p = profile("TV");
    assert_eq!(workspace::auto_map(&mut p, true).unwrap(), 1);
    assert_eq!(p.base[51], 2); // Vol-
    let mut commands = vec![cmd("key_voldwn", 3), cmd("Vol-", 3), cmd("Power", 4)];
    commands.extend((0..200).map(|n| cmd(&format!("Extra{n}"), n as u8)));
    let m = Model {
        brand: "Test".into(),
        model: "TV".into(),
        category: "TV".into(),
        source: "test".into(),
        path: "x".into(),
        commands,
        original: json!({}),
    };
    let selected = studio_tools::suggested(&m);
    assert!(selected[0]);
    assert!(selected[2]);
    assert!(selected.iter().filter(|x| **x).count() <= 128);
    assert!(studio_tools::matches_control("Ch-", "KEY_CHDWN"));
    let mut changed = m.clone();
    changed.commands[0] = cmd("key_voldwn", 99);
    assert_ne!(
        studio_tools::duplicate_identity(&m),
        studio_tools::duplicate_identity(&changed)
    );
}
#[test]
fn filtered_catalog_and_observed_signal_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL); CREATE TABLE import_issues(source TEXT,revision TEXT,path TEXT,reason TEXT,original TEXT); INSERT INTO import_issues VALUES ('A','x','file','invalid','');").unwrap();
    for (id, source, model, category, identity) in [
        ("a", "A", "TV-123", "TV", "same"),
        ("b", "B", "TV-123", "TV", "same"),
        ("c", "A", "Player", "Media", "other"),
    ] {
        conn.execute("INSERT INTO models VALUES (?1,?2,'r','remote/path',?3,'Brand',?4,'[]','Volume Down','test')",rusqlite::params![id,source,category,model]).unwrap();
        conn.execute("INSERT INTO duplicate_index VALUES (?1,?2)", [id, identity])
            .unwrap();
    }
    drop(conn);
    assert_eq!(
        catalog_db::search_filtered(&path, "TV123", 0, "TV", "", false)
            .unwrap()
            .0,
        2
    );
    assert_eq!(
        catalog_db::search_filtered(&path, "Volume Down", 0, "TV", "", true)
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        catalog_db::search_filtered(&path, "", 0, "Media", "A", true)
            .unwrap()
            .0,
        1
    );
    assert_eq!(catalog_db::alternatives(&path, "a").unwrap().len(), 1);
    let m = Model {
        brand: "Brand".into(),
        model: "TV".into(),
        category: "TV".into(),
        source: "A".into(),
        path: "path".into(),
        commands: vec![cmd("Power", 1)],
        original: json!({"id":"a"}),
    };
    catalog_db::record_observation(&path, &m, &m.commands[0], "responded").unwrap();
    assert_eq!(
        catalog_db::observations(&path, &m).unwrap(),
        vec![Some("responded".into())]
    );
    let mut changed = m.clone();
    changed.commands[0] = cmd("Power", 2);
    assert_eq!(
        catalog_db::observations(&path, &changed).unwrap(),
        vec![None]
    );
    assert_eq!(catalog_db::diagnostics(&path).unwrap()["observed_tests"], 1);
    let db = rusqlite::Connection::open(&path).unwrap();
    let commands = serde_json::to_string(&m.commands).unwrap();
    db.execute(
        "UPDATE models SET commands=?1 WHERE id IN ('a','b')",
        [commands],
    )
    .unwrap();
    drop(db);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let report = catalog_db::coverage(&path, &cancel).unwrap();
    assert_eq!(report["commands"], 2);
    assert_eq!(report["unique_signals"], 1);
    assert_eq!(report["duplicate_code_set_occurrences"], 1);
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(catalog_db::coverage(&path, &cancel).is_err());
    assert!(picorem_studio::sources::refresh_cancelable("harmony", &path, &cancel).is_err());
    assert!(
        catalog_db::mount_harmony_cancelable(&dir.path().join("missing"), &path, &cancel).is_err()
    );
    let dest = dir.path().join("issues.jsonl");
    assert_eq!(catalog_db::export_issues(&path, &dest).unwrap(), 1);
    assert!(std::fs::read_to_string(dest).unwrap().contains("invalid"));
}

#[test]
fn python_retention_and_duplicate_hash_vectors() {
    assert_eq!(
        studio_tools::retain_tag("Straße TV").unwrap(),
        [0x01, 0xc6, 0xed, 0x11, 0x63, 0x54, 0x0f, 0x69]
    );
    let m = Model {
        brand: "Example".into(),
        model: "Model".into(),
        category: "TV".into(),
        source: "test".into(),
        path: "path".into(),
        commands: vec![cmd("Power", 2)],
        original: json!({}),
    };
    assert_eq!(
        studio_tools::duplicate_identity(&m),
        "a5d219ced48349552473e0366ddc15812c4893d1ddab1c8ae6fb8bd598ea7e72"
    );
}
#[test]
fn jp1_continuation_escape_and_conflict() {
    let text="Description=Televisi\\u006fn\nProtocol.name=NEC1\nProtocol=00 5A\nFixedData=00 \\\n  7F FF\nFunction.0.name=Ch\\u002b\nFunction.0.hex=BF\n";
    let models = picorem_studio::sources::parse("Test/TV.rmdu", text, "local").unwrap();
    assert_eq!(models[0].model, "Television");
    assert_eq!(models[0].commands[0]["name"], "Ch+");
    assert!(
        picorem_studio::sources::parse("x.rmdu", &format!("{text}Protocol=00 FF\n"), "local")
            .is_err()
    );
}
#[test]
fn embedded_wallpaper_migration_preserves_original() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let mut img = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        40,
        60,
        image::Rgb([100, 120, 140]),
    ))
    .write_to(&mut img, image::ImageFormat::Png)
    .unwrap();
    let raw = img.into_inner();
    let settings = json!({"profiles":{},"activities":{},"preferences":{},"background":{"name":"test.png","original_b64":base64::engine::general_purpose::STANDARD.encode(&raw),"sha256":format!("{:x}",Sha256::digest(&raw))}});
    let (w, e) =
        workspace::Workspace::import_legacy(settings.clone(), json!({"installed":{},"learned":{}}))
            .unwrap();
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(w.legacy_settings.unwrap(), settings);
    let pixels = base64::engine::general_purpose::STANDARD
        .decode(w.preview_wallpaper.unwrap())
        .unwrap();
    assert_eq!(pixels.len(), 240 * 320 * 2);
}
