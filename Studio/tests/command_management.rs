use picorem_studio::{
    catalog::{self, Model},
    command_manager as cm, interop,
    layout::{self, ActivityStep, Icon, Page, Project, Widget},
    learned,
    native_backup::{self, Bundle, Domain, Mode},
    studio_tools,
    workspace::{self, Context, Workspace},
};
use serde_json::{json, Value};

fn ir(name: &str, f: u8) -> Value {
    json!({"id":format!("fixture-{f}"),"name":name,"kind":"parameters","protocol":"NEC1","parameters":{"device":1,"subdevice":null,"function":f},"encoding_status":"catalog_only"})
}
fn model(records: Vec<Value>) -> Model {
    Model {
        brand: "Fixture".into(),
        model: "TV".into(),
        category: "TV".into(),
        source: "local-test".into(),
        path: "fixtures/tv".into(),
        commands: records,
        original: json!({"id":"test-model","license":"Synthetic test fixture","revision":"test"}),
    }
}
fn profile() -> Project {
    let commands = [ir("Power", 1), ir("Vol+", 2), ir("Unused", 3), ir("Up", 4)];
    let leaves = commands
        .iter()
        .map(|c| {
            let (k, b) = catalog::encode(c).unwrap();
            (c["name"].as_str().unwrap().into(), k, b)
        })
        .collect::<Vec<_>>();
    let mut p = Project::from_base(&layout::make_base("Watch TV", &leaves).unwrap()).unwrap();
    let tag = studio_tools::retain_tag("TV").unwrap();
    p.base = layout::set_activity(
        &p.base,
        true,
        &[ActivityStep {
            command: 0,
            delay_ms: 150,
            retain: tag,
        }],
        &[ActivityStep {
            command: 1,
            delay_ms: 200,
            retain: tag,
        }],
    )
    .unwrap();
    let m = workspace::append_command(&mut p, "Macro", 3, &[0, 0, 0, 1, 50, 0]).unwrap();
    // Add a leaf AFTER a macro; rebuilding must move it ahead of all macros.
    let (k, b) = catalog::encode(&ir("Alternate", 5)).unwrap();
    let alt = workspace::append_command(&mut p, "Alternate", k, &b).unwrap();
    assert!(alt > m);
    p.base[43] = m;
    let info = layout::base_info(&p.base).unwrap();
    p.base[info.ext + 24] = 3;
    // Add a legacy tile as an additional root; keep its label intact.
    p.base[info.ext + 21] = 1;
    p.base[info.ext + 23] = 1;
    let mut tile = vec![3, 0];
    layout::fixed(&mut tile, "Legacy Up", 48);
    p.base.splice(info.ext + 32..info.ext + 32, tile);
    let mut command = Widget::new(1, 0, 0);
    command.label = "Touch".into();
    command.action = 0;
    let mut gesture = Widget::new(10, 0, 5);
    gesture.gesture = [0, 1, 255, 255, 3, 255];
    gesture.label = "Swipes".into();
    p.pages = vec![Page {
        name: "Main".into(),
        widgets: vec![command, gesture],
    }];
    p.compile().unwrap();
    p
}
fn index(p: &Project, name: &str) -> usize {
    layout::base_info(&p.base)
        .unwrap()
        .names
        .iter()
        .position(|s| s == name)
        .unwrap()
}
#[test]
fn command_graph_and_safe_remove() {
    let mut p = profile();
    let state = p.clone();
    let list = cm::commands(&p).unwrap();
    assert!(list[0].references.iter().any(|v| v.contains("Macro")));
    assert!(list[0]
        .references
        .iter()
        .any(|v| v.contains("Activity start")));
    assert!(list[0].references.iter().any(|v| v.contains("Swipes")));
    assert!(list[3].references.iter().any(|v| v.contains("Legacy Up")));
    assert!(cm::remove(&mut p, 0).is_err());
    assert_eq!(p, state);
    assert_eq!(cm::unused(&p).unwrap(), vec![2, 5]);
    cm::remove(&mut p, 2).unwrap();
    let i = layout::base_info(&p.base).unwrap();
    assert_eq!(i.names[p.base[43] as usize], "Macro");
    assert_eq!(i.names[p.base[i.ext + 24] as usize], "Up");
    assert_eq!(i.names[p.pages[0].widgets[1].gesture[4] as usize], "Up");
    assert_eq!(
        layout::activity_steps(&p.base).unwrap().0[0].retain,
        studio_tools::retain_tag("TV").unwrap()
    );
    assert_eq!(cm::prune(&mut p).unwrap(), 1);
    p.compile().unwrap();
}
#[test]
fn redirect_reorders_leaf_and_updates_every_consumer() {
    let mut p = profile();
    let original = p.clone();
    let original_i = layout::base_info(&p.base).unwrap();
    cm::redirect_and_remove(&mut p, 0, 5).unwrap();
    let i = layout::base_info(&p.base).unwrap();
    let alt = index(&p, "Alternate");
    assert!(!i.names.contains(&"Power".into()));
    assert_eq!(p.pages[0].widgets[0].action as usize, alt);
    assert_eq!(p.pages[0].widgets[1].gesture[0] as usize, alt);
    assert_eq!(
        layout::activity_steps(&p.base).unwrap().0[0].command as usize,
        alt
    );
    assert_eq!(
        studio_tools::macro_steps(&p, p.base[43] as usize).unwrap()[0].0 as usize,
        alt
    );
    assert_eq!(
        &p.base[i.ext + 4..i.ext + 20],
        &original.base[original_i.ext + 4..original_i.ext + 20]
    );
    p.compile().unwrap();
}
#[test]
fn replace_and_rename_preserve_assignments_and_labels() {
    let mut p = profile();
    let before = p.clone();
    let c = ir("Different", 17);
    let (k, b) = catalog::encode(&c).unwrap();
    cm::replace_from(&mut p, 0, &c).unwrap();
    cm::rename(&mut p, 0, "New Power").unwrap();
    let cmds = cm::commands(&p).unwrap();
    assert_eq!(cmds[0].name, "New Power");
    assert_eq!((cmds[0].kind, cmds[0].payload.clone()), (k, b));
    assert_eq!(p.pages, before.pages);
    assert_eq!(p.base[40..55], before.base[40..55]);
    assert_eq!(
        layout::activity_steps(&p.base).unwrap().0[0].retain,
        layout::activity_steps(&before.base).unwrap().0[0].retain
    );
    let copy = p.clone();
    assert!(cm::rename(&mut p, 0, "Vol+").is_err());
    assert_eq!(p, copy);
    assert!(cm::replace_signal(&mut p, 0, 0, &[0; 8]).is_err());
    assert_eq!(p, copy);
}
#[test]
fn repair_only_unique_missing_or_invalid_keys() {
    let (k, b) = catalog::encode(&ir("Power", 1)).unwrap();
    let mut p = Project::from_base(
        &layout::make_base(
            "TV",
            &[("Power".into(), k, b), ("Vol-".into(), 0, vec![0; 8])],
        )
        .unwrap(),
    )
    .unwrap();
    p.base[43] = 0;
    p.base[51] = 1; // unsupported Vol- assignment
    let records = [
        ir("Power", 9),
        ir("Volume Down", 2),
        ir("Volume Up", 3),
        ir("VOL+", 4),
    ];
    let changes = cm::repair(&mut p, &records).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(p.base[43], 0);
    assert_eq!(p.base[47], 255);
    assert_eq!(p.base[51], 1);
    assert!(cm::commands(&p).unwrap().iter().all(|c| c.valid));
    let i = layout::base_info(&p.base).unwrap();
    assert_eq!(i.names[p.base[51] as usize], "Vol-");
}
#[test]
fn learned_store_is_deduplicated_and_rename_is_local() {
    let mut store = learned::Store::new();
    let model = model(vec![ir("Power", 1), ir("Volume Down", 2)]);
    assert_eq!(learned::add_model(&mut store, &model, &[0, 1]).unwrap(), 2);
    assert_eq!(learned::add_model(&mut store, &model, &[1, 0]).unwrap(), 0);
    let id = store.keys().next().unwrap().clone();
    let signal = catalog::encode(&store[&id].record).unwrap();
    learned::rename(&mut store, &id, "My learned code").unwrap();
    assert_eq!(catalog::encode(&store[&id].record).unwrap(), signal);
    assert_eq!(store[&id].record["name"], "My learned code");
    let w = Workspace {
        learned: store.clone(),
        ..Default::default()
    };
    let restored = Workspace::decode(&serde_json::to_vec(&w).unwrap()).unwrap();
    assert_eq!(restored.learned, store);
    let mut bad = model.clone();
    bad.source = "synthetic-demo".into();
    assert!(learned::add_model(&mut store, &bad, &[0]).is_err());
}
#[test]
fn guided_test_is_ordered_and_skips_observations() {
    let v = vec![ir("Volume Down", 1), ir("Power", 2), ir("Input", 3)];
    assert_eq!(cm::next_test(&v, &[true; 3], &[None, None, None]), Some(1));
    assert_eq!(
        cm::next_test(&v, &[true; 3], &[None, Some("responded".into()), None]),
        Some(0)
    );
    assert_eq!(
        cm::next_test(
            &v,
            &[true; 3],
            &[
                Some("no response".into()),
                Some("responded".into()),
                Some("responded".into())
            ]
        ),
        None
    );
    let m = model(v.clone());
    assert_ne!(
        cm::test_identity(&m, &v[0]).unwrap(),
        cm::test_identity(&m, &v[1]).unwrap()
    );
}
fn bundle() -> Bundle {
    let mut p = profile();
    p.icons.push(Icon {
        name: "Custom".into(),
        w: 16,
        h: 16,
        mask: false,
        data: vec![42; 512],
    });
    p.pages[0].widgets[0].icon = 0x8000;
    p.compile().unwrap();
    let mut c = Context::new(p, "Fixture".into());
    c.hold.insert(
        "Power".into(),
        picorem_studio::simulation::HoldPolicy {
            repeat: true,
            ..Default::default()
        },
    );
    let m = model(vec![ir("Power", 1)]);
    let mut w = Workspace {
        selected: Some(c.id.clone()),
        contexts: vec![c],
        dark: false,
        preview_wallpaper: Some(base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            vec![42u8; 240 * 320 * 2],
        )),
        ..Default::default()
    };
    learned::add_model(&mut w.learned, &m, &[0]).unwrap();
    let q = interop::Queue::default()
        .add(interop::subset(&m, &[0]).unwrap())
        .unwrap();
    Bundle {
        workspace: w,
        models: vec![m],
        staging: q,
    }
}
#[test]
fn native_bundle_is_lossless_and_checksum_checked() {
    let b = bundle();
    let raw = b.encode().unwrap();
    let decoded = Bundle::decode(&raw).unwrap();
    assert_eq!(
        serde_json::to_value(&b).unwrap(),
        serde_json::to_value(&decoded).unwrap()
    );
    let mut tamper: Value = serde_json::from_slice(&raw).unwrap();
    tamper["payload"]["workspace"]["dark"] = json!(true);
    assert!(Bundle::decode(&serde_json::to_vec(&tamper).unwrap()).is_err());
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    // SQLite source index must remain completely untouched.
    std::fs::write(dir.join("catalog.sqlite3"), b"unchanged").unwrap();
    let prior = native_backup::commit(dir, &b).unwrap();
    assert!(prior.is_dir());
    assert_eq!(
        std::fs::read(dir.join("catalog.sqlite3")).unwrap(),
        b"unchanged"
    );
    let w = Workspace::load(&dir.join("studio-workspace.json")).unwrap();
    assert_eq!(w.contexts[0].project, b.workspace.contexts[0].project);
    assert_eq!(w.learned, b.workspace.learned);
    let q = interop::Queue::decode(&std::fs::read(dir.join("ir-staging.json")).unwrap()).unwrap();
    assert_eq!(q.value(), b.staging.value());
    if let Ok(dir) = std::env::var("PICOREM_NATIVE_TEST_EXPORT") {
        let path = std::path::Path::new(&dir);
        std::fs::write(path.join("native-r033-backup.json"), b.encode().unwrap()).unwrap();
        std::fs::write(
            path.join("python-r033-projection.json"),
            interop::project_python_workspace(&b.workspace, &b.staging).unwrap(),
        )
        .unwrap();
    }
}
#[test]
fn merge_conflicts_and_domain_replacement() {
    let a = bundle();
    let mut incoming = a.clone();
    incoming.workspace.contexts[0].project.name = "Edited".into();
    assert!(a
        .restore_candidate(&incoming, Domain::All, Mode::Merge)
        .is_err());
    let b = a
        .restore_candidate(&incoming, Domain::All, Mode::Replace)
        .unwrap();
    assert_eq!(b.workspace.contexts[0].project.name, "Edited");
    incoming.models.clear();
    incoming.staging = interop::Queue::default();
    incoming.workspace.learned.clear();
    let config = a
        .restore_candidate(&incoming, Domain::Configurations, Mode::Replace)
        .unwrap();
    assert_eq!(config.models.len(), 1);
    assert_eq!(config.workspace.learned.len(), 1);
    assert_eq!(config.staging.models.len(), 1);
    let ir = a
        .restore_candidate(&incoming, Domain::Ir, Mode::Replace)
        .unwrap();
    assert_eq!(
        ir.workspace.contexts[0].project,
        a.workspace.contexts[0].project
    );
    assert!(
        ir.models.is_empty() && ir.workspace.learned.is_empty() && ir.staging.models.is_empty()
    );
    let same = a.restore_candidate(&a, Domain::All, Mode::Merge).unwrap();
    assert_eq!(
        serde_json::to_value(&a).unwrap(),
        serde_json::to_value(&same).unwrap()
    );
    let mut conflict = a.clone();
    conflict.models[0].commands[0]["name"] = json!("Changed");
    assert!(a
        .restore_candidate(&conflict, Domain::Ir, Mode::Merge)
        .is_err());
}
