//! Bounded ordered byte stream over an untrusted MQTT broker. Only opaque
//! end-to-end TLS records may be carried. QoS1/ACKs provide delivery, NOT
//! authorization or confidentiality; the pinned TLS connection and signed
//! wake/open proof are mandatory at the adapter. An attacker can cause DoS.
use p256::ecdsa::{Signature, SigningKey,VerifyingKey,signature::{Signer,Verifier}};
use sha2::{Digest,Sha256};
use std::io;

pub const MAX_DATA:usize=1024;
const HEADER:usize=48;
const MAGIC:&[u8;8]=b"CRMT1\0\0\0";
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct StreamId{pub session:[u8;16],pub stream:[u8;16]}
impl StreamId{
    fn valid(self)->bool{self.session!=[0;16]&&self.stream!=[0;16]}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Kind{Data=1,Ack=2,Close=3}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Frame{pub id:StreamId,pub kind:Kind,pub seq:u32,pub data:Vec<u8>}
fn invalid()->io::Error{io::ErrorKind::InvalidData.into()}
impl Frame{
    pub fn encode(&self)->io::Result<Vec<u8>>{
        if !self.id.valid() || self.seq==0||self.data.len()>MAX_DATA||
            (self.kind==Kind::Data)!=(!self.data.is_empty()){return Err(invalid());}
        let mut b=vec![0;HEADER];b[..8].copy_from_slice(MAGIC);
        b[8..24].copy_from_slice(&self.id.session);b[24..40].copy_from_slice(&self.id.stream);
        b[40]=self.kind as u8;b[42..44].copy_from_slice(&(self.data.len() as u16).to_le_bytes());
        b[44..48].copy_from_slice(&self.seq.to_le_bytes());b.extend_from_slice(&self.data);Ok(b)
    }
    pub fn decode(b:&[u8])->io::Result<Self>{
        if b.len()<HEADER||b.len()>HEADER+MAX_DATA||&b[..8]!=MAGIC||b[41]!=0{return Err(invalid());}
        let kind=match b[40]{1=>Kind::Data,2=>Kind::Ack,3=>Kind::Close,_=>return Err(invalid())};
        let n=u16::from_le_bytes(b[42..44].try_into().unwrap()) as usize;
        if b.len()!=HEADER+n{return Err(invalid());}
        let f=Self{id:StreamId{session:b[8..24].try_into().unwrap(),stream:b[24..40].try_into().unwrap()},
            kind,seq:u32::from_le_bytes(b[44..48].try_into().unwrap()),data:b[48..].to_vec()};
        f.encode()?;Ok(f)
    }
}
/// MQTT wake uses a separate domain from LAN UDP. Both board and randomly
/// selected session ID are signed; no generic command string is accepted.
pub const WAKE_REQ:usize=56;
pub const WAKE_CHALLENGE:usize=88;
pub const WAKE_PROOF:usize=152;
pub fn wake_request(board:[u8;32],session:[u8;16])->io::Result<[u8;WAKE_REQ]>{
    if board==[0;32]||session==[0;16]{return Err(invalid());}
    let mut b=[0;WAKE_REQ];b[..8].copy_from_slice(b"CRMWAK1\0");b[8..40].copy_from_slice(&board);b[40..].copy_from_slice(&session);Ok(b)
}
pub fn wake_challenge(request:&[u8],nonce:[u8;32])->io::Result<[u8;WAKE_CHALLENGE]>{
    if request.len()!=WAKE_REQ||&request[..8]!=b"CRMWAK1\0"||request[8..40]==[0;32]||request[40..]==[0;16]||nonce==[0;32]{return Err(invalid());}
    let mut b=[0;WAKE_CHALLENGE];b[..WAKE_REQ].copy_from_slice(request);
    b[..8].copy_from_slice(b"CRMCHL1\0");b[WAKE_REQ..].copy_from_slice(&nonce);Ok(b)
}
pub fn sign_wake(challenge:&[u8;WAKE_CHALLENGE],authority:&SigningKey)->io::Result<[u8;WAKE_PROOF]>{
    if &challenge[..8]!=b"CRMCHL1\0"||challenge[8..40]==[0;32]||challenge[40..56]==[0;16]||challenge[56..]==[0;32]{return Err(invalid());}
    let mut b=[0;WAKE_PROOF];b[..WAKE_CHALLENGE].copy_from_slice(challenge);b[..8].copy_from_slice(b"CRMPRF1\0");
    let sig:Signature=authority.sign(&b[..WAKE_CHALLENGE]);b[WAKE_CHALLENGE..].copy_from_slice(&sig.to_bytes());Ok(b)
}
/// The board owns the gate and its monotonic clock. Disable revokes pending
/// admission; the transport session of an already durable update is separate
/// and must recover/finish before the normal application resumes.
pub struct WakeGate{
    board:[u8;32],authority:VerifyingKey,
    pending:Option<([u8;WAKE_CHALLENGE],u64)>,earliest:u64,
}
impl WakeGate{
    pub fn new(board:[u8;32],authority:VerifyingKey)->Self{Self{board,authority,pending:None,earliest:0}}
    pub fn cancel(&mut self){self.pending=None;}
    pub fn request(&mut self,enabled:bool,now_ms:u64,req:&[u8],nonce:[u8;32])->io::Result<Option<[u8;WAKE_CHALLENGE]>>{
        if !enabled{self.cancel();return Ok(None);}
        if now_ms<self.earliest||req.len()!=WAKE_REQ||req[8..40]!=self.board{return Ok(None);}
        let c=wake_challenge(req,nonce)?;
        self.earliest=now_ms.checked_add(1000).ok_or_else(invalid)?;
        self.pending=Some((c,now_ms));
        Ok(Some(c))
    }
    /// Consumes the single challenge even for malformed proof. No replay or
    /// unsolicited wake can stop logic. This authorizes only tunnel setup.
    pub fn verify(&mut self,enabled:bool,now_ms:u64,proof:&[u8])->io::Result<[u8;16]>{
        let (mut challenge,issued)=self.pending.take().ok_or_else(invalid)?;
        if !enabled||proof.len()!=WAKE_PROOF||now_ms.checked_sub(issued).filter(|t|*t<=5000).is_none(){return Err(invalid());}
        challenge[..8].copy_from_slice(b"CRMPRF1\0");
        if proof[..WAKE_CHALLENGE]!=challenge{return Err(invalid());}
        let sig=Signature::from_slice(&proof[WAKE_CHALLENGE..]).map_err(|_|invalid())?;
        self.authority.verify(&challenge,&sig).map_err(|_|io::ErrorKind::PermissionDenied)?;
        Ok(challenge[40..56].try_into().unwrap())
    }
}

/// Fresh peer opening proof. The editor issues an unpredictable challenge for
/// this exact board/session/stream; the enrolled device signs before the host
/// allocates a local TLS socket. Open mode and direction are bound into proof.
pub const OPEN_BYTES:usize=144;
pub fn open_payload(board:&str,id:StreamId,challenge:[u8;32],purpose:u8)->io::Result<[u8;80]>{
    if !id.valid() || challenge==[0;32] || !board.starts_with("c6-") || board.len()!=15
        || !board[3..].bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) || !(1..=4).contains(&purpose){return Err(invalid());}
    let mut b=[0;80];b[..8].copy_from_slice(b"CRMOP1\0\0");b[8]=purpose;
    b[16..48].copy_from_slice(&challenge);
    // Hash the entire board identity and both stream IDs with domain separation.
    let mut h=Sha256::new();h.update(b"CrabLogic/MQTT/TLS/stream\0");
    h.update(board.as_bytes());h.update(id.session);h.update(id.stream);
    b[48..].copy_from_slice(&h.finalize());Ok(b)
}
pub fn sign_open(board:&str,id:StreamId,challenge:[u8;32],purpose:u8,key:&SigningKey)->io::Result<[u8;OPEN_BYTES]>{
    let b=open_payload(board,id,challenge,purpose)?;let signature:Signature=key.sign(&b);
    let mut out=[0;OPEN_BYTES];out[..80].copy_from_slice(&b);out[80..].copy_from_slice(&signature.to_bytes());Ok(out)
}
pub fn verify_open(board:&str,id:StreamId,challenge:[u8;32],purpose:u8,key:&VerifyingKey,proof:&[u8])->io::Result<()>{
    if proof.len()!=OPEN_BYTES||proof[..80]!=open_payload(board,id,challenge,purpose)?{return Err(invalid());}
    let sig=Signature::from_slice(&proof[80..]).map_err(|_|invalid())?;
    key.verify(&proof[..80],&sig).map_err(|_|io::ErrorKind::PermissionDenied.into())
}
/// Tunnel open exchange. Session ID and stream ID are explicit in every
/// envelope; the signed proof covers both, the board, purpose and nonce.
pub const OPEN_REQUEST_BYTES:usize=48;
pub const OPEN_CHALLENGE_BYTES:usize=80;
pub const OPEN_PROOF_PACKET_BYTES:usize=192;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct OpenRequest{pub id:StreamId,pub purpose:u8}
impl OpenRequest{
    pub fn encode(self)->io::Result<[u8;OPEN_REQUEST_BYTES]>{
        if !self.id.valid()||!(1..=4).contains(&self.purpose){return Err(invalid());}
        let mut b=[0;OPEN_REQUEST_BYTES];b[..8].copy_from_slice(b"CRMORQ1\0");
        b[8..24].copy_from_slice(&self.id.session);b[24..40].copy_from_slice(&self.id.stream);b[40]=self.purpose;Ok(b)
    }
    pub fn decode(b:&[u8])->io::Result<Self>{
        if b.len()!=OPEN_REQUEST_BYTES||&b[..8]!=b"CRMORQ1\0"||b[41..]!=[0;7]{return Err(invalid());}
        let r=Self{id:StreamId{session:b[8..24].try_into().unwrap(),stream:b[24..40].try_into().unwrap()},purpose:b[40]};
        r.encode()?;Ok(r)
    }
    pub fn challenge(self,nonce:[u8;32])->io::Result<[u8;OPEN_CHALLENGE_BYTES]>{
        if nonce==[0;32]{return Err(invalid());}
        let mut b=[0;OPEN_CHALLENGE_BYTES];b[..OPEN_REQUEST_BYTES].copy_from_slice(&self.encode()?);
        b[..8].copy_from_slice(b"CRMOCQ1\0");b[OPEN_REQUEST_BYTES..].copy_from_slice(&nonce);Ok(b)
    }
    pub fn decode_challenge(b:&[u8])->io::Result<(Self,[u8;32])>{
        if b.len()!=OPEN_CHALLENGE_BYTES||&b[..8]!=b"CRMOCQ1\0"||b[OPEN_REQUEST_BYTES..]==[0;32]{return Err(invalid());}
        let mut header:[u8;OPEN_REQUEST_BYTES]=b[..OPEN_REQUEST_BYTES].try_into().unwrap();
        header[..8].copy_from_slice(b"CRMORQ1\0");Ok((Self::decode(&header)?,b[OPEN_REQUEST_BYTES..].try_into().unwrap()))
    }
    pub fn proof(self,proof:[u8;OPEN_BYTES])->io::Result<[u8;OPEN_PROOF_PACKET_BYTES]>{
        let mut b=[0;OPEN_PROOF_PACKET_BYTES];b[..OPEN_REQUEST_BYTES].copy_from_slice(&self.encode()?);
        b[..8].copy_from_slice(b"CRMOPR1\0");b[OPEN_REQUEST_BYTES..].copy_from_slice(&proof);Ok(b)
    }
    pub fn decode_proof(b:&[u8])->io::Result<(Self,[u8;OPEN_BYTES])>{
        if b.len()!=OPEN_PROOF_PACKET_BYTES||&b[..8]!=b"CRMOPR1\0"{return Err(invalid());}
        let mut header:[u8;OPEN_REQUEST_BYTES]=b[..OPEN_REQUEST_BYTES].try_into().unwrap();
        header[..8].copy_from_slice(b"CRMORQ1\0");Ok((Self::decode(&header)?,b[OPEN_REQUEST_BYTES..].try_into().unwrap()))
    }
    pub fn ready(self)->io::Result<[u8;OPEN_REQUEST_BYTES]>{
        let mut b=self.encode()?;b[..8].copy_from_slice(b"CRMRDY1\0");Ok(b)
    }
}
/// Host-side gate. Limits outstanding unsigned open requests; a valid
/// one-shot proof is mandatory before opening or allocating a local socket.
pub struct OpenGate{
    session:[u8;16],pending:Vec<(OpenRequest,[u8;32],u64)>,accepted:Vec<[u8;16]>,
}
impl OpenGate{
    pub fn new(session:[u8;16])->io::Result<Self>{
        if session==[0;16]{return Err(invalid());}
        Ok(Self{session,pending:Vec::new(),accepted:Vec::new()})
    }
    pub fn challenge(&mut self,req:OpenRequest,nonce:[u8;32],now:u64)->io::Result<Option<[u8;OPEN_CHALLENGE_BYTES]>>{
        self.pending.retain(|(_,_,issued)|now.checked_sub(*issued).is_some_and(|t|t<=5000));
        if req.id.session!=self.session||self.pending.len()>=4||self.accepted.len()>=1024||
            self.accepted.contains(&req.id.stream)||self.pending.iter().any(|(r,_,_)|r.id.stream==req.id.stream){return Ok(None);}
        let reply=req.challenge(nonce)?;
        self.pending.push((req,nonce,now));Ok(Some(reply))
    }
    pub fn verify(&mut self,board:&str,key:&VerifyingKey,packet:&[u8],now:u64)->io::Result<OpenRequest>{
        let (req,proof)=OpenRequest::decode_proof(packet)?;
        let i=self.pending.iter().position(|(r,_,_)|*r==req).ok_or_else(invalid)?;
        let (_,nonce,issued)=self.pending.swap_remove(i);
        if now.checked_sub(issued).filter(|t|*t<=5000).is_none() {return Err(invalid());}
        verify_open(board,req.id,nonce,req.purpose,key,&proof)?;
        self.accepted.push(req.id.stream);Ok(req)
    }
}

