// Relay server. HP kirim frame H.264, Windows nonton.
// URL: ws://HOST:PORT/ws/<room>?role=send  atau  ?role=view
// Paket biner: byte 0 = tipe (0 config, 1 keyframe, 2 delta), sisanya H.264 Annex-B.
const http = require('http');
const { WebSocketServer } = require('ws');

const PORT = process.env.PORT || 8080;
const MAX_BUFFER = 2 * 1024 * 1024; // viewer lambat: buang delta frame
const rooms = new Map(); // room -> { sender, viewers:Set, config }

function getRoom(name) {
  if (!rooms.has(name)) rooms.set(name, { sender: null, viewers: new Set(), config: null });
  return rooms.get(name);
}
function cleanup(name) {
  const r = rooms.get(name);
  if (r && !r.sender && r.viewers.size === 0) rooms.delete(name);
}
function askKey(room) {
  if (room.sender && room.sender.readyState === 1) room.sender.send('key');
}

const server = http.createServer((req, res) => {
  res.writeHead(200, { 'content-type': 'text/plain' });
  res.end('screenstream relay ok\n');
});
const wss = new WebSocketServer({ server, maxPayload: 8 * 1024 * 1024 });

wss.on('connection', (ws, req) => {
  const url = new URL(req.url, 'http://x');
  const m = url.pathname.match(/^\/ws\/([A-Za-z0-9_-]{1,32})$/);
  const role = url.searchParams.get('role');
  if (!m || (role !== 'send' && role !== 'view')) return ws.close(1008, 'bad url');

  const name = m[1];
  const room = getRoom(name);
  ws.isAlive = true;
  ws.on('pong', () => (ws.isAlive = true));

  if (role === 'send') {
    if (room.sender && room.sender !== ws) room.sender.close(4000, 'replaced');
    room.sender = ws;
    room.config = null;
    for (const v of room.viewers) v.send('online');
    ws.on('message', (data, isBinary) => {
      if (!isBinary || data.length < 2) return;
      const type = data[0];
      if (type === 0) room.config = data;
      for (const v of room.viewers) {
        if (v.readyState !== 1) continue;
        if (v.bufferedAmount > MAX_BUFFER) {
          v.needKey = true;
          continue;
        }
        if (v.needKey && type === 2) continue;
        if (type === 1) v.needKey = false;
        v.send(data, { binary: true });
      }
      for (const v of room.viewers) if (v.needKey) askKey(room);
    });
    ws.on('close', () => {
      if (room.sender === ws) {
        room.sender = null;
        room.config = null;
        for (const v of room.viewers) if (v.readyState === 1) v.send('offline');
      }
      cleanup(name);
    });
  } else {
    room.viewers.add(ws);
    ws.send(room.sender ? 'online' : 'offline');
    if (room.config) ws.send(room.config, { binary: true });
    askKey(room);
    ws.on('close', () => {
      room.viewers.delete(ws);
      cleanup(name);
    });
  }
  ws.on('error', () => {});
});

setInterval(() => {
  for (const ws of wss.clients) {
    if (!ws.isAlive) {
      ws.terminate();
      continue;
    }
    ws.isAlive = false;
    ws.ping();
  }
}, 20000);

server.listen(PORT, () => console.log('relay listen on', PORT));
