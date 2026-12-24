//! Graphite & Iris Studio pages for USB-only broker management and local
//! MQTT catalog entries. This state is never serialized to disk.
use super::*;
use serde_json::Value;

pub(super) struct State {
    brokers: Vec<mqtt::BrokerMeta>,
    broker_slot:u8,
    host:String,
    port:u16,
    username:String,
    password:String,
    tls:bool,
    private_ca:bool,
    clear_auth:bool,
    broker_confirm:bool,
    ca_confirm:bool,
    model_path:Option<String>,
    brand:String,
    model:String,
    selected:Option<usize>,
    name:String,
    slot:u8,
    topic:String,
    payload:String,
    binary:bool,
    qos:u8,
    retain:bool,
    edit_confirm:bool,
    test_confirm:bool,
    test_join:bool,
    test_ssid:String,
    test_password:String,
}
impl Default for State {
    fn default()->Self{
        Self{
            brokers:vec![],broker_slot:0,host:String::new(),port:1883,username:String::new(),password:String::new(),
            tls:false,private_ca:false,clear_auth:false,broker_confirm:false,ca_confirm:false,
            model_path:None,brand:"Custom".into(),model:String::new(),selected:None,name:String::new(),slot:0,
            topic:String::new(),payload:String::new(),binary:false,qos:1,retain:false,edit_confirm:false,test_confirm:false,
            test_join:false,test_ssid:String::new(),test_password:String::new(),
        }
    }
}
fn wipe(s:&mut String){let mut b=std::mem::take(s).into_bytes();b.fill(0);}
impl State{
    pub(super) fn update_brokers(&mut self,rows:Vec<mqtt::BrokerMeta>){
        for r in rows{self.brokers.retain(|m|m.slot!=r.slot);self.brokers.push(r);}
        self.brokers.sort_by_key(|m|m.slot);
        self.broker_confirm=false;
    }
    pub(super) fn reset_test_approval(&mut self){self.test_confirm=false;self.broker_confirm=false;self.ca_confirm=false;self.edit_confirm=false;wipe(&mut self.password);wipe(&mut self.test_password);}
    pub(super) fn reset_remote(&mut self){
        self.brokers.clear();self.broker_confirm=false;self.ca_confirm=false;self.test_confirm=false;
        wipe(&mut self.password);wipe(&mut self.test_password);self.username.clear();
    }
    fn reset_broker(&mut self){
        self.host.clear();self.port=1883;self.username.clear();wipe(&mut self.password);
        self.tls=false;self.private_ca=false;self.clear_auth=false;self.broker_confirm=false;
    }
    pub(super) fn new_device(&mut self){
        self.model_path=None;self.selected=None;self.brand="Custom".into();self.model.clear();self.name.clear();
        self.topic.clear();self.payload.clear();self.binary=false;self.slot=0;self.qos=1;self.retain=false;
        self.edit_confirm=false;self.test_confirm=false;wipe(&mut self.test_password);
    }
    fn load(&mut self,v:&Value)->Result<()>{
        let b=mqtt::encode(v)?;
        let n=picorem_studio::u16le(&b,4) as usize;
        self.name=v["name"].as_str().unwrap_or("Command").into();
        self.slot=b[1];self.qos=b[2];self.retain=b[3]!=0;
        self.topic=std::str::from_utf8(&b[8..8+n]).unwrap().into();
        let data=&b[8+n..];
        match std::str::from_utf8(data){
            Ok(t) if !t.chars().any(|c|c.is_control() && !matches!(c,'\n'|'\r'|'\t'))=>{self.payload=t.into();self.binary=false;}
            _=>{self.payload=mqtt::hex(data);self.binary=true;}
        }
        self.edit_confirm=false;self.test_confirm=false;
        Ok(())
    }
    fn bytes(&self)->Result<Vec<u8>>{
        let p=if self.binary{mqtt::parse_hex(&self.payload)?}else{self.payload.as_bytes().to_vec()};
        mqtt::publish(self.slot,self.qos,self.retain,&self.topic,&p)
    }
    fn record(&self)->Result<Value>{
        let name=self.name.trim();
        if name.is_empty() || name.chars().count()>100{return Err("Enter a command name (1–100 characters)".into());}
        mqtt::record(name,&uuid::Uuid::new_v4().to_string(),&self.bytes()?)
    }
}
fn slot_picker(ui:&mut egui::Ui,id:&str,slot:&mut u8)->bool{
    let before=*slot;
    egui::ComboBox::from_id_salt(id).selected_text(format!("Broker {}",*slot+1)).show_ui(ui,|ui|{
        for n in 0..mqtt::SLOTS{ui.selectable_value(slot,n,format!("Broker {}",n+1));}
    });
    before!=*slot
}
impl Studio{
    pub(super) fn mqtt_broker_ui(&mut self,ui:&mut egui::Ui){
        ui.label("Four broker slots stored on the ESP32-S3. Profiles reference slots, never credentials.");
        if self.wifi || self.port.is_empty(){
            ui.weak("Select PicoRem's USB port in My PicoRem to read or change broker settings.");
            return;
        }
        let idle=self.worker.is_none();
        ui.add_enabled_ui(idle,|ui|{
            if ui.button("Read broker slots").clicked(){
                self.mqtt_ui.brokers.clear();self.mqtt_ui.broker_confirm=false;
                self.run(|c|mqtt_bridge::read(c).map(|rows|Worker::MqttBrokers(rows,"MQTT broker metadata refreshed".into())));
            }
            for n in 0..mqtt::SLOTS{
                let label=match self.mqtt_ui.brokers.iter().find(|b|b.slot==n){
                    Some(b) if b.present=>format!("{}:{} · {}{}",b.host,b.port,if b.flags&1!=0{"TLS"}else{"TCP"},if b.auth{" · login stored"}else{""}),
                    Some(_)=>"Not configured".into(),None=>"Not read".into(),
                };
                ui.label(format!("Broker {} · {label}",n+1));
            }
            ui.separator();
            if slot_picker(ui,"mqtt-broker-slot",&mut self.mqtt_ui.broker_slot){self.mqtt_ui.reset_broker();}
            let slot=self.mqtt_ui.broker_slot;
            if let Some(b)=self.mqtt_ui.brokers.iter().find(|b|b.slot==slot && b.present).cloned(){
                if ui.button("Load host and transport").clicked(){
                    self.mqtt_ui.reset_broker();self.mqtt_ui.host=b.host;self.mqtt_ui.port=b.port;
                    self.mqtt_ui.tls=b.flags&1!=0;self.mqtt_ui.private_ca=b.flags&4!=0;
                    // Cleartext login consent must be deliberate each time.
                }
            }
            let mut changed=false;
            ui.horizontal_wrapped(|ui|{
                ui.label("Broker host");
                changed|=ui.add(egui::TextEdit::singleline(&mut self.mqtt_ui.host).hint_text("broker.local or IPv4")).changed();
                ui.label("Port");changed|=ui.add(egui::DragValue::new(&mut self.mqtt_ui.port).range(1..=65535)).changed();
            });
            ui.horizontal_wrapped(|ui|{
                if ui.selectable_value(&mut self.mqtt_ui.tls,false,"TCP").changed(){
                    self.mqtt_ui.port=1883;self.mqtt_ui.private_ca=false;changed=true;
                }
                if ui.selectable_value(&mut self.mqtt_ui.tls,true,"Verified TLS").changed(){
                    self.mqtt_ui.port=8883;self.mqtt_ui.clear_auth=false;changed=true;
                }
            });
            if self.mqtt_ui.tls{
                changed|=ui.checkbox(&mut self.mqtt_ui.private_ca,"Use uploaded private CA instead of SDK bundle").changed();
            }else{
                ui.weak("TCP is unencrypted.");
                changed|=ui.checkbox(&mut self.mqtt_ui.clear_auth,"Allow login over unencrypted TCP").changed();
            }
            ui.label("Username (optional)");changed|=ui.text_edit_singleline(&mut self.mqtt_ui.username).changed();
            ui.label("Password (write-only)");changed|=ui.add(egui::TextEdit::singleline(&mut self.mqtt_ui.password).password(true)).changed();
            ui.weak("Replacing a slot replaces the entire record. Re-enter login if required; blank fields remove the old login. Passwords are not recoverable or included in Studio backups. Modem NVS is not encrypted.");
            if changed{self.mqtt_ui.broker_confirm=false;}
            let f=&self.mqtt_ui;
            let flags=(f.tls as u8) | (((!f.tls && f.clear_auth) as u8) << 1) | (((f.tls && f.private_ca) as u8) << 2);
            let body=mqtt::broker(slot,flags,&f.host,f.port,&f.username,&f.password);
            if let Err(e)=&body{if !f.host.is_empty(){ui.weak(e);}}
            ui.checkbox(&mut self.mqtt_ui.broker_confirm,format!("Approve replacing or clearing broker slot {} on this PicoRem",slot+1));
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.mqtt_ui.broker_confirm&&body.is_ok(),egui::Button::new("Save & verify broker")).clicked(){
                    if let Ok(body)=body{
                        wipe(&mut self.mqtt_ui.password);self.mqtt_ui.username.clear();self.mqtt_ui.broker_confirm=false;
                        self.run(move|c|mqtt_bridge::configure(c,body).map(|(m,s)|Worker::MqttBrokers(m,s)));
                    }
                }
                if ui.add_enabled(self.mqtt_ui.broker_confirm,egui::Button::new("Clear broker slot")).clicked(){
                    self.mqtt_ui.broker_confirm=false;self.mqtt_ui.reset_broker();
                    self.run(move|c|mqtt_bridge::clear(c,slot).map(|(m,s)|Worker::MqttBrokers(m,s)));
                }
            });
            ui.collapsing("TLS trust and clock",|ui|{
                ui.weak("TLS checks broker identity and certificate dates. Clock and private CA must be provisioned after modem reset; the CA is global and RAM-only.");
                if ui.button("Set modem UTC from PC").clicked(){self.run(|c|mqtt_bridge::set_clock(c).map(Worker::Message));}
                ui.checkbox(&mut self.mqtt_ui.ca_confirm,"Approve changing modem's shared private CA");
                if ui.add_enabled(self.mqtt_ui.ca_confirm,egui::Button::new("Upload PEM CA…")).clicked(){
                    self.mqtt_ui.ca_confirm=false;
                    if let Some(p)=rfd::FileDialog::new().add_filter("PEM certificate",&["pem","crt","cer"]).pick_file(){
                        let r=native_backup::bounded(&p,4096);
                        if let Some(b)=self.report(r){self.run(move|c|mqtt_bridge::private_ca(c,Some(b)).map(Worker::Message));}
                    }
                }
                if ui.add_enabled(self.mqtt_ui.ca_confirm,egui::Button::new("Clear private CA")).clicked(){
                    self.mqtt_ui.ca_confirm=false;self.run(|c|mqtt_bridge::private_ca(c,None).map(Worker::Message));
                }
            });
        });
        if !idle{ui.spinner();}
    }

    pub(super) fn mqtt_open_selected(&mut self,index:usize){
        if let Some(m)=self.cat.models.get(index).cloned(){
            self.mqtt_ui.new_device();
            self.mqtt_ui.brand=m.brand.clone();self.mqtt_ui.model=m.model.clone();
            if m.source==mqtt::SOURCE{self.mqtt_ui.model_path=Some(m.path.clone());}
            if let Some((n,v))=m.commands.iter().enumerate().find(|(_,v)|mqtt::encode(v).is_ok()){
                let _=self.mqtt_ui.load(v);
                if m.source==mqtt::SOURCE{self.mqtt_ui.selected=Some(n);}
            }
            self.library_tool=Some(LibraryTool::Mqtt);
        }
    }
    fn mqtt_show_model(&mut self,i:usize){
        self.set_library_scope(LibraryScope::Mqtt);
        self.query.clear();if self.db_active{self.refresh_db();}
        self.select_model(i);self.tab=4;self.library_tool=None;
    }
    pub(super) fn mqtt_mapping_ui(&mut self,ui:&mut egui::Ui){
        ui.label("Define a device using documented MQTT topics and payloads. No universal MQTT command set or automatic appliance discovery.");
        let ready=self.catalog_backup_idle()&&self.catalog_error.is_none()&&self.restore_error.is_none();
        let choices:Vec<_>=self.cat.models.iter().filter(|m|m.source==mqtt::SOURCE).map(|m|(m.path.clone(),format!("{} {}",m.brand,m.model))).collect();
        let old=self.mqtt_ui.model_path.clone();
        egui::ComboBox::from_id_salt("mqtt-device").selected_text(choices.iter().find(|(p,_)|Some(p)==self.mqtt_ui.model_path.as_ref()).map(|(_,n)|n.as_str()).unwrap_or("New MQTT device")).show_ui(ui,|ui|{
            ui.selectable_value(&mut self.mqtt_ui.model_path,None,"New MQTT device");
            for (p,n) in &choices{ui.selectable_value(&mut self.mqtt_ui.model_path,Some(p.clone()),n);}
        });
        if old!=self.mqtt_ui.model_path{
            let path=self.mqtt_ui.model_path.clone();
            self.mqtt_ui.new_device();
            if let Some(m)=self.cat.models.iter().find(|m|Some(&m.path)==path.as_ref()&&m.source==mqtt::SOURCE){
                self.mqtt_ui.brand=m.brand.clone();self.mqtt_ui.model=m.model.clone();self.mqtt_ui.model_path=path;
            }
        }
        let index=self.mqtt_ui.model_path.as_ref().and_then(|p|self.cat.models.iter().position(|m|m.source==mqtt::SOURCE && &m.path==p));
        ui.horizontal_wrapped(|ui|{
            ui.label("Manufacturer");ui.add_enabled(index.is_none(),egui::TextEdit::singleline(&mut self.mqtt_ui.brand).desired_width(130.));
            ui.label("Device");ui.add_enabled(index.is_none(),egui::TextEdit::singleline(&mut self.mqtt_ui.model).desired_width(190.));
        });
        if let Some(i)=index{
            let commands=self.cat.models[i].commands.clone();
            let old=self.mqtt_ui.selected;
            egui::ComboBox::from_id_salt("mqtt-mapping").selected_text(old.and_then(|n|commands.get(n)).and_then(|v|v["name"].as_str()).unwrap_or("New mapping")).show_ui(ui,|ui|{
                ui.selectable_value(&mut self.mqtt_ui.selected,None,"New mapping");
                for (n,v) in commands.iter().enumerate(){
                    ui.selectable_value(&mut self.mqtt_ui.selected,Some(n),v["name"].as_str().unwrap_or("Command"));
                }
            });
            if old!=self.mqtt_ui.selected{
                self.mqtt_ui.edit_confirm=false;self.mqtt_ui.test_confirm=false;
                if let Some(v)=self.mqtt_ui.selected.and_then(|n|commands.get(n)){
                    let r=self.mqtt_ui.load(v);self.report(r);
                }else{self.mqtt_ui.name.clear();self.mqtt_ui.topic.clear();self.mqtt_ui.payload.clear();self.mqtt_ui.retain=false;}
            }
        }
        ui.separator();
        let mut changed=false;
        ui.horizontal_wrapped(|ui|{
            ui.label("Command name");changed|=ui.text_edit_singleline(&mut self.mqtt_ui.name).changed();
            changed|=slot_picker(ui,"mqtt-command-slot",&mut self.mqtt_ui.slot);
        });
        if let Some(m)=self.mqtt_ui.brokers.iter().find(|b|b.slot==self.mqtt_ui.slot){
            if m.present{ui.weak(format!("Last read: {}:{}",m.host,m.port));}
            else{ui.weak("This slot was empty on the last broker read.");}
        }
        ui.label("Publish topic (UTF-8)");changed|=ui.text_edit_singleline(&mut self.mqtt_ui.topic).changed();
        ui.horizontal_wrapped(|ui|{
            ui.label("Payload format");
            changed|=ui.selectable_value(&mut self.mqtt_ui.binary,false,"Text / JSON").changed();
            changed|=ui.selectable_value(&mut self.mqtt_ui.binary,true,"Hex bytes").changed();
            changed|=ui.selectable_value(&mut self.mqtt_ui.qos,0,"QoS 0").changed();
            changed|=ui.selectable_value(&mut self.mqtt_ui.qos,1,"QoS 1").changed();
            changed|=ui.checkbox(&mut self.mqtt_ui.retain,"Retain").changed();
        });
        changed|=ui.add(egui::TextEdit::multiline(&mut self.mqtt_ui.payload).desired_rows(3).desired_width(f32::INFINITY)).changed();
        if changed{self.mqtt_ui.edit_confirm=false;self.mqtt_ui.test_confirm=false;}
        ui.weak("Topic and payload bytes are stored in profiles and backups. Never put broker credentials or other secrets here. Retain can persist a message on the broker.");
        let record=self.mqtt_ui.record();
        match &record{Ok(v)=>{ui.weak(format!("{} topic bytes · {} payload bytes",self.mqtt_ui.topic.len(),v["data_hex"].as_str().unwrap_or("").len()/2));},Err(e)=>{ui.weak(e);}}
        let selected=self.mqtt_ui.selected;
        ui.horizontal_wrapped(|ui|{
            if ui.add_enabled(ready&&record.is_ok(),egui::Button::new(if index.is_some(){"Add mapping to device"}else{"Save MQTT device"})).clicked(){
                if let Ok(v)=record.clone(){
                    let result=(||->Result<usize>{
                        let mut models=self.cat.models.clone();
                        let i=if let Some(i)=index{
                            if models[i].commands.len()>=4096{return Err("Catalog mapping limit reached".into());}
                            let b=mqtt::encode(&v)?;
                            if models[i].commands.iter().any(|c|c["name"]==v["name"]&&mqtt::encode(c).ok()==Some(b.clone())){
                                return Err("This mapping is already in the device catalog".into());
                            }
                            models[i].commands.push(v);i
                        }else{
                            models.push(mqtt::model(&self.mqtt_ui.brand,&self.mqtt_ui.model,v)?);models.len()-1
                        };
                        self.commit_catalog(models)?;Ok(i)
                    })();
                    if let Some(i)=self.report(result){
                        self.mqtt_ui.model_path=Some(self.cat.models[i].path.clone());
                        self.mqtt_ui.selected=Some(self.cat.models[i].commands.len()-1);
                        if self.model==Some(i){self.select_model(i);}
                        self.status="MQTT mapping saved locally. Open device to preview or create a profile.".into();
                    }
                }
            }
            if let Some(i)=index{
                if ui.button("Open device in library").clicked(){self.mqtt_show_model(i);}
            }
            if ui.add_enabled(self.ws.selected.is_some()&&record.is_ok(),egui::Button::new("Add to current profile")).clicked(){
                if let Ok(v)=record.clone(){
                    let mut p=self.project.clone();
                    let r=encode(&v).and_then(|(k,b)|workspace::append_command(&mut p,&self.mqtt_ui.name,k,&b)).and_then(|_|self.apply_command_change(p,"MQTT command added; use Suggest layout or assign controls manually.".into()));
                    self.report(r);
                }
            }
        });
        if let (Some(i),Some(n))=(index,selected){
            let count=self.cat.models[i].commands.len();
            if n<count{
                ui.checkbox(&mut self.mqtt_ui.edit_confirm,"Approve updating or removing selected catalog mapping (existing profiles unchanged)");
                ui.horizontal_wrapped(|ui|{
                    if ui.add_enabled(ready&&self.mqtt_ui.edit_confirm&&record.is_ok(),egui::Button::new("Update mapping")).clicked(){
                        if let Ok(mut v)=record.clone(){
                            let mut next=self.cat.models.clone();v["id"]=next[i].commands[n]["id"].clone();next[i].commands[n]=v;
                            let r=self.commit_catalog(next);if self.report(r).is_some(){
                                self.mqtt_ui.edit_confirm=false;if self.model==Some(i){self.select_model(i);}self.status="MQTT catalog mapping updated; installed profiles unchanged.".into();
                            }
                        }
                    }
                    if ui.add_enabled(ready&&self.mqtt_ui.edit_confirm&&count>1,egui::Button::new("Remove mapping")).clicked(){
                        let mut next=self.cat.models.clone();next[i].commands.remove(n);
                        let r=self.commit_catalog(next);if self.report(r).is_some(){
                            self.mqtt_ui.selected=None;self.mqtt_ui.edit_confirm=false;if self.model==Some(i){self.select_model(i);}self.status="MQTT catalog mapping removed; installed profiles unchanged.".into();
                        }
                    }
                });
            }
        }
        ui.collapsing("Recover or test MQTT mappings",|ui|{
            if ui.add_enabled(ready&&self.ws.selected.is_some(),egui::Button::new("Catalog MQTT commands from current profile")).clicked(){
                let r=(||->Result<usize>{
                    let commands=command_manager::commands(&self.project)?;
                    let mut records=vec![];
                    for c in commands.iter().filter(|c|c.kind==mqtt::ROUTE){
                        records.push(mqtt::record(&c.name,&uuid::Uuid::new_v4().to_string(),&c.payload)?);
                    }
                    if records.is_empty(){return Err("Current profile has no MQTT mappings".into());}
                    let mut m=mqtt::model("Recovered",&self.project.name,records[0].clone())?;m.commands=records;
                    let mut next=self.cat.models.clone();next.push(m);let i=next.len()-1;self.commit_catalog(next)?;Ok(i)
                })();
                if let Some(i)=self.report(r){self.mqtt_open_selected(i);self.status="MQTT publish records recovered locally; broker login was not read.".into();}
            }
            ui.weak("Installed profiles use saved Wi-Fi automatically. USB tests need a joined modem; optional explicit test join re-enters the saved network login and may update that password.");
            let mut tchanged=ui.checkbox(&mut self.mqtt_ui.test_join,"Rejoin saved Wi-Fi for this test if needed").changed();
            if self.mqtt_ui.test_join {
                ui.label("Exact saved SSID");
                tchanged|=ui.text_edit_singleline(&mut self.mqtt_ui.test_ssid).changed();
                tchanged|=ui.add(egui::TextEdit::singleline(&mut self.mqtt_ui.test_password).password(true).hint_text("Saved Wi-Fi password")).changed();
            }
            if tchanged{self.mqtt_ui.test_confirm=false;}
            ui.checkbox(&mut self.mqtt_ui.test_confirm,"Approve this exact one-shot publish (and test join if selected)");
            if ui.add_enabled(self.worker.is_none()&&!self.wifi&&!self.port.is_empty()&&self.mqtt_ui.test_confirm&&record.is_ok(),egui::Button::new("Publish test once")).clicked(){
                let r=self.mqtt_ui.bytes();
                if let Some(b)=self.report(r){
                    let join=if self.mqtt_ui.test_join{Some(mqtt_bridge::TestJoin{ssid:self.mqtt_ui.test_ssid.clone(),password:std::mem::take(&mut self.mqtt_ui.test_password)})}else{None};
                    self.mqtt_ui.test_confirm=false;
                    self.run(move|c|mqtt_bridge::test(c,&b,join).map(Worker::Message));
                }
            }
        });
        if ui.button("Configure broker slots…").clicked(){self.library_tool=Some(LibraryTool::MqttBrokers);}
    }
}
