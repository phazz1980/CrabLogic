import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const runtimeLab=process.argv[2]==='runtime';
const productionProviderLab=runtimeLab&&fs.existsSync(path.join(process.argv[3]??'', 'production-provider-lab'));
const controlLab=runtimeLab&&!productionProviderLab&&fs.existsSync(path.join(process.argv[3]??'', 'control-lab'));
const normalRuntimeLab=runtimeLab&&fs.existsSync(path.join(process.argv[3], 'normal-runtime-lab'));
const provisionedRuntimeLab=normalRuntimeLab&&fs.existsSync(path.join(process.argv[3],'provisioned-runtime-lab'));
if(normalRuntimeLab&&controlLab)throw Error('normal runtime lab only standalone signed Complete fixture');
const restoreLab=controlLab&&fs.existsSync(path.join(process.argv[3], 'restore-lab'));
const nextLab=controlLab&&(restoreLab||fs.existsSync(path.join(process.argv[3], 'next-lab')));
const handoffLab=nextLab&&fs.existsSync(path.join(process.argv[3], 'handoff-lab'));
const tlsProbe=process.argv[2]==='tls'||runtimeLab;
if(process.argv.length>2&&!tlsProbe)throw Error('unknown size probe');
if(runtimeLab&&process.argv.length!==5)throw Error('runtime needs explicit private fixture dir and verified bootloader file');
const src = path.join(root,'firmware','master-rs');
const own = path.join(root,'specs','modular-master-ota','transient4-main');
const stage = path.join(root,'.m','t4m');
const master = path.join(stage,'firmware','master-rs');
const marker = path.join(stage,'.crab-transient4-main');
if (!fs.existsSync(stage)) {
  fs.mkdirSync(path.dirname(master),{recursive:true});
  fs.cpSync(src,master,{recursive:true,filter:p=>!['.deps','target'].includes(path.basename(p))});
  fs.writeFileSync(marker,'isolated compile-only C6 transient4 main');
  for(const [d,s] of [[path.join(master,'.deps'),path.join(src,'.deps')],
    ...['crates','experiments','.embuild'].map(n=>[path.join(stage,n),path.join(root,n)])]) fs.symlinkSync(s,d,'junction');
}
if(!fs.existsSync(marker)||fs.realpathSync(master).toLowerCase()!==master.toLowerCase()) throw Error('unsafe staging');
const read=p=>fs.readFileSync(p,'utf8').replace(/\r\n/g,'\n');
const write=(p,t)=>{
  const parent=fs.realpathSync(path.dirname(p));
  if(parent.toLowerCase()!==master.toLowerCase()&&!parent.toLowerCase().startsWith(master.toLowerCase()+path.sep))throw Error('outside stage');
  if(fs.existsSync(p)&&fs.realpathSync(p).toLowerCase()!==p.toLowerCase())throw Error('stage symlink');
  if(!fs.existsSync(p)||read(p)!==t)fs.writeFileSync(p,t);
};
const replace=(s,a,b)=>{if(s.split(a).length!==2)throw Error('unexpected upstream: '+a);return s.replace(a,b);};
// Refresh every original source file on each isolated build. Otherwise a
// previously created stage silently compiles old allocator/board sources.
// Byte-copy fixtures and reject symbolic links rather than follow them.
const syncSources=(source,target)=>{
  if(!fs.existsSync(target))fs.mkdirSync(target);
  if(fs.realpathSync(target).toLowerCase()!==target.toLowerCase()||!target.toLowerCase().startsWith(master.toLowerCase()+path.sep))throw Error('unsafe source stage');
  for(const ent of fs.readdirSync(source,{withFileTypes:true})){
    const a=path.join(source,ent.name), b=path.join(target,ent.name);
    if(ent.isSymbolicLink())throw Error('unexpected source symlink');
    if(ent.isDirectory())syncSources(a,b);
    else if(ent.isFile()){
      if(fs.existsSync(b)&&fs.realpathSync(b).toLowerCase()!==b.toLowerCase())throw Error('stage source symlink');
      const bytes=fs.readFileSync(a);
      if(!fs.existsSync(b)||!fs.readFileSync(b).equals(bytes))fs.writeFileSync(b,bytes);
    }else throw Error('unexpected source entry');
  }
};
syncSources(path.join(src,'src'),path.join(master,'src'));
if(restoreLab){
  const board=path.join(master,'src/board/mod.rs');
  write(board,read(board)+`\n#[cfg(feature="transient4-runtime-test")]\npub(crate) fn probe_restored_main_health()->Result<(),String>{let wamr=Wamr::new()?;drop(wamr);Ok(())}\n`);
}
if(process.env.CRAB_TRANSIENT4_LAB_NO_ZIGBEE==='1'){
  if(!nextLab)throw Error('no Zigbee only explicit next/restore synthetic lab');
  const devices=path.join(master,'src/board/devices.rs');
  let body=read(devices);
  body=replace(body,`#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs")))]
extern "C" {
    fn crab_zigbee_call(command: i32, value: i32, sensor_mask: i32, bounds: i32) -> i32;
    fn crab_zigbee_close_pairing();
}`,`// Explicit synthetic lab: no radio calls, identical unavailable response to other chips.
#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs")))]
unsafe fn crab_zigbee_call(_command:i32,_value:i32,_sensor_mask:i32,_bounds:i32)->i32{0}
#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs")))]
unsafe fn crab_zigbee_close_pairing(){}`);
  write(devices,body);
}


