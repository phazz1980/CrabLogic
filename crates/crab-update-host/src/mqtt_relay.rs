//! Host controller-side MQTT wake and authenticated stream dispatcher.
//! The broker is an untrusted message router. Device identity is checked
//! before allocating a bounded relay; the existing local mTLS authority
//! still authenticates every firmware operation on the relayed TCP stream.
use crate::mqtt_stream::{Broker,MqttStream};
use crab_update::{mqtt_stream as wire,transient_probe};
use p256::ecdsa::{SigningKey,VerifyingKey};
use rumqttc::{Client,Connection,Event,Packet,QoS,MqttOptions,RecvTimeoutError,SubscribeReasonCode,ConnectReturnCode};
use std::{io,net::{SocketAddr,TcpStream},sync::{Arc,mpsc,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};
const MAX_LIVE:usize=4;
fn err()->io::Error{io::ErrorKind::ConnectionAborted.into()}
fn random<const N:usize>()->io::Result<[u8;N]>{let mut a=[0;N];getrandom::getrandom(&mut a).map_err(|_|err())?;if a==[0;N]{return Err(err());}Ok(a)}
pub struct Relay {
    cancel:Arc<AtomicBool>,
    worker:Option<thread::JoinHandle<io::Result<()>>>,
}
impl Drop for Relay {
    fn drop(&mut self){
        self.cancel.store(true,Ordering::Release);
        if let Some(worker)=self.worker.take(){let _=worker.join();}
    }
}
/// A relay is local to one verified enrollment and explicit update/logic
/// session, never a global service. Caller has already opened the pinned
/// mTLS listener on `local` and knows the selected board's keys.
pub fn start(
    broker:Broker,board:String,authority:SigningKey,device:VerifyingKey,
    local:SocketAddr,time:impl Fn([u8;32])->io::Result<Vec<u8>>+Send+'static,
)->io::Result<Relay>{
    start_session(broker,board,authority,device,local,random()?,time)
}
/// Durable update retry uses the exact session id persisted before admission.
pub fn start_session(
    broker:Broker,board:String,authority:SigningKey,device:VerifyingKey,
    local:SocketAddr,session:[u8;16],time:impl Fn([u8;32])->io::Result<Vec<u8>>+Send+'static,
)->io::Result<Relay>{
    // Validate board grammar, no wildcards or broker-controlled targets.
    wire::topic(&board,true)?;
    if local.ip().is_unspecified()||local.port()==0{return Err(io::ErrorKind::InvalidInput.into());}
    if session==[0;16]{return Err(io::ErrorKind::InvalidInput.into());}
    let cancel=Arc::new(AtomicBool::new(false));
    let c=cancel.clone();
    let (ready_tx,ready_rx)=mpsc::sync_channel(1);
    let worker=thread::spawn(move||{
        let control=connect(&broker,&board);
        match control {
            Ok((client,connection,up,down))=>{
                ready_tx.send(Ok(())).map_err(|_|err())?;
                run(broker,board,authority,device,local,time,session,c,client,connection,up,down)
            }
            Err(e)=>{let kind=e.kind();let _=ready_tx.send(Err(e));Err(kind.into())}
        }
    });
    let r=Relay{cancel,worker:Some(worker)};
    ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|_|io::ErrorKind::TimedOut)??;
    Ok(r)
}
fn connect(broker:&Broker,board:&str)->io::Result<(Client,Connection,String,String)>{
    let id=format!("clctl-{}",random::<12>()?.iter().map(|b|format!("{b:02x}")).collect::<String>());
    let mut opts=MqttOptions::new(id,&broker.host,broker.port);
    if !broker.user.is_empty(){opts.set_credentials(&broker.user,&broker.password);}
    opts.set_clean_session(true);opts.set_keep_alive(Duration::from_secs(u64::from(broker.keep_alive.clamp(5,600))));
    opts.set_max_packet_size(2048,2048);
    let (client,mut conn)=Client::new(opts,16);
    let up=format!("crab/ota/v1/{board}/ctl/up");let down=format!("crab/ota/v1/{board}/ctl/down");
    let until=Instant::now()+Duration::from_secs(8);let mut connected=false;
    while Instant::now()<until {
        match conn.recv_timeout(Duration::from_millis(100)){
            Ok(Ok(Event::Incoming(Packet::ConnAck(a)))) if !connected&&a.code==ConnectReturnCode::Success&&!a.session_present=>{
                connected=true;client.try_subscribe(&up,QoS::AtLeastOnce).map_err(|_|err())?;
            }
            Ok(Ok(Event::Incoming(Packet::SubAck(a)))) if connected=>{
                if a.return_codes.as_slice()!=[SubscribeReasonCode::Success(QoS::AtLeastOnce)]{return Err(err());}
                return Ok((client,conn,up,down))
            }
            Ok(Ok(Event::Incoming(Packet::ConnAck(_))))|Ok(Err(_))|Err(RecvTimeoutError::Disconnected)=>return Err(err()),
            _=>{}
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
fn send(client:&Client,topic:&str,b:&[u8])->io::Result<()>{
    client.try_publish(topic,QoS::AtLeastOnce,false,b).map_err(|_|err())
}
#[allow(clippy::too_many_arguments)]
fn run(
    broker:Broker,board:String,authority:SigningKey,device:VerifyingKey,local:SocketAddr,
    time:impl Fn([u8;32])->io::Result<Vec<u8>>,session:[u8;16],cancel:Arc<AtomicBool>,
    client:Client,mut conn:Connection,up:String,down:String,
)->io::Result<()>{
    let start=Instant::now();let board_hash=transient_probe::board_hash(&board);
    let request=wire::wake_request(board_hash,session)?;
    let mut gate=wire::OpenGate::new(session)?;
    let mut next_wake=Instant::now();let mut next_time=Instant::now();let mut opened=false;
    let (tx,rx)=mpsc::sync_channel::<wire::OpenRequest>(MAX_LIVE);
    let mut streams:Vec<thread::JoinHandle<io::Result<()>>>=Vec::new();
    let result=(||->io::Result<()> {
        while !cancel.load(Ordering::Acquire){
            let mut i=0;
            while i<streams.len(){if streams[i].is_finished(){let _=streams.swap_remove(i).join();}else{i+=1;}}
            while let Ok(req)=rx.try_recv(){send(&client,&down,&req.ready()?)?;}
            if !opened&&Instant::now()>=next_wake{
                send(&client,&down,&request)?;next_wake=Instant::now()+Duration::from_secs(2);
            }
            match conn.recv_timeout(Duration::from_millis(50)){
                Ok(Ok(Event::Incoming(Packet::Publish(p)))) if p.topic==up&&!p.retain&&p.qos==QoS::AtLeastOnce=>{
                    let bytes=p.payload.as_ref();
                    let now=start.elapsed().as_millis() as u64;
                    if bytes.len()==wire::WAKE_CHALLENGE && &bytes[..8]==b"CRMCHL1\0"&&bytes[8..40]==board_hash&&bytes[40..56]==session{
                        if opened{continue;}
                        let challenge:[u8;wire::WAKE_CHALLENGE]=bytes.try_into().unwrap();
                        let nonce=challenge[56..].try_into().unwrap();
                        let mut proof=wire::sign_wake(&challenge,&authority)?.to_vec();
                        let time_proof=time(nonce)?;
                        if time_proof.len()>512{return Err(io::ErrorKind::InvalidData.into());}
                        proof.extend(time_proof);send(&client,&down,&proof)?;
                    }else if bytes.len()==wire::TIME_REQ_BYTES&&&bytes[..8]==b"CRMTIQ1\0"&&bytes[8..40]==board_hash&&bytes[40..56]==session&&bytes[56..]!=[0;32]&&Instant::now()>=next_time{
                        // Signed trusted time is independent from flash grants
                        // and is available for this durable session after reboot.
                        next_time=Instant::now()+Duration::from_secs(1);
                        let nonce=bytes[56..].try_into().unwrap();
                        if let Ok(reply)=wire::time_reply(bytes,&time(nonce)?){send(&client,&down,&reply)?;}
                    }else if let Ok(req)=wire::OpenRequest::decode(bytes){
                        if streams.len()<MAX_LIVE {
                            if let Some(challenge)=gate.challenge(req,random()?,now)?{
                                send(&client,&down,&challenge)?;
                            }
                        }
                    }else if bytes.len()==wire::OPEN_PROOF_PACKET_BYTES && streams.len()<MAX_LIVE {
                        let Ok(req)=gate.verify(&board,&device,bytes,now) else{continue};
                        opened=true;
                        let b=broker.clone();let id=board.clone();let ready=tx.clone();let c=cancel.clone();
                        streams.push(thread::spawn(move||{
                            let stream=MqttStream::connect(b,&id,req.id,false)?;
                            let socket=TcpStream::connect_timeout(&local,Duration::from_secs(3))?;
                            ready.try_send(req).map_err(|_|err())?;
                            stream.bridge_tcp(socket,&c)
                        }));
                    }
                }
                Ok(Ok(Event::Incoming(Packet::ConnAck(_))))|Ok(Err(_))|Err(RecvTimeoutError::Disconnected)=>return Err(err()),
                _=>{}
            }
        }
        Ok(())
    })();
    cancel.store(true,Ordering::Release);
    for stream in streams{let _=stream.join();}
    result
}
