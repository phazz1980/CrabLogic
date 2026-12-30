//! Explicit USB initial OTA preparation. The network route never invokes this.
use crab_build::{flash::{self,C6EnrollmentUsb},mcu_module::{self,MasterInfo},net_link::Link};
use crab_update_host::{desktop_ota,enrollment::{Assets,Draft}};
use std::{net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket},path::Path,time::Duration};

fn msg(e:impl std::fmt::Display)->String{e.to_string()}
fn phase(p:&str){println!("@crab-progress {p} -");}
fn write(usb:&mut C6EnrollmentUsb,at:u32,bytes:&[u8],p:&str)->Result<(),String>{
    let mut last=None;
    usb.write_range(at,bytes,&mut |line|println!("{line}"),&mut |n|{
        if last!=Some(n){println!("@crab-progress {p} {n}");last=Some(n);}
    }).map_err(msg)
}
fn read(usb:&mut C6EnrollmentUsb,dir:&Path,name:&str)->Result<Vec<u8>,String>{
    usb.read_full(&dir.join(name)).map_err(msg)
}
fn erase_readback(dir:&Path,name:&str) {
    // Only the exact temporary file just created by this invocation.
    let _=std::fs::remove_file(dir.join(name));
}
fn restore(usb:&mut C6EnrollmentUsb,backup:&[u8],dir:&Path)->Result<(),String>{
    phase("restore");
    write(usb,0,backup,"restore")?;
    let actual=read(usb,dir,"restored-readback.bin")?;
    if actual!=backup{return Err("Восстановление flash не подтверждено.".into());}
    erase_readback(dir,"restored-readback.bin");
    usb.reset().map_err(msg)?;
    println!("Исходная flash восстановлена и сверена.");
    Ok(())
}
fn quarantine(root:&Path,id:&str,backup_dir:&Path)->Result<(),String>{
    let profile=root.join(id);
    if profile.exists(){
        std::fs::rename(&profile,backup_dir.join("failed-profile")).map_err(msg)?;
    }
    Ok(())
}
fn endpoint(board:Ipv4Addr)->Result<SocketAddrV4,String>{
    let route=UdpSocket::bind("0.0.0.0:0").map_err(msg)?;
    route.connect((board,4040)).map_err(msg)?;
    let std::net::SocketAddr::V4(addr)=route.local_addr().map_err(msg)? else{return Err("Нужен IPv4.".into());};
    let bind=TcpListener::bind((*addr.ip(),4042)).map_err(msg)?;
    let std::net::SocketAddr::V4(addr)=bind.local_addr().map_err(msg)? else{return Err("Нужен IPv4.".into());};
    Ok(addr)
}
/// Requires the explicit USB target and an explicit enrollment confirmation.
/// Reads/validates all data before writing; every failed physical migration
/// attempts restoration on this exact MAC, never another auto-selected port.
pub(crate) fn prepare(
    port:&str, project:&crab_core::Project, required:&[String], needs_aot:bool,
    open_secure: impl Fn(&Path,&str,&str,&str)->Result<desktop_ota::LogicStream,String>,
    sync_time: impl Fn(&mut dyn Link,&Path)->Result<(),String>,
)->Result<(Box<dyn Link>,MasterInfo),String>{
    if project.config.project.password.is_empty(){return Err("Для защищённого OTA задайте пароль проекта.".into());}
    let assets=Assets::load(&flash::firmware_dir().ok_or("Не найдена папка firmware")?.join("esp32c6-ota")).map_err(msg)?;
    phase("reconnect");
    let mut discovered=None;
    for _ in 0..6 {
        if let Some(ip)=crab_debug::board_report::ip_over_usb(port)? {discovered=Some(ip);break;}
        std::thread::sleep(Duration::from_secs(2));
    }
    let board_addr=discovered.ok_or("Плата не подключена к Wi-Fi. Проверьте сетевые настройки проекта.")?;
    let listen=endpoint(board_addr)?;
    let dir=crab_core::local::config_dir().ok_or("Нет локальных настроек")?.join("ota");
    std::fs::create_dir_all(&dir).map_err(msg)?;
    let root=std::fs::canonicalize(&dir).map_err(msg)?;
    phase("backup");
    let mut usb=C6EnrollmentUsb::connect(port).map_err(msg)?;
    let mac=usb.mac;
    let id=format!("c6-{}",mac.iter().map(|b|format!("{b:02x}")).collect::<String>());
    if root.join(&id).exists(){
        usb.reset().map_err(msg)?;
        return Err("Для этой платы уже существует локальный OTA-профиль или незавершённая подготовка. Не перезаписываю его.".into());
    }
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(msg)?.as_millis();
    let backup_dir=root.join(format!("backup-{id}-{stamp}"));
    std::fs::create_dir(&backup_dir).map_err(msg)?;
    let backup=match read(&mut usb,&backup_dir,"before.bin"){
        Ok(b)=>b,Err(e)=>{let _=usb.reset();return Err(e);}
    };
    println!("Полный бэкап flash проверен: {}",backup_dir.join("before.bin").display());
    let draft=match Draft::plan(assets,mac,&backup){
        Ok(d)=>d,Err(e)=>{let _=usb.reset();return Err(msg(e));}
    };
    println!("Перенос записей модулей: {}",draft.record_count);
    let migration:Result<(crab_update_host::enrollment::Prepared,Vec<u8>),String>=(||{
        phase("main-preparing");
        write(&mut usb,0,&draft.stage[..0x9000],"kernel")?;
        write(&mut usb,0x10000,&draft.stage[0x10000..0x3df000],"kernel")?;
        phase("main-verify");
        let stage1=read(&mut usb,&backup_dir,"stage1-readback.bin")?;
        let prepared=draft.finish(&stage1,&root,board_addr,listen).map_err(msg)?;
        erase_readback(&backup_dir,"stage1-readback.bin");
        phase("kernel-negotiate");
        write(&mut usb,0x330000,&prepared.expected[0x330000..0x33a000],"kernel")?;
        phase("main-verify");
        let readback=read(&mut usb,&backup_dir,"final-readback.bin")?;
        if readback!=prepared.expected{return Err("Сверка финальной flash не прошла.".into());}
        erase_readback(&backup_dir,"final-readback.bin");
        Ok((prepared,readback))
    })();
    let (prepared,readback)=match migration{
        Ok(v)=>v,
        Err(e)=>{
            return match restore(&mut usb,&backup,&backup_dir){
                Ok(())=>{
                    quarantine(&root,&id,&backup_dir)?;
                    Err(format!("{e}; исходная прошивка восстановлена."))
                },
                Err(r)=>Err(format!("{e}; восстановление не подтверждено: {r}. Бэкап: {}",backup_dir.display()))
            };
        }
    };
    phase("main-boot");
    let boot=usb.reset().map_err(msg);
    drop(usb);
    let result:Result<(Box<dyn Link>,MasterInfo),String>=(||{
        boot?;
        let mut serial=None;
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(750));
            if let Ok((mut link,_))=super::link::open_master_port(Some(port.to_owned())) {
                if let Ok(info)=mcu_module::wait_for_master_info(&mut link,Duration::from_secs(2)){
                    if info.caps.iter().any(|c|c=="transient4_managed") {
                        serial=Some((link,info));break;
                    }
                }
            }
        }
        let (mut link,info)=serial.ok_or("Подготовленное ядро не ответило.")?;
        let missing=info.missing_caps(required);
        if !missing.is_empty() || (needs_aot && !info.takes_aot()){
            return Err(format!("Подготовленный образ не поддерживает схему: {}",missing.join(", ")));
        }
        // USB time proof and network login are bound to the newly enrolled key.
        sync_time(&mut link,&prepared.pending)?;
        crab_build::net_link::ensure_net_key(&mut link,&project.config.project.password,false).map_err(msg)?;
        phase("reconnect");
        let host=format!("{}:4040",prepared.board_addr);
        let stream=open_secure(&prepared.pending,&host,&prepared.board_id,&project.config.project.password)?;
        let observed=stream.inventory().clone();
        let evidence=stream.evidence();
        drop(stream);
        prepared.publish(&observed,evidence,&readback).map_err(msg)?;
        println!("Плата подготовлена для защищённого OTA. Профиль сохранён локально.");
        Ok((Box::new(link) as Box<dyn Link>,info))
    })();
    match result {
        Ok(v)=>Ok(v),
        Err(e)=>{
            let recovery=(|| {
                let mut usb=C6EnrollmentUsb::connect(port).map_err(msg)?;
                if usb.mac!=mac{return Err("USB MAC изменился; восстановление отменено.".into());}
                restore(&mut usb,&backup,&backup_dir)
            })();
            match recovery{
                Ok(())=>{
                    quarantine(&root,&id,&backup_dir)?;
                    Err(format!("{e}; исходная прошивка восстановлена."))
                },
                Err(r)=>Err(format!("{e}; восстановление не подтверждено: {r}. Бэкап: {}",backup_dir.display()))
            }
        }
    }
}
