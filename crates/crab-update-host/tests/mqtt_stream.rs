use crab_update::mqtt_stream::StreamId;
use crab_update_host::mqtt_stream::{Broker,MqttStream};
use rcgen::{CertificateParams,KeyPair,IsCa,BasicConstraints,KeyUsagePurpose,ExtendedKeyUsagePurpose};
use rustls::{ClientConfig,ServerConfig,ClientConnection,ServerConnection,StreamOwned,RootCertStore,server::WebPkiClientVerifier};
use rustls::pki_types::{PrivatePkcs8KeyDer,ServerName};
use std::{io::{Read,Write},sync::{Arc,Barrier}};
const MARKER:&[u8]=b"PRIVATE-CRAB-OTA-FIRMWARE-AND-BACKUP-NEVER-PLAINTEXT-IN-BROKER";
#[test]
#[ignore="run isolated open MQTT fixture"]
fn open_broker_carries_only_mutually_authenticated_tls_records(){
    let dir=std::path::PathBuf::from(std::env::var("CRAB_MQTT_STREAM_TEST_DIR").unwrap());
    let port=std::fs::read_to_string(dir.join("port")).unwrap().parse::<u16>().unwrap();
    let mut ca_params=CertificateParams::new(vec![]).unwrap();ca_params.is_ca=IsCa::Ca(BasicConstraints::Constrained(0));ca_params.key_usages=vec![KeyUsagePurpose::KeyCertSign];
    let ca_key=KeyPair::generate().unwrap();let ca=ca_params.self_signed(&ca_key).unwrap();
    let leaf=|name:&str,eku:ExtendedKeyUsagePurpose|{let mut p=CertificateParams::new(vec![name.into()]).unwrap();p.extended_key_usages=vec![eku];let k=KeyPair::generate().unwrap();(p.signed_by(&k,&ca,&ca_key).unwrap(),k)};
    let (server,sk)=leaf("crab-ota.local",ExtendedKeyUsagePurpose::ServerAuth);
    let (client,ck)=leaf("c6-020102030405",ExtendedKeyUsagePurpose::ClientAuth);
    let mut roots=RootCertStore::empty();roots.add(ca.der().clone()).unwrap();
    let provider=Arc::new(rustls::crypto::ring::default_provider());
    let verifier=WebPkiClientVerifier::builder_with_provider(Arc::new(roots.clone()),provider.clone()).build().unwrap();
    let sc=ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap().with_client_cert_verifier(verifier).with_single_cert(vec![server.der().clone()],PrivatePkcs8KeyDer::from(sk.serialize_der()).into()).unwrap();
    let cc=ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_client_auth_cert(vec![client.der().clone()],PrivatePkcs8KeyDer::from(ck.serialize_der()).into()).unwrap();
    let id=StreamId{session:[1;16],stream:[2;16]};let board="c6-020102030405";
    let broker=move||Broker{host:"127.0.0.1".into(),port,user:String::new(),password:String::new(),keep_alive:10};
    let barrier=Arc::new(Barrier::new(2));let b=barrier.clone();
    let payload:Vec<u8>=MARKER.repeat(100);
    let expected=payload.clone();let server_task=std::thread::spawn(move||{
        let transport=MqttStream::connect(broker(),board,id,false).unwrap();
        b.wait();
        let mut tls=StreamOwned::new(ServerConnection::new(Arc::new(sc)).unwrap(),transport);
        let mut got=vec![0;expected.len()];tls.read_exact(&mut got).unwrap();assert_eq!(got,expected);
        assert!(tls.conn.peer_certificates().is_some());tls.write_all(MARKER).unwrap();tls.flush().unwrap();
    });
    let transport=MqttStream::connect(broker(),board,id,true).unwrap();barrier.wait();
    let mut tls=StreamOwned::new(ClientConnection::new(Arc::new(cc),ServerName::try_from("crab-ota.local").unwrap()).unwrap(),transport);
    tls.write_all(&payload).unwrap();tls.flush().unwrap();let mut reply=vec![0;MARKER.len()];tls.read_exact(&mut reply).unwrap();assert_eq!(reply,MARKER);
    server_task.join().unwrap();
    assert!(dir.join("ack-dropped").exists());
    let observed=std::fs::read(dir.join("opaque.bin")).unwrap();assert!(observed.len()>payload.len());
    assert!(!observed.windows(MARKER.len()).any(|p|p==MARKER));
}

