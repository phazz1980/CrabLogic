//! Trusted USB initial enrollment for the exact C6 4 MiB layout.
//! The caller owns an exclusive physical USB session and a verified raw backup.
//! Neither this module nor the profile lookup provides remote enrollment.
use crate::{desktop_ota, enrollment_nvs, legacy_migration, transient_authority::{State, windows_sqlite::WindowsStore}};
use crab_update::{
    local_completion::{LocalCheckpoint, LocalRecord, RECEIPT_BYTES, usb_enrollment_payload},
    manifest::{Core, Manifest, digest},
    next_transaction::{CompactOffer, Offer},
    preflight::{Inventory, OtaState, Rights, Slot},
    provision::Provision,
    recovery::{Backup, Image, Journal, Transaction},
    recovery_journal::{Anchor, RecordSlot, encode_anchored_record, record_digest},
};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use sha2::{Digest, Sha256};
use rcgen::{BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose};
use std::{fs, io::{self,Write}, net::{Ipv4Addr, SocketAddrV4}, path::{Path,PathBuf}};

const FLASH: usize = 0x400000;
const TABLE_SHA: &str = "4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c";
const BOOT_SHA: &str = "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0";
const MAIN_ID: &str = "crab-main";
const RECOVERY_ID: &str = "crab-recovery";
const RIGHTS: Rights = Rights { authenticated: true, core: true, components: true };
fn invalid(why: &'static str)->io::Error { io::Error::new(io::ErrorKind::InvalidData,why) }
fn hash(data:&[u8])->[u8;32] { Sha256::digest(data).into() }
fn hex(data:&[u8])->String { data.iter().map(|b|format!("{b:02x}")).collect() }
fn random<const N:usize>()->io::Result<[u8;N]> {
    let mut b=[0;N]; getrandom::getrandom(&mut b).map_err(|_|invalid("OS random failed"))?;
    if b==[0;N] {return Err(invalid("OS random returned zero"))}; Ok(b)
}
fn key()->io::Result<SigningKey> {
    SigningKey::from_slice(&random::<32>()?).map_err(|_| invalid("invalid random signing key"))
}
fn public(k:&SigningKey)->[u8;65] { k.verifying_key().to_encoded_point(false).as_bytes().try_into().unwrap() }
fn put(path:&Path,b:&[u8])->io::Result<()> {
    let mut f=fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(b)?; f.sync_all()
}
fn directory(path:&Path)->io::Result<()> {
    if !fs::symlink_metadata(path)?.file_type().is_dir() {return Err(invalid("not a private directory"))}
    Ok(())
}
pub struct Assets {
    pub main:Vec<u8>, pub recovery:Vec<u8>, pub bootloader:Vec<u8>, pub table:Vec<u8>, pub version:String,
}
impl Assets {
    /// Curated, separately packaged managed image, not the normal ELF.
    pub fn load(dir:&Path)->io::Result<Self> {
        fn bounded(p:PathBuf,max:usize)->io::Result<Vec<u8>> {
            let m=fs::symlink_metadata(&p)?;
            if !m.file_type().is_file() || m.len()==0 || m.len()>max as u64 {return Err(invalid("invalid OTA asset"))}
            fs::read(p)
        }
        let a=Self {
            main:bounded(dir.join("main.bin"),0x260000)?,
            recovery:bounded(dir.join("recovery.bin"),0xc0000)?,
            bootloader:bounded(dir.join("bootloader.bin"),0x8000)?,
            table:bounded(dir.join("partition-table.bin"),3072)?,
            version:String::from_utf8(bounded(dir.join("version.txt"),64)?).map_err(io::Error::other)?.trim().to_owned(),
        };
        a.validate()?; Ok(a)
    }
    fn validate(&self)->io::Result<()> {
        if self.bootloader.len()!=22368 || hash(&self.bootloader)!=digest(BOOT_SHA).map_err(io::Error::other)?
            || self.table.len()!=3072 || hash(&self.table)!=digest(TABLE_SHA).map_err(io::Error::other)?
            || self.main.first()!=Some(&0xe9) || self.recovery.first()!=Some(&0xe9)
            || self.main.len()>0x260000 || self.recovery.len()>0xc0000
            || self.main.len()%16!=0 || self.recovery.len()%16!=0
            || self.version.is_empty()
        {return Err(invalid("invalid pinned OTA assets"))}; Ok(())
    }
}
/// Stage 1 is the exact prospective physical flash, without any signed
/// enrollment journal, boot-valid marker or private credentials.
pub struct Draft {
    pub stage:Vec<u8>,
    migrated:Backup,
    pub record_count:usize,
    assets:Assets,
    pub mac:[u8;6],
}
impl Draft {
    pub fn plan(assets:Assets, mac:[u8;6], verified_backup:&[u8])->io::Result<Self> {
        assets.validate()?;
        if verified_backup.len()!=FLASH || mac==[0;6] || mac==[255;6] || (mac[0]&1)!=0 {return Err(invalid("wrong device or raw backup size"))}
        let migration=legacy_migration::plan_c6_legacy(hash(&verified_backup[0x8000..0x8c00]),&verified_backup[0x270000..0x3df000])?;
        let mut stage=verified_backup.to_vec();
        // Preserve both default NVS and Zigbee partitions byte-for-byte.
        stage[..0x8000].fill(0xff); stage[..assets.bootloader.len()].copy_from_slice(&assets.bootloader);
        stage[0x8000..0x9000].fill(0xff); stage[0x8000..0x8000+assets.table.len()].copy_from_slice(&assets.table);
        stage[0x10000..0x270000].fill(0xff);
        stage[0x10000..0x10000+assets.main.len()].copy_from_slice(&assets.main);
        stage[0x270000..0x330000].copy_from_slice(&migration.lease);
        stage[0x330000..0x33a000].fill(0xff);
        stage[0x33a000..0x3df000].copy_from_slice(&migration.permanent);
        let migrated=Backup{bytes:migration.archive.len() as u32,sha256:hash(&migration.archive)};
        Ok(Self{stage,migrated,record_count:migration.record_count,assets,mac})
    }
    /// Generate private baseline AFTER the physical stage has been read back
    /// and matched while the same ROM session is still held (no reboot).
    pub fn finish(
        self, actual_readback:&[u8], root:&Path, board_addr:Ipv4Addr,
        listen:SocketAddrV4,
    )->io::Result<Prepared> {
        if actual_readback!=self.stage || listen.ip().is_unspecified() || listen.ip().is_loopback()
            || listen.port()==0 || board_addr.is_unspecified() || board_addr.is_loopback()
            || board_addr==*listen.ip() || board_addr.is_multicast()
        {return Err(invalid("USB stage was not independently verified or LAN endpoint invalid"))}
        directory(root)?;
        let board_id=format!("c6-{}",hex(&self.mac));
        let profile=root.join(&board_id);
        fs::create_dir(&profile)?; // refuses existing or partially enrolled board
        let authority=key()?; let release=key()?; let recovery=key()?; let device=key()?; let time=key()?;
        let (ca,client,client_key,server,server_key)=certificates(&board_id)?;
        let provision=Provision {
            board_mac:self.mac, port:listen.port(), bootloader_bytes:self.assets.bootloader.len() as u32,
            bootloader_sha256:hash(&self.assets.bootloader), authority:public(&authority),
            release:public(&release), recovery:public(&recovery), device_signing:device.to_bytes().into(),
            host:listen.ip().to_string(), server_name:"crab-ota.local".into(),
            ca_pem:ca.pem().into_bytes(), client_cert_pem:client.pem().into_bytes(), client_key_pem:client_key.serialize_pem().into_bytes(),
        };
        let enrolled=provision.encode()?;
        let inv=inventory(&board_id,&self.assets);
        let m=manifest(&self.assets.main,&self.assets.version,MAIN_ID,"main.bin");
        let rec=manifest(&self.assets.recovery,&self.assets.version,RECOVERY_ID,"recovery.bin");
        let m=serde_json::to_vec(&m).map_err(io::Error::other)?;
        let rec=serde_json::to_vec(&rec).map_err(io::Error::other)?;
        let ms:Signature=release.sign(&m); let rs:Signature=recovery.sign(&rec);
        let old=Offer{transaction:Transaction{generation:1,id:random()?},
            inventory:serde_json::to_vec(&inv).map_err(io::Error::other)?,
            main:m, main_signature:ms.to_bytes().into(), recovery:rec,recovery_signature:rs.to_bytes().into()};
        let plan=old.authorize(release.verifying_key(),MAIN_ID,recovery.verifying_key(),RECOVERY_ID,RIGHTS).map_err(io::Error::other)?;
        plan.verify_images(self.assets.main.as_slice(),self.assets.recovery.as_slice()).map_err(io::Error::other)?;
        let measured=Image{bytes:self.assets.main.len() as u32,sha256:hash(&actual_readback[0x10000..0x10000+self.assets.main.len()])};
        let j=Journal::enroll_usb(&plan,old.transaction,measured,self.migrated).map_err(io::Error::other)?;
        let anchor=Anchor::Committed{slot:RecordSlot::A,generation:1,revision:j.revision(),sha256:record_digest(&j).ok_or_else(||invalid("journal digest"))?};
        let journal=encode_anchored_record(&j,anchor).ok_or_else(||invalid("journal encoding"))?;
        let payload=usb_enrollment_payload(&plan,&j,anchor,random()?).map_err(io::Error::other)?;
        let sig:Signature=authority.sign(&payload);
        let mut receipt=[0;RECEIPT_BYTES]; receipt[..payload.len()].copy_from_slice(&payload);
        receipt[payload.len()..].copy_from_slice(&sig.to_bytes());
        let local=LocalRecord {checkpoint:LocalCheckpoint{anchor,receipt_sha256:hash(&receipt),boot_floor:1},receipt};
        let local=local.encode().map_err(io::Error::other)?;
        let nvs=enrollment_nvs::build(&anchor_bytes(anchor)?,&local,&public(&time),&enrolled)?;
        let next=Offer{transaction:Transaction{generation:2,id:random()?},..old.clone_for_next()};
        let compact=CompactOffer{transaction:next.transaction,packages:plan.sign_compact_pair(&release,&recovery).map_err(io::Error::other)?};
        let mut old_bytes=Vec::new();old.write_to(&mut old_bytes)?;
        let mut next_bytes=Vec::new();next.write_to(&mut next_bytes)?;
        let mut compact_bytes=Vec::new();compact.write_to(&mut compact_bytes)?;
        let state=State::provision(&plan,j,anchor,1,authority.verifying_key(),hash(&public(&device)))?;
        WindowsStore::provision(&profile.join("authority-db"),&state)?;
        // Private local files, not project data or distributed repository keys.
        for (name,data) in [
            ("authority.key",authority.to_bytes().to_vec()),("main.key",release.to_bytes().to_vec()),
            ("recovery.key",recovery.to_bytes().to_vec()),("time.key",time.to_bytes().to_vec()),
            ("main.pub",public(&release).to_vec()),("recovery.pub",public(&recovery).to_vec()),
            ("time.pub",public(&time).to_vec()),("device.pub",public(&device).to_vec()),
            ("ca.der",ca.der().to_vec()),("client.der",client.der().to_vec()),("server.der",server.der().to_vec()),
            ("server.pk8",server_key.serialize_der()),("old-full-offer.bin",old_bytes),
            ("next-full-offer.bin",next_bytes),("next-compact-offer.bin",compact_bytes),
            ("target-b.bin",self.assets.main),("recovery-target.bin",self.assets.recovery)
        ] {put(&profile.join(name),&data)?;}
        let cfg=serde_json::json!({"listen":listen.to_string(),"board_id":board_id,
            "logic_host":format!("{board_addr}:4040"),"trust_os_clock":true,"time_floor_unix_seconds":null});
        let pending=profile.join("ota.pending.json");
        put(&pending,&serde_json::to_vec(&cfg).map_err(io::Error::other)?)?;
        desktop_ota::configured_logic_target(&pending,&format!("{board_addr}:4040")).map_err(io::Error::other)?;
        let mut final_flash=self.stage;
        final_flash[0x330000..0x332000].copy_from_slice(&otadata());
        final_flash[0x332000..0x333000].copy_from_slice(&journal);
        final_flash[0x334000..0x33a000].copy_from_slice(&nvs);
        Ok(Prepared{expected:final_flash,pending,board_id,board_addr,transaction:old.transaction})
    }
}
/// Publish the profile only after boot and pinned authenticated verification.
pub struct Prepared {
    pub expected:Vec<u8>,
    pub pending:PathBuf,
    pub board_id:String,
    pub board_addr:Ipv4Addr,
    transaction:Transaction,
}
impl Prepared {
    /// USB readback and boot verification are separate gates; the caller must
    /// authenticate this physical board on its enrolled mTLS endpoint.
    pub fn publish(&self, observed:&Inventory, evidence:crate::upload_route::BootEvidence, readback:&[u8])->io::Result<PathBuf>{
        if !evidence.authenticated || !evidence.validated_rollback || evidence.flash_encrypted
            || evidence.transaction!=Some(self.transaction) || evidence.table_sha256!=digest(TABLE_SHA).map_err(io::Error::other)?
            || evidence.bootloader_sha256!=digest(BOOT_SHA).map_err(io::Error::other)?
            || readback!=self.expected || observed.board_id!=self.board_id
            || observed.core_sha256!=hash(&self.expected[0x10000..0x10000+read_main_size(&self.pending)?])
            || observed.transaction_active || observed.transaction.is_some() {
            return Err(invalid("initial OTA board not authenticated"));
        }
        let path=self.pending.with_file_name("ota.json");
        if path.exists(){return Err(invalid("profile already exists"));}
        fs::rename(&self.pending,&path)?;
        Ok(path)
    }
}
fn read_main_size(p:&Path)->io::Result<usize>{ Ok(fs::metadata(p.with_file_name("target-b.bin"))?.len() as usize) }
fn inventory(board:&str,a:&Assets)->Inventory {
    Inventory {board_id:board.into(),update_v1:true,chip:"esp32c6".into(),cpu:"rv32imc".into(),
        layout:"transient4-v1".into(),profile_id:"full".into(),runtime:"idf53".into(),flash_bytes:4<<20,
        core_version:a.version.clone(),core_build_id:MAIN_ID.into(),core_sha256:hash(&a.main),
        core_abi:1,service_abi:1,security_epoch:1,sequence:1,core_slot_bytes:0xc0000,
        core_rollback_available:false,component_staging_bytes:0,rollback_reserve_bytes:0,allowed_capabilities:vec![],
        transport:"direct".into(),metadata_required_bytes:256,metadata_free_bytes:4096,components:vec![],
        previous_core:None,previous_components:vec![],running_slot:Slot::A,ota_state:OtaState::Valid,
        transaction:None,transaction_active:false}
}
pub(crate) fn manifest(image:&[u8],version:&str,id:&str,file:&str)->Manifest {
    Manifest {schema:1,release:"crablogic-local-ota".into(),sequence:1,security_epoch:1,
        chip:"esp32c6".into(),cpu:"rv32imc".into(),layout:"transient4-v1".into(),
        flash_min_bytes:4<<20,profile_id:"full".into(),runtime:"idf53".into(),signing_key_id:id.into(),
        core:Some(Core{version:version.into(),build_id:id.into(),abi:1,service_abi:1,size:image.len() as u32,
            sha256:hex(&hash(image)),file:file.into()}),components:vec![]}
}
fn certificates(board:&str)->io::Result<(Certificate,Certificate,KeyPair,Certificate,KeyPair)> {
    let date=|p:&mut CertificateParams| {
        p.not_before=rcgen::date_time_ymd(2024,1,1);
        p.not_after=rcgen::date_time_ymd(2045,1,1);
    };
    let mut ca=CertificateParams::new(vec![]).map_err(io::Error::other)?;
    date(&mut ca); ca.is_ca=IsCa::Ca(BasicConstraints::Constrained(0));
    ca.distinguished_name.push(DnType::CommonName,format!("CrabLogic OTA {board}"));
    ca.key_usages=vec![KeyUsagePurpose::KeyCertSign,KeyUsagePurpose::CrlSign];
    let ca_key=KeyPair::generate().map_err(io::Error::other)?;
    let ca=ca.self_signed(&ca_key).map_err(io::Error::other)?;
    let leaf=|name:&str,eku:ExtendedKeyUsagePurpose|->io::Result<(Certificate,KeyPair)>{
        let mut p=CertificateParams::new(vec![name.into()]).map_err(io::Error::other)?;
        date(&mut p); p.distinguished_name.push(DnType::CommonName,name);
        p.key_usages=vec![KeyUsagePurpose::DigitalSignature];
        p.extended_key_usages=vec![eku];
        let k=KeyPair::generate().map_err(io::Error::other)?;
        Ok((p.signed_by(&k,&ca,&ca_key).map_err(io::Error::other)?,k))
    };
    let (client,client_key)=leaf(board,ExtendedKeyUsagePurpose::ClientAuth)?;
    let (server,server_key)=leaf("crab-ota.local",ExtendedKeyUsagePurpose::ServerAuth)?;
    Ok((ca,client,client_key,server,server_key))
}
fn crc(data:&[u8],initial:u32)->u32 {
    let mut c=!initial;
    for b in data {c^=u32::from(*b);for _ in 0..8{c=(c>>1)^(0xedb8_8320&0u32.wrapping_sub(c&1));}}
    !c
}
fn anchor_bytes(a:Anchor)->io::Result<[u8;56]>{
    let Anchor::Committed{slot,generation,revision,sha256}=a else{return Err(invalid("anchor"))};
    let mut b=[0;56];b[..4].copy_from_slice(b"CTA1");b[4]=if slot==RecordSlot::A{1}else{2};
    b[8..16].copy_from_slice(&generation.to_le_bytes());b[16..20].copy_from_slice(&revision.to_le_bytes());
    b[20..52].copy_from_slice(&sha256);let sum=crc(&b[..52],0);b[52..].copy_from_slice(&sum.to_le_bytes());Ok(b)
}
fn otadata()->[u8;8192]{
    let mut b=[0xff;8192];b[..4].copy_from_slice(&1u32.to_le_bytes());
    b[24..28].copy_from_slice(&2u32.to_le_bytes());let sum=crc(&b[..4],u32::MAX);
    b[28..32].copy_from_slice(&sum.to_le_bytes());b
}
trait CloneOffer { fn clone_for_next(&self)->Self; }
impl CloneOffer for Offer {
    fn clone_for_next(&self)->Self {Self{transaction:self.transaction,inventory:self.inventory.clone(),
        main:self.main.clone(),main_signature:self.main_signature,recovery:self.recovery.clone(),recovery_signature:self.recovery_signature}}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn freshly_generated_certs_authenticate_with_pinned_leaf_and_hostname() {
        use crate::direct::{ClientTls, ServerTls};
        use std::{net::{TcpListener,TcpStream},time::Duration};
        let (ca,client,client_key,server,server_key)=certificates("c6-020102030405").unwrap();
        let server_tls=ServerTls::new(vec![server.der().clone()],rustls::pki_types::PrivatePkcs8KeyDer::from(server_key.serialize_der()).into(),vec![ca.der().clone()]).unwrap();
        let client_tls=ClientTls::new(vec![ca.der().clone()],vec![client.der().clone()],rustls::pki_types::PrivatePkcs8KeyDer::from(client_key.serialize_der()).into()).unwrap();
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let addr=listener.local_addr().unwrap();
        let worker=std::thread::spawn(move || {
            let (socket,_)=listener.accept().unwrap();
            let (_stream,pin)=server_tls.accept(socket,Duration::from_secs(5)).unwrap();
            pin
        });
        let stream=client_tls.connect(TcpStream::connect(addr).unwrap(),"crab-ota.local",Duration::from_secs(5)).unwrap();
        assert_eq!(worker.join().unwrap(),hash(client.der().as_ref()));
        drop(stream);
    }

    #[test]
    fn pending_profile_and_same_image_offer_are_validated_without_environment() {
        let root=std::env::temp_dir().join(format!("crab-ota-enrollment-{}",hex(&random::<16>().unwrap())));
        std::fs::create_dir(&root).unwrap();
        let ota=root.join("ota");std::fs::create_dir(&ota).unwrap();
        let mut main=vec![0xaa;4096];main[0]=0xe9;
        let mut recovery=vec![0xbb;4096];recovery[0]=0xe9;
        let assets=Assets{main:main.clone(), recovery, bootloader:vec![0x11;22368],table:vec![0x22;3072],version:"2.5.12".into()};
        let mut stage=vec![0xff;FLASH];
        stage[0x10000..0x10000+main.len()].copy_from_slice(&main);
        let draft=Draft{stage:stage.clone(),migrated:Backup{bytes:16,sha256:[5;32]},record_count:0,assets,mac:[2,1,2,3,4,5]};
        let board:Ipv4Addr="192.168.10.3".parse().unwrap();
        let listen="192.168.10.2:4042".parse().unwrap();
        let mut wrong=stage.clone();wrong[0]=0;
        // Finalization has no network or hardware side effects; mismatched
        // physical readback is rejected before profile creation.
        let prepared=draft.finish(&stage,&ota,board,listen).unwrap();
        let host=format!("{board}:4040");
        assert_eq!(desktop_ota::configured_logic_target(&prepared.pending,&host).unwrap(),prepared.board_id);
        assert!(desktop_ota::resolve_network_profile(Some(&root),&host,None).unwrap().is_none());
        let target=prepared.pending.with_file_name("target-b.bin");assert_eq!(std::fs::read(target).unwrap(),main);
        let inv:Inventory=serde_json::from_slice(&{
            let bytes=std::fs::read(prepared.pending.with_file_name("old-full-offer.bin")).unwrap();
            Offer::read_from(&mut bytes.as_slice()).unwrap().inventory
        }).unwrap();
        let mut evidence=crate::upload_route::BootEvidence{
            authenticated:false, transaction:Some(prepared.transaction),table_sha256:digest(TABLE_SHA).unwrap(),
            bootloader_sha256:digest(BOOT_SHA).unwrap(),validated_rollback:true,flash_encrypted:false};
        assert!(prepared.publish(&inv,evidence,&prepared.expected).is_err());
        evidence.authenticated=true;
        assert!(prepared.publish(&inv,evidence,&wrong).is_err());
        let profile=prepared.publish(&inv,evidence,&prepared.expected).unwrap();
        assert_eq!(desktop_ota::resolve_network_profile(Some(&root),&host,None).unwrap(),Some(profile));
        assert!(desktop_ota::resolve_network_profile(Some(&root),"192.168.10.4:4040",None).unwrap().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
