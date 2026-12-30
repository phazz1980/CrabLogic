//! Synthetic deterministic interoperability fixture. Never use these keys on hardware.
use crab_update::{manifest::{Core,Manifest},preflight::{Inventory,OtaState,Rights,Slot},recovery::{Backup,Journal,Layout,Plan,SignedPackage,Transaction,LAYOUT,RECOVERY_BYTES}};
use p256::ecdsa::{signature::Signer,Signature,SigningKey};
use sha2::{Digest,Sha256};
use std::{fs,path::Path};
fn hash(data:&[u8])->[u8;32]{Sha256::digest(data).into()}
fn hex(data:&[u8])->String{data.iter().map(|b|format!("{b:02x}")).collect()}
fn write(out:&Path,n:&str,b:&[u8]){fs::write(out.join(n),b).unwrap();}
fn raw_binding(inv:&Inventory,main:&[u8],rec:&[u8])->[u8;32]{
 let mut h=Sha256::new();h.update(b"CrabLogic/transient4-v1\0");
 h.update(hash(main));h.update(hash(rec));h.update(inv.board_id.as_bytes());
 h.update(inv.sequence.to_le_bytes());h.update(inv.security_epoch.to_le_bytes());h.update(inv.core_sha256);
 for x in [0x10000u32,0x270000,0x260000,RECOVERY_BYTES]{h.update(x.to_le_bytes());}
 h.finalize().into()
}
fn package(id:&str,payload:&[u8],version:&str)->Manifest{
 Manifest{schema:1,release:"test-release".into(),sequence:2,security_epoch:2,chip:"esp32c6".into(),cpu:"rv32imc".into(),
 layout:LAYOUT.into(),flash_min_bytes:4<<20,profile_id:"full".into(),runtime:"idf53".into(),signing_key_id:id.into(),
 core:Some(Core{version:version.into(),build_id:id.into(),abi:1,service_abi:1,size:payload.len() as u32,sha256:hex(&hash(payload)),file:"image.bin".into()}),components:vec![]}
}
fn signed(out:&Path,name:&str,raw:&[u8],key:&SigningKey)->[u8;64]{
 let sig:Signature=key.sign(raw);let sig:[u8;64]=sig.to_bytes().into();
 write(out,&format!("{name}.json"),raw);write(out,&format!("{name}.sig"),&sig);sig
}
fn main(){
 let out=std::env::args().nth(1).expect("fixture output dir");let out=Path::new(&out);fs::create_dir_all(out).unwrap();
 let data:Vec<u8>=(0..6144).map(|i| (i%251) as u8).collect();
 let main_data=data.as_slice();
 let rec_data=b"synthetic recovery";
 let main_key=SigningKey::from_bytes((&[7u8;32]).into()).unwrap();
 let rec_key=SigningKey::from_bytes((&[8u8;32]).into()).unwrap();
 let inv=Inventory{board_id:"test-board".into(),update_v1:true,chip:"esp32c6".into(),cpu:"rv32imc".into(),
 layout:LAYOUT.into(),profile_id:"full".into(),runtime:"idf53".into(),flash_bytes:4<<20,
 core_version:"1.0.0-rc.2+001".into(),core_build_id:"old".into(),core_sha256:hash(b"synthetic old main"),
 core_abi:1,service_abi:1,security_epoch:1,sequence:1,core_slot_bytes:RECOVERY_BYTES,core_rollback_available:false,
 component_staging_bytes:0,rollback_reserve_bytes:0,allowed_capabilities:vec![],transport:"direct".into(),
 metadata_free_bytes:4096,metadata_required_bytes:256,components:vec![],previous_core:None,previous_components:vec![],
 running_slot:Slot::A,ota_state:OtaState::Valid,transaction:None,transaction_active:false};
 let m=package("release",main_data,"1.0.0-rc.10+01");let r=package("recovery",rec_data,"0.1.0");
 // Deliberately preserve noncanonical pretty whitespace and escaped ASCII field name/value.
 let raw=serde_json::to_string_pretty(&m).unwrap().replace("\"schema\"","\"sch\\u0065ma\"").replace("\"test-release\"","\"test-\\u0072elease\"");
 let rr=serde_json::to_vec(&r).unwrap();
 let ms=signed(out,"main",raw.as_bytes(),&main_key);let rs=signed(out,"recovery",&rr,&rec_key);
 let plan=Plan::authorize(&inv,Rights{authenticated:true,core:true,components:true},
 Layout{main_offset:0x10000,recovery_offset:0x270000,main_bytes:0x260000,recovery_bytes:RECOVERY_BYTES},
 SignedPackage{manifest:raw.as_bytes(),signature:&ms,key_id:"release",key:main_key.verifying_key()},
 SignedPackage{manifest:&rr,signature:&rs,key_id:"recovery",key:rec_key.verifying_key()}).unwrap();
 plan.verify_images(&main_data[..],&rec_data[..]).unwrap();
 let journal=Journal::begin(&plan,Transaction{generation:2,id:[1;16]},1,Backup{bytes:1,sha256:hash(b"x")}).unwrap();
 let j=serde_json::to_value(&journal).unwrap();let binding:Vec<u8>=serde_json::from_value(j["binding"].clone()).unwrap();
 assert_eq!(binding,raw_binding(&inv,raw.as_bytes(),&rr));
 write(out,"binding.fixture",&binding);write(out,"base.fixture",&inv.core_sha256);
 write(out,"main.pub",main_key.verifying_key().to_encoded_point(false).as_bytes());write(out,"recovery.pub",rec_key.verifying_key().to_encoded_point(false).as_bytes());
 write(out,"main.payload",main_data);write(out,"recovery.payload",rec_data);
 println!("Rust Plan + Journal multichunk synthetic fixture verified.");
}