/// At most one outbound frame and one received chunk pending per direction.
/// Never ACK until its bytes have been accepted by the consumer.
pub struct Ordered {
    id:StreamId,send:u32,receive:u32,pending:Option<Frame>,last:Option<[u8;32]>,closed:bool,
}
impl Ordered{
    pub fn new(id:StreamId)->io::Result<Self>{
        if !id.valid(){return Err(invalid());}
        Ok(Self{id,send:1,receive:1,pending:None,last:None,closed:false})
    }
    pub fn queue(&mut self,bytes:&[u8])->io::Result<&Frame>{
        if self.closed||self.pending.is_some()||bytes.is_empty()||bytes.len()>MAX_DATA{return Err(io::ErrorKind::WouldBlock.into());}
        self.pending=Some(Frame{id:self.id,kind:Kind::Data,seq:self.send,data:bytes.to_vec()});
        Ok(self.pending.as_ref().unwrap())
    }
    pub fn pending(&self)->Option<&Frame>{self.pending.as_ref()}
    pub fn matches(&self,id:StreamId)->bool{self.id==id}
    pub fn ack(&mut self,f:&Frame)->io::Result<bool>{
        if f.id!=self.id||f.kind!=Kind::Ack||!f.data.is_empty() {return Err(invalid());}
        if self.pending.as_ref().is_some_and(|p|p.seq==f.seq){
            self.send=self.send.checked_add(1).ok_or_else(invalid)?;self.pending=None;return Ok(true)
        }
        Ok(false)
    }
    /// Reissue ACK for only the exact last duplicate; out-of-order frames
    /// are ignored, never appended to the TLS stream.
    pub fn accept(&mut self,f:&Frame,write:impl FnOnce(&[u8])->io::Result<()>)->io::Result<Option<Frame>>{
        if self.closed||f.id!=self.id||f.kind!=Kind::Data||f.data.is_empty()||f.data.len()>MAX_DATA{return Err(invalid());}
        let h:[u8;32]=Sha256::digest(&f.data).into();
        if f.seq==self.receive {
            write(&f.data)?;
            self.receive=self.receive.checked_add(1).ok_or_else(invalid)?;self.last=Some(h);
        } else if self.receive.checked_sub(1)==Some(f.seq){
            if self.last!=Some(h){return Err(invalid());}
        }else{return Ok(None)}
        Ok(Some(Frame{id:self.id,kind:Kind::Ack,seq:f.seq,data:vec![]}))
    }
    pub fn close(&mut self){self.closed=true;self.pending=None;}
}
/// Fixed topics from the physically enrolled MAC, never from project strings.
/// Broker payloads are not trusted as identities. Direction is explicit.
pub fn topic(board:&str,up:bool)->io::Result<String>{
    if board.len()!=15||!board.starts_with("c6-")||!board[3..].bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err(invalid());}
    Ok(format!("crab/ota/v1/{board}/tls/{}",if up{"up"}else{"down"}))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn duplicates_and_lost_ack_do_not_duplicate_tls(){
        let id=StreamId{session:[1;16],stream:[2;16]};let mut a=Ordered::new(id).unwrap();let mut b=Ordered::new(id).unwrap();let mut dest:Vec<u8>=Vec::new();
        let data=a.queue(b"opaque").unwrap().clone();
        let _lost=b.accept(&data,|p|{dest.extend_from_slice(p);Ok(())}).unwrap();
        let ack=b.accept(&data,|_|panic!("duplicate TLS bytes")).unwrap().unwrap();
        assert!(a.ack(&ack).unwrap());assert_eq!(dest,b"opaque");assert!(a.pending().is_none());
        let mut bad=data;bad.data[0]^=1;assert!(b.accept(&bad,|_|Ok(())).is_err());
    }
    #[test]fn no_cross_stream_or_reordering(){
        let id=StreamId{session:[1;16],stream:[2;16]};let mut r=Ordered::new(id).unwrap();
        let mut f=Frame{id,kind:Kind::Data,seq:2,data:vec![1,2]};
        assert!(r.accept(&f,|_|panic!("out of order")).unwrap().is_none());
        f.id.stream=[3;16];f.seq=1;assert!(r.accept(&f,|_|panic!("cross stream")).is_err());
        assert_eq!(Frame::decode(&f.encode().unwrap()).unwrap(),f);
        let mut bytes=f.encode().unwrap();bytes.push(1);assert!(Frame::decode(&bytes).is_err());
    }
    #[test]fn mqtt_wake_is_disabled_by_default_and_replay_denied(){
        let key=SigningKey::from_slice(&[4;32]).unwrap();let mut gate=WakeGate::new([1;32],*key.verifying_key());
        let req=wake_request([1;32],[2;16]).unwrap();
        assert!(gate.request(false,0,&req,[3;32]).unwrap().is_none());
        let challenge=gate.request(true,1,&req,[3;32]).unwrap().unwrap();
        let proof=sign_wake(&challenge,&key).unwrap();
        assert_eq!(gate.verify(true,10,&proof).unwrap(),[2;16]);
        assert!(gate.verify(true,11,&proof).is_err());
        let challenge=gate.request(true,1002,&req,[4;32]).unwrap().unwrap();
        let stale=sign_wake(&challenge,&key).unwrap();
        assert!(gate.verify(false,1003,&stale).is_err());
        assert!(gate.verify(true,1004,&stale).is_err());
    }
    #[test]fn one_shot_open_gate_bound_to_active_session(){
        let key=SigningKey::from_slice(&[4;32]).unwrap();
        let mut gate=OpenGate::new([1;16]).unwrap();
        let req=OpenRequest{id:StreamId{session:[1;16],stream:[2;16]},purpose:1};
        let c=gate.challenge(req,[3;32],1).unwrap().unwrap();
        let (req,nonce)=OpenRequest::decode_challenge(&c).unwrap();
        let proof=sign_open("c6-020102030405",req.id,nonce,req.purpose,&key).unwrap();
        let p=req.proof(proof).unwrap();
        assert_eq!(gate.verify("c6-020102030405",key.verifying_key(),&p,2).unwrap(),req);
        assert!(gate.verify("c6-020102030405",key.verifying_key(),&p,2).is_err());
        assert!(gate.challenge(req,[4;32],3).unwrap().is_none());
    }
    #[test]fn peer_open_is_board_stream_purpose_and_nonce_bound(){
        let key=SigningKey::from_slice(&[4;32]).unwrap();let id=StreamId{session:[1;16],stream:[2;16]};
        let board="c6-020102030405";let p=sign_open(board,id,[3;32],1,&key).unwrap();
        assert!(verify_open(board,id,[3;32],1,key.verifying_key(),&p).is_ok());
        assert!(verify_open(board,id,[4;32],1,key.verifying_key(),&p).is_err());
        assert!(verify_open(board,id,[3;32],2,key.verifying_key(),&p).is_err());
        assert!(verify_open("c6-020102030406",id,[3;32],1,key.verifying_key(),&p).is_err());
    }
}

