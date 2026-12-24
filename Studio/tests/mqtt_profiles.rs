use picorem_studio::{
    ble_hid,catalog,command_manager,device,discovery,hybrid_layout,interop,layout,
    learned,mqtt,native_backup,studio_tools,workspace,
};
use serde_json::json;

#[test]
fn mixed_profiles_recovery_activity_and_native_backup(){
    let b=mqtt::publish(2,1,false,"house/lights/set",b"ON").unwrap();
    let v=mqtt::record("Lights on","mqtt-1",&b).unwrap();
    let mut m=mqtt::model("Example","Room controls",v.clone()).unwrap();
    m.commands.push(json!({"id":"ir-1","name":"Power","kind":"parameters","protocol":"NEC1","parameters":{"device":1,"function":2}}));
    let host=ble_hid::Host::new("AA:BB:CC:DD:EE:FF",1,"TV").unwrap();
    m.commands.push(ble_hid::preset(&host,0).unwrap());
    let plan=hybrid_layout::device(&m,"Room controls",&[true,true,true],hybrid_layout::Navigation::Buttons).unwrap();
    let mut p=plan.project;
    let i=layout::base_info(&p.base).unwrap();
    assert_eq!(i.routes,vec![5,0,4]);
    assert_eq!(i.routes[p.base[43] as usize],0);
    assert_eq!(plan.coverage.physical+plan.coverage.touchscreen+plan.coverage.aliases,3);
    let compiled=p.compile().unwrap();
    assert!(device::check_route_support(&compiled,ble_hid::CAP).is_err());
    assert!(device::check_route_support(&compiled,mqtt::CAP).is_err());
    assert!(device::check_route_support(&compiled,mqtt::CAP|ble_hid::CAP).is_ok());
    assert_eq!(layout::Project::decode(&compiled).unwrap().compile().unwrap(),compiled);
    assert!(command_manager::leaf_valid(mqtt::ROUTE,&b));
    let r=interop::recover_command("Lights on","r",mqtt::ROUTE,&b).unwrap();
    assert_eq!(catalog::encode(&r).unwrap(),(mqtt::ROUTE,b.clone()));
    assert!(interop::subset(&m,&[0]).is_err());
    assert!(learned::add_model(&mut Default::default(),&m,&[0]).is_err());
    // Add a macro and activity steps after promoting the project to an activity.
    p.base=layout::set_activity(&p.base,true,&[layout::ActivityStep{command:0,delay_ms:100,retain:[0;8]}],&[]).unwrap();
    let seq=workspace::append_command(&mut p,"Scene",3,&[0,0,0,1,50,0,2,0,0]).unwrap();
    assert_eq!(studio_tools::macro_steps(&p,seq as usize).unwrap(),vec![(0,0),(1,50),(2,0)]);
    let bytes=p.compile().unwrap();
    assert_eq!(layout::Project::decode(&bytes).unwrap().base,p.base);
    let mut w=workspace::Workspace::default();
    let context=workspace::Context::new(p.clone(),String::new());
    w.selected=Some(context.id.clone());w.contexts.push(context);
    let backup=native_backup::Bundle{workspace:w,models:vec![m.clone()],staging:Default::default()};
    let restored=native_backup::Bundle::decode(&backup.encode().unwrap()).unwrap();
    assert_eq!(restored.workspace.contexts[0].project,p);
    assert_eq!(restored.models[0].commands,m.commands);
    assert!(interop::project_python_workspace(&restored.workspace,&restored.staging).is_err());
}
#[test]
fn catalog_scopes_and_validation(){
    let mut m=mqtt::model("Maker","Lamp",mqtt::record("Switch","a",&mqtt::publish(0,0,false,"lamp",&[]).unwrap()).unwrap()).unwrap();
    let mut invalid=m.commands[0].clone();invalid["password"]=json!("not a command field");
    assert!(mqtt::encode(&invalid).is_err());
    let mut models=vec![m.clone()];m.source="local-studio:picorem-mqtt".into();models.push(m.clone());
    m.source="other".into();m.category="TV".into();models.push(m);
    let (rows,_)=discovery::local_matches(&models,&discovery::Search{transport:discovery::Transport::Mqtt,query:"Switch".into(),..Default::default()});
    assert_eq!(rows.len(),2);
    assert!(!discovery::Transport::Infrared.accepts(mqtt::SOURCE,"Imported"));
}
