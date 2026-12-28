'use strict';

const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { fields, scenarios, controls } = require('./simulate');
const { STEP_MS } = require('./world');
const { run, layers, mapDir } = require('./run');

const files = new Map([
  ['/', ['index.html', 'text/html']],
  ['/viewer.js', ['viewer.js', 'text/javascript']],
  ['/style.css', ['style.css', 'text/css']],
]);
const config = {
  fields, controls, stepMs: STEP_MS,
  scenarios: scenarios.map(({ id, name, description, defaults }) => ({ id, name, description, defaults })),
  trackerCapacity: require('./stamina').SPT.capacity,
  maps: layers.map(({ id, map, layer, kind, revision, corners, segments }) =>
    ({ id, map, layer, kind, revision, corners, lines: segments.length })),
};

function createServer() {
  return http.createServer(async (req, res) => {
    const host = '127.0.0.1:' + req.socket.localPort;
    if (req.headers.host !== host || (req.headers.origin && req.headers.origin !== 'http://' + host)) {
      return res.writeHead(403).end();
    }
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('Content-Security-Policy', "default-src 'self'; img-src 'self' blob:; frame-ancestors 'none'");
    try {
      const { pathname } = new URL(req.url, 'http://' + host);
      if (req.method === 'GET' && config.maps.some(m => /^[a-z0-9-]+$/.test(m.map) && pathname === '/drawing/' + m.map)) {
        const svg = fs.readFileSync(path.join(mapDir, path.basename(pathname) + '.svg'));
        return res.writeHead(200, { 'Content-Type': 'text/plain; charset=utf-8', 'X-Content-Type-Options': 'nosniff' }).end(svg);
      }
      if (req.method === 'GET' && files.has(pathname)) {
        const [file, type] = files.get(pathname);
        const content = fs.readFileSync(path.join(__dirname, file));
        return res.writeHead(200, { 'Content-Type': type + '; charset=utf-8' }).end(content);
      }
      res.setHeader('Content-Type', 'application/json');
      if (req.method === 'GET' && pathname === '/config') return res.end(JSON.stringify(config));
      if (pathname !== '/run' || req.method !== 'POST') return res.writeHead(404).end();
      let body = '';
      for await (const chunk of req) {
        body += chunk;
        if (body.length > 32768) return res.writeHead(413).end('Run is too large');
      }
      res.end(JSON.stringify(run(JSON.parse(body))));
    } catch (e) {
      res.writeHead(400, { 'Content-Type': 'text/plain' }).end(e.message);
    }
  });
}

if (require.main === module) {
  const server = createServer();
  server.listen(0, '127.0.0.1', () => console.log('Open http://127.0.0.1:' + server.address().port + '/  (Ctrl+C to stop)'));
}

module.exports = { createServer };
