'use strict';
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('mm', {
  init: () => ipcRenderer.invoke('mm:init'),
  getMap: (key) => ipcRenderer.invoke('mm:map', key),
  getQuests: () => ipcRenderer.invoke('mm:quests'),
  getQuestIndex: () => ipcRenderer.invoke('mm:quest-index'),
  set: (key, value) => ipcRenderer.invoke('mm:set', key, value),
  selectMap: (key) => ipcRenderer.invoke('mm:select-map', key),
  questActive: (id, on) => ipcRenderer.invoke('mm:quest-active', id, on),
  objectiveDone: (id, done) => ipcRenderer.invoke('mm:objective-done', id, done),
  saveZoom: (key, ppm) => ipcRenderer.invoke('mm:zoom', key, ppm),
  windowAction: (action) => ipcRenderer.invoke('mm:window', action),
  chooseDir: (kind) => ipcRenderer.invoke('mm:choose-dir', kind),
  refreshData: () => ipcRenderer.invoke('mm:refresh-data'),
  rescanLogs: () => ipcRenderer.invoke('mm:rescan-logs'),
  open: (url) => ipcRenderer.invoke('mm:open', url),
  getRaid: () => ipcRenderer.invoke('mm:raid'),
  exitNotMine: (id) => ipcRenderer.invoke('mm:exit-not-mine', id),
  exitSide: () => ipcRenderer.invoke('mm:exit-side'),
  packClear: () => ipcRenderer.invoke('mm:pack-clear'),
  exitNumber: (id, n) => ipcRenderer.invoke('mm:exit-number', id, n),
  party: (action, arg) => ipcRenderer.invoke('mm:party', action, arg),
  getPlan: () => ipcRenderer.invoke('mm:plan'),
  facingReset: () => ipcRenderer.invoke('mm:facing-reset'),
  onEvent: (cb) => { ipcRenderer.on('mm:event', (e, msg) => cb(msg)); },
  testReady: () => ipcRenderer.send('mm:test-ready'),
});