let cargo=read(path.join(src,'Cargo.toml'));
cargo=replace(cargo,'[features]\n','[features]\ntransient4-compact-plan = []\ntransient4-reconcile-cut = []\ntransient4-old-main-cut = []\ntransient4-live-route = []\n');

if(nextLab||provisionedRuntimeLab)for(const pkg of ['crab-update','p256','ecdsa','elliptic-curve','sha2','serde_json'])cargo+=`\n[profile.release.package.${pkg}]\nopt-level = "z"\n`;
if(productionProviderLab)for(const pkg of ['esp-idf-svc','crab-netfind'])cargo+=`\n[profile.release.package.${pkg}]\nopt-level = "z"\n`;
if(process.env.CRAB_TRANSIENT4_ZIGBEE_SIZE==='1'){if(!nextLab&&!provisionedRuntimeLab)throw Error('Zigbee size probe only explicit next/restore or provisioned runtime lab');for(const pkg of ['zigbee','zigbee-core','zigbee-types','zigbee-mac','zigbee-cluster-library'])cargo+=`\n[profile.release.package.${pkg}]\nopt-level = "z"\n`;}
write(path.join(master,'Cargo.toml'),cargo);
write(path.join(master,'Cargo.lock'),read(path.join(own,'master-Cargo.lock')));
let main=read(path.join(src,'src/main.rs'));
main=replace(main,'mod board;','mod board;\n#[cfg(target_os = "espidf")]\nmod transient_probe;');
main=replace(main,'    board::main();','    transient_probe::link_probe();\n    // Retain full main image without exposing even normal production commands in this probe.\n    std::hint::black_box(board::main as fn());\n    loop { std::thread::sleep(std::time::Duration::from_secs(60)); }');
if(tlsProbe){
  main=replace(main,'mod transient_probe;','mod transient_probe;\n#[cfg(target_os = "espidf")]\nmod transient_tls_probe;');
  main=replace(main,'    transient_probe::link_probe();','    transient_probe::link_probe();\n');
  write(path.join(master,'src/transient_tls_probe.rs'),read(path.join(own,'tls_probe.rs')));
}
if(controlLab){
  main=replace(main,'mod transient_tls_probe;','mod transient_tls_probe;\n#[cfg(target_os = "espidf")]\nmod transient_control_hw;');
  write(path.join(master,'src/transient_control_hw.rs'),read(path.join(own,'control_hw_probe.rs')));
}
if(runtimeLab)main=replace(main,
  '    transient_probe::link_probe();\n',
  '    transient_probe::runtime_lab();\n');
if(runtimeLab)main=replace(main,'std::hint::black_box(board::main as fn());',productionProviderLab?'// Exact transient partition profile only: legacy mounting is not a supported route.':'std::hint::black_box(board::run_legacy_runtime as fn());');
write(path.join(master,'src/main.rs'),main);
let adapter=read(path.join(own,'adapter.rs'));
if(tlsProbe)adapter=replace(adapter,'std::hint::black_box(storage_probe as *const ());',
  `std::hint::black_box(storage_probe as *const ());\n    std::hint::black_box(crate::transient_tls_probe::measure::<Nor<'static>,Nor<'static>,SharedAuthority<'static>> as *const ());\n    std::hint::black_box(crate::transient_tls_probe::upload::<Nor<'static>,Nor<'static>,SharedAuthority<'static>> as *const ());\n    std::hint::black_box(crate::transient_tls_probe::verify_download::<Nor<'static>,Nor<'static>,SharedAuthority<'static>> as *const ());\n    std::hint::black_box(crate::transient_tls_probe::restore::<Nor<'static>,Nor<'static>,SharedAuthority<'static>> as *const ());`);
