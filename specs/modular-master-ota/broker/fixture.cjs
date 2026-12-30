 // Test-only MQTT 3.1.1 broker. Loopback, mutual TLS, fixed per-certificate ACL.
 // Implements CONNECT, SUBSCRIBE, QoS1 PUBLISH/PUBACK, PING and DISCONNECT.
 const tls = require('node:tls');
 const fs = require('node:fs');
 const path = require('node:path');
 const dir = process.env.CRAB_MQTT_TEST_DIR;
 const read = name => fs.readFileSync(path.join(dir, name));
 const base = 'crablogic/v1/device/test-board/update/';
 const discovery = 'crablogic/v1/discovery/test-scope/';
 const acl = {
   device: { read: ['cmd', 'data'], write: ['ack', 'status'] },
   publisher: { read: ['ack', 'status'], write: ['cmd', 'data'] },
   device2: { read: [], write: [] },
   unknown: { read: [], write: [] }
 };
 const peers = new Set();
 let packetId = 1, dropped = false;
 function str(s) { const b = Buffer.from(s); const n = Buffer.alloc(2); n.writeUInt16BE(b.length); return Buffer.concat([n,b]); }
 function send(s, type, body) {
   const n = []; let len = body.length;
   do { let b = len % 128; len = Math.floor(len / 128); if (len) b |= 128; n.push(b); } while (len);
   s.write(Buffer.concat([Buffer.from([type,...n]),body]));
 }
 function allowed(p, op, topic) {
   if (topic.startsWith(base)) return acl[p.role]?.[op].includes(topic.slice(base.length));
   if (p.role === 'publisher') return (op === 'read' && topic === discovery+'response/+') ||
     (op === 'write' && topic === discovery+'request');
   const board = {device:'test-board',device2:'board-two',unknown:'unknown-board'}[p.role];
   return !!board && ((op === 'read' && topic === discovery+'request') ||
     (op === 'write' && topic === discovery+'response/'+board));
 }
 const server = tls.createServer({key:read('server.key'), cert:read('server.crt'),
   ca:read('ca.crt'), requestCert:true, rejectUnauthorized:true}, socket => {
   const role = socket.getPeerCertificate().subject?.CN;
   if (!Object.hasOwn(acl, role)) { socket.destroy(); return; }
   const p = {socket, role, subs:new Set(), connected:false};
   peers.add(p);
   let pending = Buffer.alloc(0);
   socket.on('error', () => {});
   socket.on('close', () => peers.delete(p));
   function handle(type, body) {
     const kind = type >> 4;
     if (kind === 1 && !p.connected) {
       if (body.length < 10 || body.subarray(0,6).toString('hex') !== '00044d515454' || body[6] !== 4) return socket.destroy();
       p.connected = true; if (dropped && role === "publisher") fs.writeFileSync(path.join(dir,"reconnected"),"yes"); send(socket, 0x20, Buffer.from([0,0])); return;
     }
     if (!p.connected) return socket.destroy();
     if (kind === 8) {
       if (body.length < 5) return socket.destroy();
       const id = body.subarray(0,2), grants = []; let pos = 2;
       while (pos + 3 <= body.length) {
         const n = body.readUInt16BE(pos); pos += 2;
         if (pos+n+1 > body.length) return socket.destroy();
         const topic = body.subarray(pos,pos+n).toString(); pos += n;
         const qos = body[pos++];
         if (qos !== 1 || !allowed(p,'read',topic)) grants.push(0x80);
         else { p.subs.add(topic); grants.push(1); }
       }
       send(socket,0x90,Buffer.concat([id,Buffer.from(grants)])); return;
     }
     if (kind === 3) {
       if ((type & 7) !== 2) { fs.writeFileSync(path.join(dir,"retained-denied"),"yes"); return socket.destroy(); }
       if (body.length < 4) return socket.destroy();
       const n = body.readUInt16BE(0);
       if (n+4 > body.length) return socket.destroy();
       const topic = body.subarray(2,2+n).toString();
       if (!allowed(p,'write',topic)) { fs.writeFileSync(path.join(dir,"acl-denied"),"yes"); return socket.destroy(); }
       const id = body.subarray(2+n,4+n), payload = body.subarray(4+n);
       for (const other of peers) {
         const wildcard = other.subs.has(discovery+'response/+') &&
           topic.startsWith(discovery+'response/') &&
           /^[a-zA-Z0-9_-]+$/.test(topic.slice((discovery+'response/').length));
         if (!other.subs.has(topic) && !wildcard) continue;
         const next = Buffer.alloc(2); next.writeUInt16BE(packetId++ % 65535 + 1);
         send(other.socket,0x32,Buffer.concat([str(topic),next,payload]));
       }
       if (!dropped && topic === base+'data') { dropped = true; socket.destroy(); return; }
       send(socket,0x40,id);
       return;
     }
     if (kind === 4) return;
     if (kind === 12) { send(socket,0xd0,Buffer.alloc(0)); return; }
     if (kind === 14) { socket.end(); return; }
     socket.destroy();
   }
   socket.on('data', chunk => {
     pending = Buffer.concat([pending,chunk]);
     if (pending.length > 100000) return socket.destroy();
     while (pending.length >= 2) {
       let size=0, mult=1, i=1, b;
       do {
         if (i >= pending.length) return;
         if (i > 4) return socket.destroy();
         b=pending[i++]; size += (b & 127)*mult; mult *= 128;
       } while (b & 128);
       if (size > 90000) return socket.destroy();
       if (pending.length < i+size) return;
       const type=pending[0], body=pending.subarray(i,i+size);
       pending=pending.subarray(i+size);
       handle(type,body);
     }
   });
 });
 server.on('tlsClientError', () => {});
 server.listen(0,'127.0.0.1', () => {
   fs.writeFileSync(path.join(dir,'port'),String(server.address().port));
 });
