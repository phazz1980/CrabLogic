//! Byte transport for end-to-end TLS over the controller's current MQTT
//! broker. This adapter does NOT authenticate a firmware update itself.
//! Its stream is supplied exclusively to pinned TLS, never raw logic/OTA.
use crab_update::mqtt_stream::{self as wire,Frame,Kind,Ordered,StreamId,MAX_DATA};
use rumqttc::{Client,Event,MqttOptions,Packet,QoS,RecvTimeoutError,ConnectReturnCode,SubscribeReasonCode};
use std::{io::{self,Read,Write},collections::VecDeque,time::{Duration,Instant},sync::{Arc,mpsc,atomic::{AtomicBool,Ordering}},thread};

const MAX_RX:usize=4*MAX_DATA;
const RETRY:Duration=Duration::from_millis(350);
const TIMEOUT:Duration=Duration::from_secs(12);

/// Copied only in memory from the controller MQTT block. No Debug/Serialize.
#[derive(Clone)]
pub struct Broker {pub host:String,pub port:u16,pub user:String,pub password:String,pub keep_alive:u16}
pub struct MqttStream {
    client:Client, events:mpsc::Receiver<io::Result<Event>>, ordered:Ordered,
    stop:Arc<AtomicBool>, worker:Option<thread::JoinHandle<()>>,
    tx_topic:String, rx_topic:String, received:VecDeque<u8>, eof:bool,
}
fn failure()->io::Error{io::ErrorKind::ConnectionAborted.into()}
impl MqttStream {
    /// Both peers must have authenticated the session/open proof before
    /// calling. Caller then immediately performs pinned end-to-end mTLS.
    /// MQTT transport deliberately permits the existing unencrypted broker;
    /// no application bytes may be written outside that TLS layer.
    pub fn connect(broker:Broker,board:&str,id:StreamId,device_side:bool)->io::Result<Self>{
        if broker.host.is_empty()||broker.port==0||broker.host.contains("://"){return Err(io::ErrorKind::InvalidInput.into());}
        let mut random=[0u8;12];getrandom::getrandom(&mut random).map_err(|_|failure())?;
        let client_id=format!("clota-{}",random.iter().map(|b|format!("{b:02x}")).collect::<String>());
        let mut opts=MqttOptions::new(client_id,broker.host,broker.port);
        if !broker.user.is_empty(){opts.set_credentials(broker.user,broker.password);}
        opts.set_keep_alive(Duration::from_secs(u64::from(broker.keep_alive.clamp(5,600))));
        opts.set_clean_session(true);
        opts.set_max_packet_size(2048,2048);
        let tx_topic=wire::topic(board,device_side)?;
        let rx_topic=wire::topic(board,!device_side)?;
        let (client,mut connection)=Client::new(opts,16);
        let deadline=Instant::now()+Duration::from_secs(8);
        let mut connected=false;
        while Instant::now()<deadline {
            match connection.recv_timeout(Duration::from_millis(200)){
                Ok(Ok(Event::Incoming(Packet::ConnAck(a)))) if !connected && a.code==ConnectReturnCode::Success && !a.session_present=>{
                    connected=true;client.try_subscribe(rx_topic.clone(),QoS::AtLeastOnce).map_err(|_|failure())?;
                }
                Ok(Ok(Event::Incoming(Packet::SubAck(a)))) if connected=>{
                    if a.return_codes.as_slice()!=[SubscribeReasonCode::Success(QoS::AtLeastOnce)]{return Err(failure());}
                    // The broker event loop must remain active even while
                    // TLS is not reading/writing. In particular a received
                    // final record's ACK must not wait for the next TLS call.
                    let (tx,events)=mpsc::sync_channel(16);
                    let stop=Arc::new(AtomicBool::new(false));
                    let worker_stop=stop.clone();
                    let worker=thread::spawn(move||{
                        while !worker_stop.load(Ordering::Acquire){
                            match connection.recv_timeout(Duration::from_millis(100)){
                                Ok(Ok(e @ Event::Incoming(Packet::Publish(_))))|Ok(Ok(e @ Event::Incoming(Packet::ConnAck(_))))=>{
                                    if let Err(mpsc::TrySendError::Disconnected(_))=tx.try_send(Ok(e)){break;}
                                }
                                Ok(Err(_))|Err(RecvTimeoutError::Disconnected)=>{let _=tx.try_send(Err(failure()));break;}
                                _=>{}
                            }
                        }
                    });
                    return Ok(Self{client,events,ordered:Ordered::new(id)?,stop,worker:Some(worker),tx_topic,rx_topic,received:VecDeque::with_capacity(MAX_RX),eof:false});
                }
                Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) | Ok(Err(_)) | Err(RecvTimeoutError::Disconnected)=>return Err(failure()),
                _=>{}
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    fn publish(&self,f:&Frame)->io::Result<()>{
        self.client.try_publish(&self.tx_topic,QoS::AtLeastOnce,false,f.encode()?).map_err(|_|failure())
    }
    fn pump(&mut self,wait:Duration)->io::Result<()> {
        match self.events.recv_timeout(wait) {
            Ok(Ok(Event::Incoming(Packet::Publish(p)))) if p.topic==self.rx_topic && !p.retain && p.qos==QoS::AtLeastOnce=>{
                let Ok(f)=Frame::decode(&p.payload) else{return Ok(());};
                // Topic is shared by concurrent independent streams; an
                // unrelated packet must not abort or inject into ours.
                if !self.ordered.matches(f.id){return Ok(());}
                match f.kind{
                    Kind::Ack=>{self.ordered.ack(&f)?;}
                    Kind::Data=>{
                        let rx=&mut self.received;
                        let ack=self.ordered.accept(&f,|b|{
                            if rx.len()+b.len()>MAX_RX{return Err(io::ErrorKind::WouldBlock.into());}
                            rx.extend(b);Ok(())
                        });
                        match ack{
                            Ok(Some(a))=>self.publish(&a)?,
                            Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{}, // no ACK, bounded retransmission
                            Ok(None)=>{},
                            Err(e)=>return Err(e)
                        }
                    }
                    Kind::Close=>{self.eof=true;self.ordered.close();}
                }
                Ok(())
            }
            Ok(Ok(Event::Incoming(Packet::ConnAck(_))))|Ok(Err(_))|Err(mpsc::RecvTimeoutError::Disconnected)=>Err(failure()),
            _=>Ok(())
        }
    }
}
impl Drop for MqttStream{
    fn drop(&mut self){
        // Give the independent loop its final bounded opportunity to send
        // a queued ACK (no plaintext application fallback on disconnect).
        std::thread::sleep(Duration::from_millis(100));
        self.stop.store(true,Ordering::Release);
        if let Some(worker)=self.worker.take(){let _=worker.join();}
    }
}
impl MqttStream {
    /// Relay only opaque TLS bytes between the existing local pinned TLS
    /// listener and the broker. The caller must validate one-shot peer proof
    /// before opening this loopback/locally bound socket.
    pub fn bridge_tcp(mut self,mut socket:std::net::TcpStream,cancel:&std::sync::atomic::AtomicBool)->io::Result<()>{
        use std::sync::atomic::Ordering;
        socket.set_nonblocking(true)?;
        let mut b=[0;MAX_DATA];
        let mut last=Instant::now();
        while !cancel.load(Ordering::Acquire) {
            if self.eof && self.received.is_empty(){return Ok(());}
            let mut active=false;
            if !self.received.is_empty(){
                let (a,_)=self.received.as_slices();
                match socket.write(a){
                    Ok(0)=>return Err(failure()),
                    Ok(n)=>{self.received.drain(..n);active=true;}
                    Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{},
                    Err(e)=>return Err(e)
                }
            }
            match socket.read(&mut b){
                Ok(0)=>return Ok(()),
                Ok(n)=>{self.write_all(&b[..n])?;active=true;}
                Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{},
                Err(e)=>return Err(e),
            }
            if active{last=Instant::now();}
            if last.elapsed()>Duration::from_secs(30){return Err(io::ErrorKind::TimedOut.into());}
            // TLS may be waiting on an inbound MQTT chunk even while the
            // local socket has no bytes. Pump both directions every round.
            self.pump(Duration::from_millis(if active{1}else{20}))?;
        }
        Err(io::ErrorKind::Interrupted.into())
    }
}
impl Write for MqttStream{
    fn write(&mut self,buf:&[u8])->io::Result<usize>{
        if buf.is_empty(){return Ok(0);}
        if self.eof{return Err(io::ErrorKind::BrokenPipe.into());}
        let n=buf.len().min(MAX_DATA);
        let f=self.ordered.queue(&buf[..n])?.clone();
        self.publish(&f)?;
        let deadline=Instant::now()+TIMEOUT;let mut retry=Instant::now()+RETRY;
        while self.ordered.pending().is_some(){
            if self.eof{return Err(io::ErrorKind::BrokenPipe.into());}
            if Instant::now()>=deadline{return Err(io::ErrorKind::TimedOut.into());}
            self.pump(Duration::from_millis(50))?;
            if self.ordered.pending().is_some() && Instant::now()>=retry{
                self.publish(&f)?;retry=Instant::now()+RETRY;
            }
        }
        Ok(n)
    }
    fn flush(&mut self)->io::Result<()> {Ok(())}
}
impl Read for MqttStream{
    fn read(&mut self,out:&mut[u8])->io::Result<usize>{
        if out.is_empty(){return Ok(0);}
        let deadline=Instant::now()+TIMEOUT;
        while self.received.is_empty() && !self.eof {
            if Instant::now()>=deadline{return Err(io::ErrorKind::TimedOut.into());}
            self.pump(Duration::from_millis(100))?;
        }
        let n=out.len().min(self.received.len());
        for v in &mut out[..n]{*v=self.received.pop_front().unwrap();}
        Ok(n)
    }
}
