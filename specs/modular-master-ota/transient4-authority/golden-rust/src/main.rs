//! Synthetic deterministic interoperability fixture. Never use these keys on hardware.
use crab_update::{manifest::{Core,Manifest},preflight::{Inventory,OtaState,Rights,Slot},recovery::{Backup,Evidence,Proof,Layout,Plan,SignedPackage,Transaction,LAYOUT,RECOVERY_BYTES}};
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
 let _=(out,name);sig
}
use crab_update::recovery_journal::{Anchor,RecordSlot,Store,DeviceStorage,RECORD_BYTES};
#[derive(Clone)]
struct Nor { records:[[u8;RECORD_BYTES];2], anchor:Anchor }
fn slot(s:RecordSlot)->usize{match s{RecordSlot::A=>0,RecordSlot::B=>1}}
impl DeviceStorage for Nor{
 type Error=();
 fn read(&mut self,s:RecordSlot,o:usize,b:&mut [u8])->Result<(),()>{b.copy_from_slice(&self.records[slot(s)][o..o+b.len()]);Ok(())}
 fn erase(&mut self,s:RecordSlot)->Result<(),()>{self.records[slot(s)].fill(255);Ok(())}
 fn program(&mut self,s:RecordSlot,o:usize,b:&[u8])->Result<(),()>{
  for (old,new) in self.records[slot(s)][o..o+b.len()].iter_mut().zip(b){if *old&*new!=*new{return Err(())}*old=*new;}Ok(())
 }
 fn anchor(&mut self)->Result<Anchor,()>{Ok(self.anchor)}
 fn compare_anchor(&mut self,expected:Anchor,next:Anchor)->Result<bool,()>{if self.anchor!=expected{return Ok(false)}self.anchor=next;Ok(true)}
}
// Exact adapter.rs CTA1 mirror codec, checked against its defined offsets.
fn encode_anchor(a:Anchor)->[u8;56]{
 let mut b=[0;56];b[..4].copy_from_slice(b"CTA1");
 if let Anchor::Committed{slot:s,generation,revision,sha256}=a{
  b[4]=slot(s) as u8+1;b[8..16].copy_from_slice(&generation.to_le_bytes());b[16..20].copy_from_slice(&revision.to_le_bytes());b[20..52].copy_from_slice(&sha256);
 }
 let c=crc32fast::hash(&b[..52]);b[52..].copy_from_slice(&c.to_le_bytes());b
}
fn dump(out:&Path,nor:&Nor,n:&str){
 write(out,&format!("{n}.anchor"),&encode_anchor(nor.anchor));
 for (i,s) in ["a","b"].iter().enumerate(){write(out,&format!("{n}.{s}"),&nor.records[i]);}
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
 let mut store=Store::new(Nor{records:[[255;RECORD_BYTES];2],anchor:Anchor::Empty});
 let tx=Transaction{generation:2,id:[1;16]};let backup=Backup{bytes:1,sha256:hash(b"x")};
 let mut j=store.begin(&plan,tx,backup).unwrap();
 let binding=raw_binding(&inv,raw.as_bytes(),&rr);write(out,"binding.fixture",&binding);
 for (name,e) in [
  ("backup",Evidence::BackupDurable(backup)),("owned",Evidence::RecoveryOwned),
  ("staged",Evidence::RecoveryReadback(plan.recovery_image())),
  ("ready",Evidence::RecoveryBoot{image:plan.recovery_image(),boot_id:42,confirmed:true}),
  ("writing",Evidence::MainWriteIntent{image:plan.recovery_image(),boot_id:42,running:Slot::B,selected:Slot::B,confirmed:true}),
  ("main_staged",Evidence::MainReadback(plan.main_image())),("trial",Evidence::MainTrialIntent)]{
  j=store.advance(&j,&plan,Proof{tx,revision:j.revision(),value:e}).unwrap();
  assert_eq!(store.load().unwrap(),Some(j.clone()));
  let nor=store.into_inner();
  if matches!(name,"ready"|"writing"|"main_staged"|"trial"){dump(out,&nor,name);}
  store=Store::new(nor);
 }
 write(out,"empty.anchor",&encode_anchor(Anchor::Empty));
 println!("Rust Store begin/advance verified; emitted anchored sectors.");
}