/// The verified device seals its management route before writing Prepared.
/// The booted main and Recovery verify this exact transaction against the
/// authenticated journal. The all-zero session means explicit LAN (not a
/// missing/corrupted record). This signature is distinct from wake, grants,
/// manifests and the device-open proof; it does not authorize flash writes.
pub const ROUTE_BYTES:usize=144;
pub fn seal_route(board:[u8;32],transaction:crate::recovery::Transaction,session:Option<[u8;16]>,device:&SigningKey)->io::Result<[u8;ROUTE_BYTES]>{
    if board==[0;32]||transaction.generation==0||transaction.id==[0;16]||session==Some([0;16]){return Err(invalid());}
    let mut b=[0;ROUTE_BYTES];b[..8].copy_from_slice(b"CRMRT1\0\0");b[8..40].copy_from_slice(&board);
    b[40..48].copy_from_slice(&transaction.generation.to_le_bytes());b[48..64].copy_from_slice(&transaction.id);
    b[64..80].copy_from_slice(&session.unwrap_or([0;16]));
    let sig:Signature=device.sign(&b[..80]);b[80..].copy_from_slice(&sig.to_bytes());Ok(b)
}
pub fn verify_route(board:[u8;32],transaction:crate::recovery::Transaction,device:&VerifyingKey,route:&[u8])->io::Result<Option<[u8;16]>>{
    if route.len()!=ROUTE_BYTES||&route[..8]!=b"CRMRT1\0\0"||board==[0;32]||transaction.generation==0||transaction.id==[0;16]
        ||route[8..40]!=board||route[40..48]!=transaction.generation.to_le_bytes()||route[48..64]!=transaction.id{return Err(invalid());}
    let sig=Signature::from_slice(&route[80..]).map_err(|_|invalid())?;
    device.verify(&route[..80],&sig).map_err(|_|io::ErrorKind::PermissionDenied)?;
    let session:[u8;16]=route[64..80].try_into().unwrap();Ok((session!=[0;16]).then_some(session))
}
#[cfg(test)]
#[test]
fn durable_route_is_bound_to_device_board_transaction_and_session(){
    use crate::recovery::Transaction;
    let key=SigningKey::from_slice(&[4;32]).unwrap();let key2=SigningKey::from_slice(&[5;32]).unwrap();
    let tx=Transaction{generation:7,id:[8;16]};let board=[9;32];
    let mut b=seal_route(board,tx,Some([3;16]),&key).unwrap();
    assert_eq!(verify_route(board,tx,key.verifying_key(),&b).unwrap(),Some([3;16]));
    assert!(verify_route([6;32],tx,key.verifying_key(),&b).is_err());
    assert!(verify_route(board,Transaction{generation:8,..tx},key.verifying_key(),&b).is_err());
    assert!(verify_route(board,tx,key2.verifying_key(),&b).is_err());
    b[64]^=1;assert!(verify_route(board,tx,key.verifying_key(),&b).is_err());
    let lan=seal_route(board,tx,None,&key).unwrap();assert_eq!(verify_route(board,tx,key.verifying_key(),&lan).unwrap(),None);
    assert!(verify_route(board,tx,key.verifying_key(),&[]).is_err());
}

