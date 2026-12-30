use crab_core::{Library,LocalValues,Project,ParamValue};
use std::path::Path;
#[test]
fn existing_project_defaults_off_and_reuses_only_controller_credentials(){
    let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib,_)=Library::load(root.join("library")).unwrap();
    let mut p=Project::load(root.join("examples/mqtt")).unwrap();
    assert!(p.mqtt_enabled());assert!(!p.mqtt_ota_enabled());
    let mut local=LocalValues::default();
    local.set("mqtt","password","broker.hivemq.com","local-test-password");
    assert!(p.mqtt_maintenance_broker(&lib,&local).unwrap().is_none());
    p.config.run.mqtt_ota_enabled=true;
    let b=p.mqtt_maintenance_broker(&lib,&local).unwrap().unwrap();
    assert_eq!(b.host,"broker.hivemq.com");assert_eq!(b.port,1883);assert_eq!(b.user,"device");assert_eq!(b.password,"local-test-password");
    // Disabling ordinary MQTT suppresses OTA but keeps the project choice.
    p.config.run.mqtt_enabled=Some(false);
    assert!(!p.mqtt_ota_enabled());assert!(p.config.run.mqtt_ota_enabled);
    assert!(p.mqtt_maintenance_broker(&lib,&local).unwrap().is_none());
    p.config.run.mqtt_enabled=Some(true);
    assert!(p.mqtt_ota_enabled());
    let block=p.logic.blocks.iter_mut().find(|b|b.kind=="mqtt").unwrap();
    block.params.insert("broker".into(),ParamValue::Text("other.example".into()));
    assert_eq!(p.mqtt_maintenance_broker(&lib,&local).unwrap().unwrap().password,"");
    let encoded=toml::to_string(&p.config.run).unwrap();
    assert!(encoded.contains("mqtt_ota_enabled = true"));assert!(!encoded.contains("local-test-password"));
    let old:crab_core::RunConfig=toml::from_str("period_ms = 10").unwrap();assert!(!old.mqtt_ota_enabled);
}