if(runtimeLab){
  const lab=fs.realpathSync(process.argv[3]),boot=fs.realpathSync(process.argv[4]);
  if(lab.toLowerCase().startsWith(root.toLowerCase()+path.sep))throw Error('lab key outside checkout only');
  if(!fs.statSync(lab).isDirectory()||!fs.statSync(boot).isFile())throw Error('invalid lab paths');
  const bytes=n=>fs.readFileSync(path.join(lab,n));
  const key=bytes('lab.pub');
  if(key.length!==65||key[0]!==4)throw Error('bad lab pub');
  const bootBytes=fs.readFileSync(boot);
  if(!bootBytes.length||bootBytes.length>0x8000)throw Error('bad bootloader bytes');
  const {createHash}=await import('node:crypto');
  const hash=createHash('sha256').update(bootBytes).digest();
  const loc=n=>JSON.stringify(path.join(lab,n).replaceAll('\\','/'));
  if(controlLab){
    const host=bytes('host.txt').toString('ascii').trim();
    const time=Number(bytes('clock.txt').toString('ascii').trim());
    if(!/^192\.168\.\d{1,3}\.\d{1,3}$/.test(host)||!Number.isSafeInteger(time)||time<=0||bytes('device.key').length!==32)throw Error('invalid private control fixture');
    const pem=n=>[...bytes('certs/'+n),0];
    write(path.join(master,'src/control_inputs.rs'),`const LAB_MAC:[u8;6]=[16,189,163,146,196,76];\nconst LAB_HOST:&[u8]=&[${[...Buffer.from(host),0]}];\nconst LAB_TIME:u64=${time};\nconst CA:&[u8]=&[${pem('ca.pem')}];\nconst CERT:&[u8]=&[${pem('client.pem')}];\nconst KEY:&[u8]=&[${pem('client.key')}];\n`);
  }
  if(productionProviderLab){
    if(!provisionedRuntimeLab)throw Error('production provider requires explicit provisioned runtime lab');
    const clock=Number(fs.readFileSync(path.join(process.argv[3],'clock.txt'),'utf8').trim());
    if(!Number.isSafeInteger(clock)||clock<1577836800||clock>=4102444800)throw Error('invalid test-only clock');
    const update=!fs.existsSync(path.join(process.argv[3],'production-no-worker-lab'));
    const cuts=[1,2,3].filter(n=>fs.existsSync(path.join(process.argv[3],`production-cut-${n}-lab`)));
    if(cuts.length>1||(!update&&cuts.length))throw Error('invalid explicit production cut fixture');
    const cut=cuts[0]??0;
    adapter+=`
#[cfg(feature="transient4-production-runtime-test")]
pub fn runtime_lab(){crate::board::ota_boot::run_production_test(${clock},std::hint::black_box(${update}),std::hint::black_box(${cut}));}
`;
  } else if(provisionedRuntimeLab)adapter+=`
#[cfg(feature="transient4-runtime-test")]
pub fn runtime_lab(){crate::board::ota_boot::run_usb_test();}
`;
  else if(normalRuntimeLab)adapter+=`
#[cfg(feature="transient4-runtime-test")]
pub fn runtime_lab(){
    unsafe{crate::board::run_verified_usb_test(move || {
        let key=crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(&[${[...key]}]).map_err(|_|"invalid pinned authority".to_owned())?;
        local_boot_authorize(&key,${bootBytes.length},[${[...hash]}]).map_err(|e|format!("authenticated runtime denied: {e:?}"))
    })}
}
`;
  else adapter+=`
#[cfg(feature="transient4-runtime-test")]
pub fn runtime_lab(){
    s::link_patches();
    let result=std::thread::Builder::new().name("tr4-lab".into()).stack_size(32*1024).spawn(||{
        crate::board::usb::init().map_err(|_|Err::Io)?;
        let key=crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(&[${[...key]}]).map_err(|_|Err::Integrity)?;
        ${restoreLab?`if !restore_receipt_ready()? { crate::transient_control_hw::run(|ep|restore_lab_run(&key,${bootBytes.length},[${[...hash]}],include_bytes!(${loc('device.key')}),include_bytes!(${loc('next-main.pub')}),include_bytes!(${loc('next-recovery.pub')}),ep).map_err(|e|{println!("TR4_RESTORE_ERROR {e:?}");std::io::Error::other("restore lab rejected")})).map_err(|_|Err::Io)?;println!("TR4_RESTORE_REBOOT_OFFLINE");std::thread::sleep(std::time::Duration::from_millis(100));unsafe{s::esp_restart()};return Err(Err::State);}`:''}
        ${handoffLab&&!restoreLab?`if pending_old_main()? { crate::transient_control_hw::run(|ep|resume_old_main(&key,${bootBytes.length},[${[...hash]}],include_bytes!(${loc('device.key')}),include_bytes!(${loc('next-main.pub')}),include_bytes!(${loc('next-recovery.pub')}),ep).map_err(|e|{println!("TR4_A_RESUME_ERROR {e:?}");std::io::Error::other("resume lab rejected")})).map_err(|_|Err::Io)?;return Err(Err::State);}`:''}
        local_boot_run(&key,${bootBytes.length},[${[...hash]}],|stamp,authority|{
            unsafe{crate::board::probe_storage_runtime(stamp,authority,
                include_bytes!(${loc('counter.wasm')}),
                include_bytes!(${loc('counter.aot')}),
                include_bytes!(${loc('project-copy.bin')}))}
        })?;
        ${controlLab&&!restoreLab?`crate::transient_control_hw::run(|endpoint| control_current_lab(&key, ${bootBytes.length}, [${[...hash]}], include_bytes!(${loc('device.key')}), endpoint, ${nextLab?`|parts,local,j,target,obs,header,signer,ep|control_next_lab(parts,local,j,target,obs,header,signer,ep,&key,include_bytes!(${loc('next-main.pub')}),include_bytes!(${loc('next-recovery.pub')}))`:'|_,_,_,_,_,_,_,_|Ok(())'}).map_err(|e| {println!("TR4_CONTROL_ERROR {e:?}");std::io::Error::other("control lab rejected")})).map_err(|_|Err::Io)?;`:''}
        Ok::<(),Err>(())
    });
    let outcome=result.ok().and_then(|t|t.join().ok());
    match outcome{Some(Ok(()))=>println!("TR4_AUTONOMOUS_ALL_OK"),Some(Err(e))=>println!("TR4_AUTONOMOUS_FAIL {e:?}"),_=>println!("TR4_AUTONOMOUS_THREAD_FAIL")};
}
`;
}
if(controlLab)adapter+='\n'+read(path.join(own,'control_adapter.rs'));
if(nextLab)adapter+='\n'+read(path.join(own,'next_control_adapter.rs'));
if(handoffLab||restoreLab)adapter+='\n'+read(path.join(own,'handoff_adapter.rs'));
if(restoreLab)adapter+='\n'+read(path.join(own,'restore_adapter.rs'));
else if(nextLab&&!handoffLab)adapter+=`\nfn handoff_after_backup(_: &Parts,_:&Journal,_:Anchor,_:&Plan,_:crab_update::recovery::Image,_:u64,_:u32,_:u64,_:&str,_:&crab_update::control::DeviceSigningKey,_:&crate::transient_tls_probe::Endpoint<'_>,_:&crab_update::lease_receipt::VerifyingKey,_:&crab_update::lease_receipt::VerifyingKey,_:&crab_update::lease_receipt::VerifyingKey)->Result<(),Err>{Ok(())}\n`;
write(path.join(master,'src/transient_probe.rs'),adapter);
let web=read(path.join(src,'src/board/web.rs'));
web=replace(web,'(*raw).method == sys::http_method_HTTP_GET as _','(*raw).method == sys::http_method_HTTP_GET as i32');
write(path.join(master,'src/board/web.rs'),web);
let defaults=replace(read(path.join(src,'sdkconfig.defaults')),'CONFIG_ESPTOOLPY_FLASHMODE_QIO=y','CONFIG_ESPTOOLPY_FLASHMODE_DIO=y');
const csv=path.join(root,'specs/modular-master-ota/transient4-layout/partitions.esp32c6.csv').replaceAll('\\','/');
defaults+='\nCONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y\nCONFIG_PARTITION_TABLE_CUSTOM=y\nCONFIG_PARTITION_TABLE_CUSTOM_FILENAME="'+csv+'"\nCONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS=n\nCONFIG_BOOTLOADER_SKIP_VALIDATE_ON_POWER_ON=n\nCONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP=n\n';
if(tlsProbe)defaults+='\nCONFIG_MBEDTLS_CERTIFICATE_BUNDLE=n\nCONFIG_MBEDTLS_HAVE_TIME_DATE=y\n';
write(path.join(master,'sdkconfig.defaults'),defaults);
// C6 Zigbee sdkconfig defaults appended by ESP build as usual.
console.log(master);
