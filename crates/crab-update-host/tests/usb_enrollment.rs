#![cfg(windows)]
// Offline end-to-end enrollment with synthetic flash, real SDK-generated
// partition tables and (when supplied) the actual compiled release assets.
// No USB port, network device, real user keys, or live project is opened.
use crab_update_host::{desktop_ota,enrollment::{Assets,Draft},upload_route::BootEvidence};
use crab_update::{lease_guard::{Geometry,MainObservation,Target},preflight::{Inventory,OtaState,Slot},local_completion::{LocalRecord,verify_local},recovery_journal::decode_anchored_record,manifest::digest,next_transaction::Offer};
use p256::ecdsa::SigningKey;
use sha2::{Digest,Sha256};
use std::{fs,path::PathBuf};
const TABLE: &[u8]=include_bytes!("../../../specs/modular-master-ota/transient4-layout/legacy-partition-table.bin");
const PINNED_BOOT: &[u8]=include_bytes!("../../../specs/modular-master-ota/transient4-layout/pinned-bootloader.bin");
const PINNED_TABLE: &[u8]=include_bytes!("../../../specs/modular-master-ota/transient4-layout/pinned-partition-table.bin");
fn hash(b:&[u8])->[u8;32]{Sha256::digest(b).into()}
fn crc(b:&[u8])->u32{
    let mut c=!0u32;
    for x in b {c^=u32::from(*x);for _ in 0..8{c=(c>>1)^(0xedb8_8320&0u32.wrapping_sub(c&1));}}
    !c
}
fn add_record(raw:&mut [u8]){
    let start=0x270000;
    let data=b"synthetic module bytes";
    let mut h=[0u8;256];h[..4].copy_from_slice(b"CRBM");h[4]=2;
    h[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());h[12..16].copy_from_slice(&crc(data).to_le_bytes());
    h[16..20].copy_from_slice(&1u32.to_le_bytes());h[24..30].copy_from_slice(b"sheet1");
    h[251]=0xff;let sum=crc(&h[..252]);h[252..].copy_from_slice(&sum.to_le_bytes());
    raw[start..start+256].copy_from_slice(&h);raw[start+256..start+256+data.len()].copy_from_slice(data);
}
fn blob(nvs:&[u8],name:&str)->Vec<u8>{
    let mut chunks=Vec::new();
    for page in nvs.chunks_exact(4096){
        let mut i=0;
        while i<126{
            let at=64+i*32;let h=&page[at..at+32];
            if h[0]==0xff {break;}
            let span=h[2] as usize;
            if span==0 || i+span>126 {break;}
            if h[1]==0x42 && &h[8..8+name.len()]==name.as_bytes() && h[8+name.len()]==0 {
                let size=u16::from_le_bytes(h[24..26].try_into().unwrap()) as usize;
                chunks.push((h[3],page[at+32..at+32+size].to_vec()));
            }
            i+=span;
        }
    }
    chunks.sort_by_key(|(i,_)|*i);
    chunks.into_iter().flat_map(|(_,b)|b).collect()
}
#[test]
fn exact_layout_migration_enrollment_receipt_and_profile() {
    let dir = std::env::var_os("CRAB_TEST_MANAGED_ASSETS").map(PathBuf::from);
    let assets=if let Some(dir)=dir{Assets::load(&dir).unwrap()}else{
        let mut main=vec![0x11;4096];main[0]=0xe9;
        let mut recovery=vec![0x22;4096];recovery[0]=0xe9;
        Assets{main,recovery,bootloader:PINNED_BOOT.to_vec(),table:PINNED_TABLE.to_vec(),version:"2.5.12".into()}
    };
    let main=assets.main.clone();
    let mut raw=vec![0xff;0x400000];raw[0x8000..0x8c00].copy_from_slice(TABLE);
    raw[0x9000..0x10000].fill(0xa5);raw[0x3df000..].fill(0x5a);add_record(&mut raw);
    let draft=Draft::plan(assets,[2,1,2,3,4,5],&raw).unwrap();
    assert_eq!(draft.record_count,1);
    assert_eq!(&draft.stage[0x9000..0x10000],&raw[0x9000..0x10000]);
    assert_eq!(&draft.stage[0x3df000..],&raw[0x3df000..]);
    assert_eq!(&draft.stage[0x33a000..0x33b000],&raw[0x270000..0x271000]);
    assert!(draft.stage[0x270000..0x271000].iter().all(|b|*b==0xff));
    let stage=draft.stage.clone();
    let root=std::env::temp_dir().join(format!("crab-enrollment-test-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&root).unwrap();let ota=root.join("ota");fs::create_dir(&ota).unwrap();
    let prepared=draft.finish(&stage,&ota,"192.168.10.3".parse().unwrap(),"192.168.10.2:4042".parse().unwrap()).unwrap();
    let cp=LocalRecord::decode(&blob(&prepared.expected[0x334000..0x33a000],"local_cp")).unwrap();
    assert_eq!(&cp.receipt[..8], b"TR4USB1\0");
    let j=decode_anchored_record(prepared.expected[0x332000..0x333000].try_into().unwrap(),cp.checkpoint.anchor).unwrap();
    let next=cp.next_boot().unwrap();
    let authority=SigningKey::from_slice(&fs::read(prepared.pending.with_file_name("authority.key")).unwrap()).unwrap();
    let geo=Geometry::for_chip("esp32c6").unwrap();
    let target=Target{geometry:geo,exact_bootloader_verified:true,exact_partition_table_verified:true,flash_encryption_enabled:false,
        skip_validate_always:false,skip_validate_on_power_on:false,skip_validate_in_deep_sleep:false,exclusive_storage_lock:true,outputs_inhibited:false};
    let obs=MainObservation{tx:j.tx(),revision:j.revision(),running:Slot::A,active_selected:Some(Slot::A),ota_state:OtaState::Valid,healthy:true,sha256:hash(&main),boot_id:2,sequence:1,security_epoch:1,backup:None};
    assert!(verify_local(&next.receipt,authority.verifying_key(),&prepared.board_id,&j,next.checkpoint,target,obs,main.len() as u32,&prepared.expected[0x270000..0x271000]).is_ok());
    let mut bad=next.receipt;bad[200]^=1;
    assert!(verify_local(&bad,authority.verifying_key(),&prepared.board_id,&j,next.checkpoint,target,obs,main.len() as u32,&prepared.expected[0x270000..0x271000]).is_err());
    let offer=Offer::read_from(&mut fs::read(prepared.pending.with_file_name("old-full-offer.bin")).unwrap().as_slice()).unwrap();
    let inv:Inventory=Inventory::decode(&offer.inventory).unwrap();
    let evidence=BootEvidence{authenticated:true,transaction:Some(j.tx()),table_sha256:hash(PINNED_TABLE),bootloader_sha256:hash(PINNED_BOOT),validated_rollback:true,flash_encrypted:false};
    let profile=prepared.publish(&inv,evidence,&prepared.expected).unwrap();
    assert_eq!(desktop_ota::resolve_network_profile(Some(&root),"192.168.10.3:4040",None).unwrap(),Some(profile.clone()));
    assert!(desktop_ota::ensure_fresh_candidate(&profile,&inv,evidence).is_ok());
    // Simulated new release bytes: exercise signed successor/floor selection
    // without pretending these synthetic bytes are an executable firmware.
    let new_dir=root.join("new");fs::create_dir(&new_dir).unwrap();
    let mut newer=main;newer[16]^=1;
    fs::write(new_dir.join("main.bin"),newer).unwrap();let mut rec=vec![0x77;4096];rec[0]=0xe9;
    fs::write(new_dir.join("recovery.bin"),rec).unwrap();fs::write(new_dir.join("bootloader.bin"),PINNED_BOOT).unwrap();
    fs::write(new_dir.join("partition-table.bin"),PINNED_TABLE).unwrap();fs::write(new_dir.join("version.txt"),"2.5.13").unwrap();
    assert!(desktop_ota::prepare_bundled_release(&profile,&new_dir,&inv,evidence,false).unwrap());
    assert!(desktop_ota::prepare_bundled_release(&profile,&new_dir,&inv,evidence,false).unwrap());
    assert!(desktop_ota::ensure_fresh_candidate(&profile,&inv,evidence).is_ok());
    assert_eq!(digest("4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c").unwrap(),hash(PINNED_TABLE));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bundled_mqtt_pair_is_checked_before_remote_upgrade(){
    if let Some(dir)=std::env::var_os("CRAB_TEST_MANAGED_ASSETS"){
        let dir=PathBuf::from(dir);
        let m=fs::read(dir.join("main.bin")).unwrap();let r=fs::read(dir.join("recovery.bin")).unwrap();
        let expected=m.windows(b"CRAB_MQTT_OTA_MAIN_V1".len()).any(|x|x==b"CRAB_MQTT_OTA_MAIN_V1")&&r.windows(b"CRAB_MQTT_OTA_RECOVERY_V1".len()).any(|x|x==b"CRAB_MQTT_OTA_RECOVERY_V1");
        assert_eq!(desktop_ota::bundled_mqtt_assets(&dir).unwrap(),expected);
    }
}
