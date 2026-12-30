const net=require('node:net'), fs=require('node:fs'), path=require('node:path');
const dir=process.env.CRAB_MQTT_STREAM_TEST_DIR;
if(!dir)throw Error('test dir required');
let serial=1, dropped=false;
const peers=new Set(), packets=[];
function str(s){const b=Buffer.from(s),n=Buffer.alloc(2);n.writeUInt16BE(b.length);return Buffer.concat([n,b]);}
function send(s,type,body){let n=body.length, h=[type];do{let b=n%128;n=Math.floor(n/128);if(n)b|=128;h.push(b);}while(n);s.write(Buffer.concat([Buffer.from(h),body]));}
// Optional isolated editor discovery fixture. Only synthetic keys, never real profiles.
const discoveryRoot=process.env.CRAB_MQTT_EDITOR_FIXTURE_CONFIG;
const discoveryBoards=[];
if(discoveryRoot){
 const crypto=require('node:crypto');
 for(const [id,name,caps,pinned] of [['c6-012345abcdef','test-verified','discovery,mqtt_ota1',true],['c6-000000000001','test-unverified','mqtt_ota1',false],['c6-000000000002','test-old','discovery',true]]){
   const {publicKey,privateKey}=crypto.generateKeyPairSync('ec',{namedCurve:'prime256v1'});
   if(pinned){const base=path.join(discoveryRoot,'ota',id);fs.mkdirSync(base,{recursive:true});const jwk=publicKey.export({format:'jwk'});fs.writeFileSync(path.join(base,'device.pub'),Buffer.concat([Buffer.from([4]),Buffer.from(jwk.x,'base64url'),Buffer.from(jwk.y,'base64url')]));fs.writeFileSync(path.join(base,'ota.json'),JSON.stringify({listen:'127.0.0.1:12345',board_id:id}));}
   discoveryBoards.push({id,name,caps,privateKey});
 }
}
function discoverReply(socket,p,topic,payload){
 if(!discoveryRoot||topic!=='crablogic/v1/discovery/ota/request'||payload.length!==68||payload.subarray(0,4).toString()!=='CDQ1'||!p.subs.has('crablogic/v1/discovery/ota/response/+'))return;
 const crypto=require('node:crypto');
 for(const b of discoveryBoards){
   const fields=[b.id,b.name,'esp32c6','2.5.12','synthetic',b.caps].map(x=>{const d=Buffer.from(x),n=Buffer.alloc(2);n.writeUInt16LE(d.length);return Buffer.concat([n,d]);});
   const reply=Buffer.concat([Buffer.from('CDR1'),payload.subarray(4),...fields]);
   const sig=crypto.sign('sha256',Buffer.concat([Buffer.from('CrabLogic MQTT discovery reply v1\0'),reply]),{key:b.privateKey,dsaEncoding:'ieee-p1363'});
   const next=Buffer.alloc(2);next.writeUInt16BE(serial++%65535+1);
   send(socket,0x32,Buffer.concat([str('crablogic/v1/discovery/ota/response/'+b.id),next,reply,sig]));
 }
 fs.writeFileSync(path.join(dir,'discovery-replied'),'yes');
}
const server=net.createServer(socket=>{
 const p={socket,subs:new Set(),connected:false};peers.add(p);let pending=Buffer.alloc(0);
 socket.on('error',()=>{});socket.on('close',()=>peers.delete(p));
 function handle(type,body){
   const kind=type>>4;
   if(kind===1&&!p.connected){p.connected=true;send(socket,0x20,Buffer.from([0,0]));return;}
   if(!p.connected)return socket.destroy();
   if(kind===8){const id=body.subarray(0,2);let pos=2;const grants=[];while(pos+3<=body.length){const n=body.readUInt16BE(pos);pos+=2;if(pos+n+1>body.length)return socket.destroy();const t=body.subarray(pos,pos+n).toString();pos+=n;if(body[pos++]!==1)return socket.destroy();p.subs.add(t);grants.push(1);}send(socket,0x90,Buffer.concat([id,Buffer.from(grants)]));return;}
   if(kind===3){if((type&7)!==2||body.length<4)return socket.destroy();const n=body.readUInt16BE(0);if(n+4>body.length)return socket.destroy();const t=body.subarray(2,2+n).toString(),id=body.subarray(2+n,4+n),payload=body.subarray(4+n);
     packets.push(payload);if(packets.length>10000)return socket.destroy();
     const lostAck=!dropped&&payload.length>=48&&payload[40]===2;
     if(lostAck){dropped=true;fs.writeFileSync(path.join(dir,'ack-dropped'),'yes');}
     else for(const q of peers){if(!q.subs.has(t))continue;const next=Buffer.alloc(2);next.writeUInt16BE(serial++%65535+1);const msg=Buffer.concat([str(t),next,payload]);send(q.socket,0x32,msg);if(serial%7===0)send(q.socket,0x3a,msg);}
     send(socket,0x40,id);discoverReply(socket,p,t,payload);fs.writeFileSync(path.join(dir,'opaque.bin'),Buffer.concat(packets));return;
   }
   if(kind===4)return;if(kind===12){send(socket,0xd0,Buffer.alloc(0));return;}if(kind===14)return socket.end();socket.destroy();
 }
 socket.on('data',chunk=>{
  pending=Buffer.concat([pending,chunk]);if(pending.length>8192)return socket.destroy();
  while(pending.length>=2){let i=1,n=0,m=1,b;do{if(i>=pending.length)return;if(i>4)return socket.destroy();b=pending[i++];n+=(b&127)*m;m*=128;}while(b&128);
  if(n>4096)return socket.destroy();if(pending.length<i+n)return;const type=pending[0],body=pending.subarray(i,i+n);pending=pending.subarray(i+n);handle(type,body);}
 });
});
server.listen(0,'127.0.0.1',()=>fs.writeFileSync(path.join(dir,'port'),String(server.address().port)));