#[test]
#[ignore="run isolated open MQTT fixture"]
fn authenticated_wake_and_open_proxy_preserve_end_to_end_tls(){
    use crab_update::mqtt_stream::{self as wire,WakeGate,OpenRequest};
    use crab_update_host::mqtt_relay;
    use p256::ecdsa::SigningKey;
    use rumqttc::{Client,Event,MqttOptions,Packet,QoS};
    use std::{net::TcpListener,time::{Duration,Instant}};
    let dir=std::path::PathBuf::from(std::env::var("CRAB_MQTT_STREAM_TEST_DIR").unwrap());
    let port=std::fs::read_to_string(dir.join("port")).unwrap().parse::<u16>().unwrap();
    let broker=Broker{host:"127.0.0.1".into(),port,user:String::new(),password:String::new(),keep_alive:10};
    let board="c6-020102030407";let session=[11;16];let id=StreamId{session,stream:[12;16]};
    let auth=SigningKey::from_slice(&[21;32]).unwrap();let key=SigningKey::from_slice(&[22;32]).unwrap();
    let board_hash=crab_update::transient_probe::board_hash(board);
    let mut gate=WakeGate::new(board_hash,*auth.verifying_key());
    let mut ca_params=CertificateParams::new(vec![]).unwrap();ca_params.is_ca=IsCa::Ca(BasicConstraints::Constrained(0));ca_params.key_usages=vec![KeyUsagePurpose::KeyCertSign];
    let ca_key=KeyPair::generate().unwrap();let ca=ca_params.self_signed(&ca_key).unwrap();
    let leaf=|name:&str,eku:ExtendedKeyUsagePurpose|{let mut p=CertificateParams::new(vec![name.into()]).unwrap();p.extended_key_usages=vec![eku];let k=KeyPair::generate().unwrap();(p.signed_by(&k,&ca,&ca_key).unwrap(),k)};
    let (server,sk)=leaf("crab-ota.local",ExtendedKeyUsagePurpose::ServerAuth);let (client,ck)=leaf(board,ExtendedKeyUsagePurpose::ClientAuth);
    let mut roots=RootCertStore::empty();roots.add(ca.der().clone()).unwrap();let provider=Arc::new(rustls::crypto::ring::default_provider());
    let verifier=WebPkiClientVerifier::builder_with_provider(Arc::new(roots.clone()),provider.clone()).build().unwrap();
    let sc=ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap().with_client_cert_verifier(verifier).with_single_cert(vec![server.der().clone()],PrivatePkcs8KeyDer::from(sk.serialize_der()).into()).unwrap();
    let cc=ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_client_auth_cert(vec![client.der().clone()],PrivatePkcs8KeyDer::from(ck.serialize_der()).into()).unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();let local=listener.local_addr().unwrap();listener.set_nonblocking(true).unwrap();
    let mut opts=MqttOptions::new("synthetic-device-control",&broker.host,port);opts.set_keep_alive(Duration::from_secs(10));
    let (control,mut conn)=Client::new(opts,8);let down=format!("crab/ota/v1/{board}/ctl/down");let up=format!("crab/ota/v1/{board}/ctl/up");
    control.try_subscribe(&down,QoS::AtLeastOnce).unwrap();let start=Instant::now();
    loop{assert!(start.elapsed()<Duration::from_secs(8));if matches!(conn.recv_timeout(Duration::from_millis(100)),Ok(Ok(Event::Incoming(Packet::SubAck(_))))){break;}}
    let time_key=SigningKey::from_slice(&[23;32]).unwrap();let time_verify=*time_key.verifying_key();let time_seconds=1_800_000_000;
    let relay=mqtt_relay::start_session(broker.clone(),board.into(),auth.clone(),*key.verifying_key(),local,session,move|nonce|{
        use p256::ecdsa::{Signature,signature::Signer};
        let mut b=crab_update::trusted_time::TimeStatement::signing_bytes(board_hash,nonce,time_seconds).to_vec();
        let signature:Signature=time_key.sign(&b);b.extend_from_slice(&signature.to_bytes());Ok(b)
    }).unwrap();
    let req=OpenRequest{id,purpose:1};let mut transport=None;let mut admitted=false;let mut signed=false;let mut ready=false;
    let deadline=Instant::now()+Duration::from_secs(25);
    while !ready{
        assert!(Instant::now()<deadline,"control timed out");
        if !signed{assert!(listener.accept().is_err(),"opened socket before signed device proof");}
        if let Ok(Ok(Event::Incoming(Packet::Publish(p))))=conn.recv_timeout(Duration::from_millis(100)){
            if p.topic!=down||p.retain{continue;}let b=p.payload.as_ref();let now=start.elapsed().as_millis() as u64;
            if b.len()==wire::WAKE_REQ&&!admitted{
                if let Some(challenge)=gate.request(true,now,b,[31;32]).unwrap(){control.try_publish(&up,QoS::AtLeastOnce,false,challenge.to_vec()).unwrap();}
            }else if b.len()==wire::WAKE_PROOF+wire::TIME_STATEMENT_BYTES&&!admitted{
                assert_eq!(gate.verify(true,now,&b[..wire::WAKE_PROOF]).unwrap(),session);admitted=true;
                transport=Some(MqttStream::connect(broker.clone(),board,id,true).unwrap());
                control.try_publish(&up,QoS::AtLeastOnce,false,req.encode().unwrap().to_vec()).unwrap();
            }else if b.len()==wire::OPEN_CHALLENGE_BYTES&&admitted&&!signed{
                let (r,nonce)=OpenRequest::decode_challenge(b).unwrap();assert_eq!(r,req);
                let proof=wire::sign_open(board,id,nonce,req.purpose,&key).unwrap();
                control.try_publish(&up,QoS::AtLeastOnce,false,req.proof(proof).unwrap().to_vec()).unwrap();signed=true;
            }else if b==req.ready().unwrap(){ready=true;}
        }
    }
    assert!(admitted&&signed);let deadline=Instant::now()+Duration::from_secs(5);
    let server_socket=loop{if let Ok((s,_))=listener.accept(){break s;}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(10));};
    server_socket.set_nonblocking(false).unwrap();server_socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();server_socket.set_write_timeout(Some(Duration::from_secs(15))).unwrap();
    let server_task=std::thread::spawn(move||{
        let mut tls=StreamOwned::new(ServerConnection::new(Arc::new(sc)).unwrap(),server_socket);let mut got=vec![0;MARKER.len()];tls.read_exact(&mut got).unwrap();assert_eq!(got,MARKER);assert!(tls.conn.peer_certificates().is_some());tls.write_all(MARKER).unwrap();tls.flush().unwrap();
    });
    let mut tls=StreamOwned::new(ClientConnection::new(Arc::new(cc),ServerName::try_from("crab-ota.local").unwrap()).unwrap(),transport.unwrap());tls.write_all(MARKER).unwrap();tls.flush().unwrap();let mut reply=vec![0;MARKER.len()];tls.read_exact(&mut reply).unwrap();assert_eq!(reply,MARKER);
    server_task.join().unwrap();drop(tls);
    // Recovery reboot with invalid RTC must get a fresh independent signed
    // time statement over the exact durable session even after stream open.
    let time_nonce=[81;32];let request=wire::time_request(board_hash,session,time_nonce).unwrap();
    control.try_publish(&up,QoS::AtLeastOnce,false,request.to_vec()).unwrap();let issued=Instant::now();
    let proof=loop{
        assert!(issued.elapsed()<Duration::from_secs(5));
        if let Ok(Ok(Event::Incoming(Packet::Publish(p))))=conn.recv_timeout(Duration::from_millis(100)){
            let b=p.payload.as_ref();if p.topic==down&&b.len()==wire::TIME_REPLY_BYTES&&&b[..8]==b"CRMTIR1\0"&&b[8..88]==request[8..]{break b[88..].to_vec();}
        }
    };
    let verifier=crab_update::trusted_time::TimeVerifier::new(&time_verify,board_hash,time_seconds);
    assert_eq!(verifier.verify(&proof,time_nonce,issued.elapsed().as_millis() as u64).unwrap().unix_seconds(),time_seconds);
    assert!(verifier.verify(&proof,[82;32],1).is_none());drop(relay);
    let observed=std::fs::read(dir.join("opaque.bin")).unwrap();assert!(!observed.windows(MARKER.len()).any(|p|p==MARKER));
}

