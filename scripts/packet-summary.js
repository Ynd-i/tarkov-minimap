'use strict';

const { isUtf8 } = require('node:buffer');

const pathWords = new Set([
  'api', 'v1', 'v2', 'v3', 'client', 'game', 'items', 'list', 'status', 'health', 'ping',
  'settings', 'version', 'config', 'start', 'stop', 'update', 'events', 'time', 'test',
]);

function safePath(path) {
  if (!path || !path.startsWith('/') || path.startsWith('//')) return '';
  const route = path.split(/[?#]/, 1)[0];
  if (route === '/') return ' /';
  const parts = route.slice(1).split('/', 7);
  return ' /' + parts.slice(0, 6).map(p => pathWords.has(p) ? p : '*').join('/') + (parts.length > 6 ? '/...' : '');
}

function jsonPreview(hex) {
  if (!hex || hex.length > 8192 || hex.length % 2 || !/^[a-f\d]+$/i.test(hex)) return;
  const bytes = Buffer.from(hex, 'hex');
  if (!isUtf8(bytes)) return;
  let data;
  try { data = JSON.parse(bytes.toString('utf8')); } catch { return; }
  if (!data || typeof data !== 'object' || Array.isArray(data)) return;
  const preview = {};
  for (const key of ['ok', 'success']) {
    if (typeof data[key] === 'boolean') preview[key] = data[key];
  }
  for (const key of ['count', 'errorCode']) {
    if (Number.isInteger(data[key]) && data[key] >= 0 && data[key] <= 9999) preview[key] = data[key];
  }
  if (['ok', 'ready', 'busy', 'pending', 'error', 'failed', 'success'].includes(data.status)) preview.status = data.status;
  if (['ping', 'list', 'get', 'start', 'stop', 'update'].includes(data.action)) preview.action = data.action;
  return Object.keys(preview).length ? ' ' + JSON.stringify(preview) : ' [body omitted]';
}

function packetSummary(fields) {
  const layers = (fields['frame.protocols'] || '').split(':');
  if (layers.includes('quic')) {
    const v1 = ['1', '0x00000001'].includes(fields['quic.version']);
    const type = fields['quic.long.packet_type'];
    if (v1 && ['1', '2', '0x01', '0x02'].includes(type)) return { kind: 'ENCRYPTED', detail: 'QUIC' };
    return { kind: 'UNKNOWN', detail: 'QUIC' };
  }
  for (const protocol of ['tls', 'dtls']) {
    const type = fields[protocol + '.record.opaque_type'] || fields[protocol + '.record.content_type'];
    const detail = protocol.toUpperCase();
    if (/^23(?:,23)*$/.test(type)) return { kind: 'ENCRYPTED', detail };
    if (/^22(?:,22)*$/.test(type)) return { kind: 'HANDSHAKE', detail };
    if (type || layers.includes(protocol)) return { kind: 'UNKNOWN', detail };
  }

  const unknown = { kind: 'UNKNOWN', detail: 'Unrecognized payload' };
  if (layers.at(-2) === 'udp' && layers.at(-1) === 'data') {
    const preview = jsonPreview(fields['data.data']);
    return preview ? { kind: 'PLAINTEXT', detail: 'JSON' + preview } : unknown;
  }
  const tcp = layers.indexOf('tcp');
  if (tcp >= 0 && (layers[tcp + 1] === 'websocket' || (layers[tcp + 1] === 'http' && layers[tcp + 2] === 'websocket'))) {
    const preview = jsonPreview(fields['websocket.payload']);
    return preview ? { kind: 'PLAINTEXT', detail: 'WebSocket JSON' + preview } : unknown;
  }
  if (tcp < 0 || layers[tcp + 1] !== 'http') return unknown;
  const method = fields['http.request.method'];
  const code = fields['http.response.code'];
  const replyTo = fields['http.request_in'];
  let detail;
  if (!code && /^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$/.test(method)) {
    detail = 'HTTP ' + method + safePath(fields['http.request.uri']);
  } else if (!method && /^[1-5]\d\d$/.test(code)) {
    detail = 'HTTP ' + code;
    if (/^[1-9]\d{0,9}$/.test(replyTo)) detail += ' reply to #' + replyTo;
  } else return unknown;
  if (fields['http.file_data']) {
    const json = /^application\/json\s*(?:;|$)/i.test(fields['http.content_type']);
    detail += (json && jsonPreview(fields['http.file_data'])) || ' [body omitted]';
  }
  return { kind: 'PLAINTEXT', detail };
}

module.exports = { packetSummary };
