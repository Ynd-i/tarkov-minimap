'use strict';
// This is the entry point of a temporary copy of the packaged Electron app.
// Package source remains unchanged. This supplies only fixtures and telemetry.
const {app,session,BrowserWindow,ipcMain}=require('electron');
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const root=process.cwd();
const opts=Object.fromEntries(process.argv.slice(1).map(a=>/^--([^=]+)=(.*)$/.exec(a)).filter(Boolean).map(m=>m.slice(1)));
const dir=opts['bench-dir'],pilot=opts['bench-mode']==='pilot';
assert.equal(process.platform,'win32');assert.equal(process.arch,'x64');
assert(path.dirname(dir)===path.join(root,'runs'));
assert.equal(opts['test-shot'],path.join(dir,'finish.png'));
const profile=path.join(dir,'data');
app.setPath('appData',dir);app.setPath('documents',dir);app.setPath('userData',profile);app.setPath('sessionData',profile);
const write=(k,b)=>fs.writeFileSync(path.join(dir,k),b);
const event=(name,s='')=>fs.appendFileSync(path.join(dir,'events.tsv'),[Date.now(),name,s].join('\t')+'\n');
const wait=t=>new Promise(r=>setTimeout(r,Math.max(0,Math.round(t))));
let blocked=0;
function fail(e){write('electron-error.txt',String(e.stack||e));app.exit(2);}
process.on('uncaughtException',fail);process.on('unhandledRejection',fail);
event('start','Electron x64 '+process.versions.electron);
app.whenReady().then(()=>{
  session.defaultSession.webRequest.onBeforeRequest((req,next)=>{
    const external=/^(https?|wss?|ftp):/i.test(req.url); if(external)blocked++;
    next({cancel:external});
  });
});
function attach() {
  const {view}=window.__mm;
  const stats=window.__counts={updates:0,turns:0,frames:0,zoom:0};
  for(const [method,key] of [['setLivePosition','updates'],['setLiveFacing','turns'],['applyTransform','frames'],['setSpan','zoom']]){
    const fn=view[method];
    view[method]=function(...args){stats[key]++;return fn.apply(this,args);};
  }
  return {dpr:devicePixelRatio,debug:window.__mmDebug(),svg:view.useSvg};
}
async function run(win) {
  const wc=win.webContents;
  const exec=js=>wc.executeJavaScript(js,true);
  const state=()=>exec('({debug:window.__mmDebug(),counts:window.__counts})');
  const validate=d=>{
    assert.equal(d.map.detectedKey,'customs');assert(d.bundle.svg&&d.raid.startT&&d.compact&&d.player);
    assert.deepEqual(d.errors,[]);assert.equal(d.items,56);assert.equal(d.exits.length,13);
    assert.deepEqual(d.size,[340,372]);
  };
  const capture=async name=>{
    const img=await wc.capturePage();
    assert.deepEqual(img.getSize(),{width:340,height:372});write(name+'.png',img.toPNG());
  };
  win.setPosition(require('electron').screen.getPrimaryDisplay().bounds.width-364,24);
  win.setFocusable(false);win.setSkipTaskbar(true);win.setIgnoreMouseEvents(true);
  win.setAlwaysOnTop(true,'screen-saver');win.showInactive();
  await wait(900);
  const init=await exec('('+attach.toString()+')()');
  assert.equal(init.dpr,1);assert(init.svg);validate(init.debug);
  assert(await exec('typeof window.__releaseBenchmark==="function"'));
  const info=await app.getGPUInfo('basic');
  const features=app.getGPUFeatureStatus();
  const metrics=()=>app.getAppMetrics().map(({pid,type,name})=>({pid,type,name}));
  write('engine.json',JSON.stringify({info,features,arch:process.arch,versions:process.versions,processes:metrics()},null,2));
  event('adapter','width=340 height=372 markers=56 exits=13 gpu='+features.gpu_compositing+' raster='+features.rasterization);
  await capture('static');await wait(pilot?2000:4500);
  assert(win.isVisible()&&!win.isMinimized());event('static-begin','visible=true');
  await wait(pilot?6000:14000);
  event('static-end','visible='+win.isVisible());
  const poses=fs.readFileSync(path.join(root,'poses.tsv'),'utf8').trim().split(/\r?\n/).map(line=>line.split('\t').map(Number));
  assert.equal(poses.length,201);
  async function motion(name) {
    await exec('Object.assign(window.__counts,{updates:0,turns:0,frames:0,zoom:0});true');
    const steps=pilot?200:400;
    let worst=0,late=0;
    event(name+'-begin');
    const start=performance.now();
    for(let i=1;i<=steps;i++){
      const target=start+i*50;
      await wait(target-performance.now());
      const lag=performance.now()-target;
      worst=Math.max(worst,lag);if(lag>50)late++;
      const [x,z,a]=poses[1+(i-1)%200];
      wc.send('mm:event',{type:'yaw',q:[0,Math.sin(a/2),0,Math.cos(a/2)]});
      wc.send('mm:event',{type:'pos',x,z,r:6});
    }
    await wait(130);
    const {debug,counts}=await state();
    event(name+'-end','updates='+counts.updates+' frames='+counts.frames+' zoom='+counts.zoom+' worstMs='+Math.round(worst)+' late='+late+' x='+debug.player.x.toFixed(4)+' z='+debug.player.z.toFixed(4));
    write(name+'-state.json',JSON.stringify({counts,debug,processes:metrics()},null,2));
    validate(debug);
    assert.equal(counts.updates,steps);assert.equal(counts.turns,steps);
    assert(Math.abs(debug.player.x-poses[200][0])<0.0001 && Math.abs(debug.player.z-poses[200][1])<0.0001);
    assert(win.isVisible()&&!win.isMinimized());
    await capture(name);
  }
  await motion('pan');
  await wait(500);
  await exec('(async()=>{const {S,onEvent}=window.__mm;await onEvent({type:"player",player:'+JSON.stringify(init.debug.player)+',trail:[]});await onEvent({type:"settings",settings:{...S.settings,indoorZoom:true,outdoorZoom:true}});return true;})()');
  await wait(1200);
  await motion('move');
  assert.equal(blocked,0);
  win.hide();
  await wait(pilot?2500:6000);
  assert(!win.isVisible());
  event('tray-begin','visible=false renderer=retained');
  await wait(pilot?6000:16000);
  event('tray-end','visible='+win.isVisible());
  write('end.json',JSON.stringify({blocked,processes:metrics(),visible:win.isVisible()},null,2));
  assert.equal(blocked,0);
  event('done','ok');
  await exec('window.__releaseBenchmark();true');
}
ipcMain.once('mm:test-ready',evt=>run(BrowserWindow.fromWebContents(evt.sender)).catch(fail));
require('./main.js');