/// Device proxy receives SHA-256 of the fixed stream-open transcript. P-256
/// signs the already hashed transcript, exactly once (no double hashing).
pub fn sign_open_digest(key:&SigningKey,digest:&[u8;32])->io::Result<[u8;64]>{
    use p256::ecdsa::signature::hazmat::PrehashSigner;
    let signature:Signature=key.sign_prehash(digest).map_err(|_|invalid())?;
    Ok(signature.to_bytes().into())
}

/// Time-only bootstrap on a pending, sealed MQTT route after a cold reset.
/// The relay returns an independently signed CRBTIM1 statement for the
/// exact nonce. This is not a wake, stream opening, or flash permission.
pub const TIME_REQ_BYTES:usize=88;
pub const TIME_STATEMENT_BYTES:usize=144;
pub const TIME_REPLY_BYTES:usize=TIME_REQ_BYTES+TIME_STATEMENT_BYTES;
pub fn time_request(board:[u8;32],session:[u8;16],nonce:[u8;32])->io::Result<[u8;TIME_REQ_BYTES]>{
    if board==[0;32]||session==[0;16]||nonce==[0;32]{return Err(invalid());}
    let mut b=[0;TIME_REQ_BYTES];b[..8].copy_from_slice(b"CRMTIQ1\0");b[8..40].copy_from_slice(&board);b[40..56].copy_from_slice(&session);b[56..].copy_from_slice(&nonce);Ok(b)
}
pub fn time_reply(request:&[u8],statement:&[u8])->io::Result<[u8;TIME_REPLY_BYTES]>{
    if request.len()!=TIME_REQ_BYTES||&request[..8]!=b"CRMTIQ1\0"||statement.len()!=TIME_STATEMENT_BYTES||&statement[..8]!=b"CRBTIM1\0"||statement[8..40]!=request[8..40]||statement[40..72]!=request[56..88]{return Err(invalid());}
    let mut b=[0;TIME_REPLY_BYTES];b[..TIME_REQ_BYTES].copy_from_slice(request);b[..8].copy_from_slice(b"CRMTIR1\0");b[TIME_REQ_BYTES..].copy_from_slice(statement);Ok(b)
}
#[cfg(test)]
#[test]
fn cold_time_reply_cannot_rebind_nonce_or_board(){
    let req=time_request([1;32],[2;16],[3;32]).unwrap();let mut proof=[0;TIME_STATEMENT_BYTES];proof[..8].copy_from_slice(b"CRBTIM1\0");proof[8..40].copy_from_slice(&[1;32]);proof[40..72].copy_from_slice(&[3;32]);
    assert!(time_reply(&req,&proof).is_ok());proof[40]^=1;assert!(time_reply(&req,&proof).is_err());
}