#[test]
#[ignore="run isolated open MQTT fixture"]
fn wrong_tls_server_identity_cannot_receive_firmware_plaintext(){
    let dir=std::path::PathBuf::from(std::env::var("CRAB_MQTT_STREAM_TEST_DIR").unwrap());
    let port=std::fs::read_to_string(dir.join("port")).unwrap().parse::<u16>().unwrap();
    let mut ca_params=CertificateParams::new(vec![]).unwrap();ca_params.is_ca=IsCa::Ca(BasicConstraints::Constrained(0));ca_params.key_usages=vec![KeyUsagePurpose::KeyCertSign];
    let ca_key=KeyPair::generate().unwrap();let ca=ca_params.self_signed(&ca_key).unwrap();
    let leaf=|name:&str,eku:ExtendedKeyUsagePurpose|{let mut p=CertificateParams::new(vec![name.into()]).unwrap();p.extended_key_usages=vec![eku];let k=KeyPair::generate().unwrap();(p.signed_by(&k,&ca,&ca_key).unwrap(),k)};
    // Even a certificate from the enrolled CA must have the pinned name.
    let (server,sk)=leaf("wrong.example",ExtendedKeyUsagePurpose::ServerAuth);let (client,ck)=leaf("c6-020102030408",ExtendedKeyUsagePurpose::ClientAuth);
    let mut roots=RootCertStore::empty();roots.add(ca.der().clone()).unwrap();let provider=Arc::new(rustls::crypto::ring::default_provider());
    let verifier=WebPkiClientVerifier::builder_with_provider(Arc::new(roots.clone()),provider.clone()).build().unwrap();
    let sc=ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap().with_client_cert_verifier(verifier).with_single_cert(vec![server.der().clone()],PrivatePkcs8KeyDer::from(sk.serialize_der()).into()).unwrap();
    let cc=ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_client_auth_cert(vec![client.der().clone()],PrivatePkcs8KeyDer::from(ck.serialize_der()).into()).unwrap();
    let id=StreamId{session:[41;16],stream:[42;16]};let board="c6-020102030408";
    let broker=move||Broker{host:"127.0.0.1".into(),port,user:String::new(),password:String::new(),keep_alive:10};
    let barrier=Arc::new(Barrier::new(2));let b=barrier.clone();
    let server_task=std::thread::spawn(move||{let transport=MqttStream::connect(broker(),board,id,false).unwrap();b.wait();let mut tls=StreamOwned::new(ServerConnection::new(Arc::new(sc)).unwrap(),transport);let mut got=[0;64];assert!(tls.read(&mut got).is_err());assert!(tls.conn.peer_certificates().is_none());});
    let transport=MqttStream::connect(broker(),board,id,true).unwrap();barrier.wait();
    let mut tls=StreamOwned::new(ClientConnection::new(Arc::new(cc),ServerName::try_from("crab-ota.local").unwrap()).unwrap(),transport);
    assert!(tls.write_all(MARKER).and_then(|_|tls.flush()).is_err());drop(tls);server_task.join().unwrap();
    let observed=std::fs::read(dir.join("opaque.bin")).unwrap();assert!(!observed.windows(MARKER.len()).any(|p|p==MARKER));
}
