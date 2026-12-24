use picorem_studio::{
    catalog, interop,
    layout::{self, ActivityStep, Project, Widget},
    studio_tools,
    workspace::{Context, Workspace},
};
use serde_json::{json, Value};
const STAGE: &[u8] = include_bytes!("fixtures/python-staging-r025.json");
const BUNDLE: &[u8] = include_bytes!("fixtures/python-workspace-r025.json");
#[test]
fn python_staging_fixture_round_trip() {
    let q = interop::Queue::decode(STAGE).unwrap();
    assert_eq!(q.models.len(), 1);
    assert_eq!(q.command_count(), 4);
    assert_eq!(q.encode().unwrap(), STAGE);
    let m = q.catalog_models().pop().unwrap();
    let sub = interop::subset(&m, &[0, 2]).unwrap();
    let sub2 = interop::subset(&m, &[2, 0]).unwrap();
    assert_eq!(sub, sub2);
    assert_ne!(sub["id"], "fixture-tv");
    let next = q.add(sub.clone()).unwrap();
    assert_eq!(next.models.len(), 2);
    assert_eq!(next.add(sub).unwrap().models.len(), 2);
    assert_eq!(
        interop::subset(&m, &[0, 1, 2, 3]).unwrap(),
        q.models["fixture-tv"]
    );
    let mut conflicting = q.models["fixture-tv"].clone();
    conflicting["model"] = json!("different");
    assert!(q.add(conflicting).is_err());
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("queue.json");
    next.save(&file).unwrap();
    assert_eq!(
        interop::Queue::decode(&std::fs::read(file).unwrap())
            .unwrap()
            .command_count(),
        6
    );
}
#[test]
fn combined_python_backup_integrity_and_original_export() {
    let (w, errors) = interop::decode_python_bundle(BUNDLE).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(w.contexts.len(), 1);
    let (copy, errors) =
        interop::decode_python_bundle(&interop::encode_python_bundle(&w).unwrap()).unwrap();
    assert!(errors.is_empty());
    assert_eq!(w.legacy_settings, copy.legacy_settings);
    assert_eq!(w.legacy_ir, copy.legacy_ir);
    let mut bad: Value = serde_json::from_slice(BUNDLE).unwrap();
    bad["payload"]["settings"]["payload"]["profiles"] = json!({});
    assert!(interop::decode_python_bundle(&serde_json::to_vec(&bad).unwrap()).is_err());
    assert!(Workspace::decode(BUNDLE).is_err());
    assert!(Workspace::decode(STAGE).is_err());
}
#[test]
fn staging_rejects_invalid_schema_metadata_ir_and_oversize() {
    let mut v: Value = serde_json::from_slice(STAGE).unwrap();
    v["schema"] = json!(2);
    assert!(interop::Queue::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    let mut v: Value = serde_json::from_slice(STAGE).unwrap();
    v["models"]["fixture-tv"]["commands"][2]["timings_us"][0] = json!(0);
    assert!(interop::Queue::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    let mut v: Value = serde_json::from_slice(STAGE).unwrap();
    v["models"]["fixture-tv"]["commands"][1]["id"] = json!("power");
    assert!(interop::Queue::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    assert!(interop::Queue::decode(&vec![b' '; interop::STAGING_CAPACITY + 1]).is_err());
}
#[test]
fn recover_python_wire_vectors() {
    let vectors: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/python-ir-wire-vectors.json")).unwrap();
    for v in vectors {
        let (kind, payload) = catalog::encode(&v["command"]).unwrap();
        let c = interop::recover_command("IR", "x", kind, &payload).unwrap();
        assert_eq!(catalog::encode(&c).unwrap(), (kind, payload));
    }
    for cmd in [
        json!({"kind":"udp","host":"192.168.1.20","port":1234,"data_hex":"0102"}),
        json!({"kind":"ble","peer":"01:02:03:04:05:06","address_type":1,"handle":5,"data_hex":"02"}),
    ] {
        let (kind, payload) = catalog::encode(&cmd).unwrap();
        let c = interop::recover_command("Wireless", "x", kind, &payload).unwrap();
        assert_eq!(catalog::encode(&c).unwrap(), (kind, payload));
    }
}
fn current() -> Workspace {
    let cmds = [
        json!({"kind":"parameters","protocol":"NEC1","parameters":{"device":1,"subdevice":null,"function":2}}),
        json!({"kind":"udp","host":"192.168.1.20","port":1234,"data_hex":"0102"}),
    ];
    let records = cmds
        .iter()
        .enumerate()
        .map(|(n, c)| {
            let (k, b) = catalog::encode(c).unwrap();
            (format!("Cmd {n}"), k, b)
        })
        .collect::<Vec<_>>();
    let mut p = Project::from_base(&layout::make_base("Watch TV", &records).unwrap()).unwrap();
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
    let macro_idx =
        picorem_studio::workspace::append_command(&mut p, "Macro", 3, &[0, 0, 0, 1, 50, 0])
            .unwrap();
    p.base[43] = macro_idx;
    let mut gesture = Widget::new(10, 0, 10);
    gesture.gesture = [0, 1, 255, 255, 0, 255];
    p.pages[0].widgets.push(gesture);
    p.compile().unwrap();
    let c = Context::new(p, "Test".into());
    let selected = Some(c.id.clone());
    Workspace {
        contexts: vec![c],
        selected,
        ..Default::default()
    }
}
#[test]
fn current_projection_retains_payloads_keys_sequences_identity_and_gestures_as_tiles() {
    let w = current();
    let q = interop::Queue::decode(STAGE).unwrap();
    let export = interop::project_python_workspace(&w, &q).unwrap();
    let v: Value = serde_json::from_slice(&export).unwrap();
    let settings = &v["payload"]["settings"]["payload"];
    let ctx = settings["activities"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(ctx["control_macros"]["Power"].as_array().unwrap().len(), 2);
    assert_eq!(ctx["layout"].as_array().unwrap().len(), 5);
    assert!(ctx["sequence"][0]["retain"]
        .as_str()
        .unwrap()
        .starts_with('#'));
    let (copy, issues) = interop::decode_python_bundle(&export).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let orig = &w.contexts[0].project;
    let recovered = &copy.contexts[0].project;
    let a = layout::base_info(&orig.base).unwrap();
    let b = layout::base_info(&recovered.base).unwrap();
    assert_eq!(
        &orig.base[a.ext + 4..a.ext + 20],
        &recovered.base[b.ext + 4..b.ext + 20]
    );
    assert_eq!(
        studio_tools::macro_steps(orig, orig.base[43] as usize)
            .unwrap()
            .len(),
        studio_tools::macro_steps(recovered, recovered.base[43] as usize)
            .unwrap()
            .len()
    );
    let (start, stop) = layout::activity_steps(&recovered.base).unwrap();
    assert_eq!(start[0].delay_ms, 150);
    assert_eq!(stop[0].delay_ms, 200);
    assert_eq!(start[0].retain, studio_tools::retain_tag("TV").unwrap());
    if let Ok(dir) = std::env::var("PICOREM_INTEROP_TEST_EXPORT") {
        std::fs::write(
            std::path::Path::new(&dir).join("native-projection.json"),
            export,
        )
        .unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join("native-staged-ir.json"),
            q.ir_backup().unwrap(),
        )
        .unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join("native-original-export.json"),
            interop::encode_python_bundle(&interop::decode_python_bundle(BUNDLE).unwrap().0)
                .unwrap(),
        )
        .unwrap();
    }
}
