// All audio stays inside a muted, offline browser with a fresh profile.
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const {pathToFileURL}=require('node:url');
const path=require('node:path');

const home=path.resolve(__dirname,'..');
const file=pathToFileURL(path.join(home,'index.html')).href;
(async()=>{
const browser=await chromium.launch({executablePath:'/usr/bin/google-chrome',chromiumSandbox:true,headless:true,args:['--mute-audio','--disable-background-networking','--disable-extensions']});
try {
const p=await browser.newPage({offline:true,viewport:{width:1440,height:1000}});
const errors=[];
p.on('pageerror',err=>errors.push(err.message));
p.on('request',req=>{if(req.url()!==file&&!req.url().startsWith('data:'))errors.push(req.url().slice(0,100));});
await p.goto(file);
await p.evaluate(()=>document.fonts.ready);
assert.ok(await p.evaluate(()=>[...document.fonts].some(f=>f.family==='Inter' && f.status==='loaded')));
assert.match(await p.locator('#inter-license').textContent(),/SIL OPEN FONT LICENSE/i);
assert.deepEqual(await p.evaluate(()=>{
 const style=getComputedStyle(document.documentElement);
 const value=k=>style.getPropertyValue('--'+k).trim();
 return [
   ['body','fontSize','type-body-size'],
   ['h1','fontSize','type-display-size'],
   ['.primary','fontWeight','font-weight-strong'],
   ['.box','borderTopLeftRadius','radius-control'],
 ].filter(([selector,key,role])=>getComputedStyle(document.querySelector(selector))[key]!==value(role));
}),[]);
const snap=async name=>p.screenshot({path:path.join(home,'logs/ui/'+name+'.png')});
await snap('desktop');
if(errors.length)throw Error(errors.join(','));
const get=expression=>p.evaluate(expression);
const click=s=>p.locator(s).first().click({timeout:4000});
const match=async(s,pat)=>assert.match(await p.locator(s).innerText(),pat);
const idle=async()=>assert.equal(await get('active===null'),true);
const playing=async()=>p.waitForFunction(()=>active&&ctx.state==='running',null,{timeout:3500});
const choose=(s,x)=>p.selectOption(s,{label:x});
await idle();assert.equal(await get('typeof ctx'),'undefined');
assert.equal(await p.locator('#list .row').count(),59);
assert.equal(await p.locator('#featured').getByRole('button',{name:/^Play .+ · [0-9.]+ s$/}).count(),8);
assert.equal(await get('document.images[0].naturalWidth>0'),true);

assert.equal(await get("current"),"family/startup");
await p.emulateMedia({reducedMotion:'reduce'});assert.equal(await get('quiet()'),true);
assert.equal(await get("token('motion-duration-selection')"),'0ms');
await p.emulateMedia({reducedMotion:'no-preference'});
const first=p.locator('#featured .take').first();
await first.focus();await p.keyboard.press('Enter');await playing();
assert.equal(await get('active.source.buffer.length'),3820*48);
assert.equal(await p.getByRole('button',{name:'Stop Startup Session · 3.82 s',exact:true}).count(),1);
await p.keyboard.press('Escape');await idle();
await p.reload();
for(const width of [320,390,768,1024,1440]){
 await p.setViewportSize({width,height:width<450?844:980});
 assert.equal(await get("getComputedStyle(document.querySelector('h1')).letterSpacing"),'normal');
 for(const view of ['round','library','voices','compare','context']){
  await click('[data-show='+view+']');
  assert.equal(await get('document.documentElement.scrollWidth<=innerWidth'),true,'overflow '+width+' '+view);
  if(width===390||width===1440)await snap(view+width);
  if(width===390&&view==='round'){

    await p.locator('#featured').scrollIntoViewIfNeeded();await snap('overview390');await p.evaluate(()=>scrollTo(0,0));
  }
  if(width===320&&view==='library'){
    await click('#settings');await choose('#mode','Reduced');await click('#close');
    await p.evaluate(()=>scrollTo(0,900));await snap('scroll320');await match('#compactMode',/Reduced/);
    await click('#settings');await choose('#mode','Full');await click('#close');await p.evaluate(()=>scrollTo(0,0));
  }
 }
}
console.log('Responsive layout, no autoplay, five views, mark loaded');
await click('[data-show=library]');await match('#status',/Preview mode/);await click('#play');await playing();
await p.waitForTimeout(375);await snap('playing');
await p.keyboard.press('Escape');await idle();
await click('#mono');await click('#play');await playing();
assert.equal(await get('active.source.buffer.numberOfChannels'),1);
await click('#stop');await click('#mono');await click('#chart');await snap('spectrum');await click('#chart');
await click('#defaults');assert.equal(await p.locator('#list .row').count(),14);await click('#defaults');
await choose('#group','Interaction');assert.equal(await p.locator('#list .row').count(),9);

await choose('#group','All groups');await p.fill('#search','sync.');assert.equal(await p.locator('#list .row').count(),2);await click('[data-show=round]');await click('#showAll');
assert.equal(await p.locator('#list .row').count(),59);
await click('[data-show=voices]');await click('[data-key="part/Viola"]');await playing();
assert.equal(await get("current"),'part/Viola');await click('#stop');
await click('[data-show=compare]');
assert.equal(await get("takes.join(',')"),'family/startup,ref/01');
assert.equal(await get("Object.keys(compareSets).filter(k=>k.startsWith('Studies ·')).length"),58);
assert.equal(await get("Object.values(compareSets).every(xs=>new Set(xs).size>=2&&xs.every(x=>sounds[x]))"),true);
await choose('#collection','Interruption and return');
assert.equal(await get("takes.join(',')"),'family/error,family/recovered');
await choose('#collection','Studies · Message');await click('#blind');await click('[data-take="1"]');await playing();
await match('#title',/Take B/);assert.equal(await get('$("archive").hidden'),true);
await click('[data-show=compare]');await match('#title',/Take B/);
await click('[data-show=round]');await match('#reveal',/^$/);
await click('[data-show=compare]');await click('#blind');await click('#blind');await match('#reveal',/A · .+B ·/);
await click('[data-show=context]');
await p.evaluate(()=>{
 const original=ctx.decodeAudioData.bind(ctx);
 ctx.decodeAudioData=async b=>{await new Promise(r=>setTimeout(r,220));return original(b);};
 simulate('battery.critical');simulate('device.connected');
});
await match('#scene',/Higher priority/);await playing();await click('#stop');
await p.evaluate(()=>{simulate('device.connected');$('focus').click();});
await p.waitForTimeout(330);await idle();assert.equal(await get('pending===null'),true);
await click('#focus');await p.evaluate(()=>delete ctx.decodeAudioData);
await click('#begin');await idle();await match('#scene',/Awaiting/);
await click('[data-result="file.done"]');await idle();await match('#scene',/Optional sound off/);
await click('#begin');await click('[data-result="file.failed"]');await playing();await match('#scene',/A file operation failed or completed only partly/);
await click('#stop');await click('#focus');await click('[data-sim=message]');await idle();await match('#scene',/Suppressed by Focus/);
await click('#focus');await click('[data-sim=message]');await playing();await click('[data-sim=message]');await match('#scene',/Repeat suppressed/);
await click('[data-sim=urgent]');await playing();await click('[data-sim=timer]');await match('#scene',/Higher priority/);
await click('#settings');await snap('settings');await choose('#mode','Silent');await click('#close');await click('[data-sim=timer]');await idle();await match('#status',/Silent/);
await click('#settings');await choose('#mode','Reduced');await click('#motion');await click('#close');
await click('[data-show=library]');await click('#list .round');await idle();await match('#status',/Reduced/);
await click('#list [data-key="family/timer"]');await playing();assert.equal(await get('active.gain.gain.value<.13'),true);
await p.waitForTimeout(274);assert(await get('progress>0'));
await click('#stop');await click('#settings');await choose('#mode','Full');await click('#close');
await p.evaluate(()=>{window.scrollTo(0,0);$('play').focus();});await p.keyboard.press('Enter');await playing();await p.keyboard.press('Escape');await idle();
console.log('Playback, keyboard, chart, mono, solos, blind reveal, dark, focus, reduced, silent, file gates, priority and debounce OK');
await p.reload();
await click('[data-show=context]');
await click('[data-sim=urgent]');await playing();
await click('#begin');
assert.equal(await get("active?.e.id"),'urgent');
await click('[data-sim="battery.critical"]');
await match('#scene',/Equal priority/);
assert.equal(await get("active?.e.id"),'urgent');
await click('[data-result="file.failed"]');await match('#scene',/Higher priority/);
await click('#stop');
for (const w of [1440,390,320]){
 await p.setViewportSize({width:w,height:w===1440?1000:844});
 await p.locator('#alerts').scrollIntoViewIfNeeded();
 assert.equal(await get('document.documentElement.scrollWidth<=innerWidth'),true);
 assert.ok(await get("$('alerts').nextElementSibling.getBoundingClientRect().top>$('alerts').getBoundingClientRect().bottom"));
 assert.ok(await p.isVisible('#urgentAlert')&&await p.isVisible('#powerAlert'));
 await snap('warnings'+w);
}
await click('#dismissAlerts');assert.equal(await p.isVisible('#alerts'),false);
assert.equal(await get('document.activeElement.id'),'sceneTitle');
await p.setViewportSize({width:1440,height:1000});
// Hold the decoder, touch zero and restore the gain before the PCM is available.
for (const slider of ['master','Notifications']){
 const cancelled=await p.evaluate(async id=>{
  let release;
  const saved=ctx.decodeAudioData.bind(ctx);
  const held=new Promise(resolve=>{ctx.decodeAudioData=b=>{
   resolve();return new Promise(done=>{release=()=>done(saved(b));});
  };});
  const request=preview('family/timer');await held;
  const original=$(id).value;
  for(const v of [0,original]){$(id).value=v;$(id).dispatchEvent(new Event('input'));}
  release();await request;delete ctx.decodeAudioData;
  return !pending&&!active;
 },slider);
 assert.equal(cancelled,true,slider+' restored a cancelled sound');
}
await p.reload();await click('[data-show=context]');
// Drive only the simulation clock, retaining real decoding and audio scheduling.
await p.evaluate(()=>{window.simTime=1000;performance.now=()=>window.simTime;});
const at=async(ms,id)=>{
 await p.evaluate(t=>{window.simTime=1000+t;},ms);await click('[data-sim="'+id+'"]');
};
await at(0,'message');await playing();await click('#stop');
await at(9999,'message');await match('#scene',/Repeat suppressed/);await idle();
await at(10000,'message');await playing();await click('#stop');
await at(11000,'notice');await playing();await click('#stop');
await at(29999,'important');await match('#scene',/Notification limit/);await idle();
await at(29999,'timer');await playing();await click('#stop');
await at(30000,'important');await playing();await click('#stop');
await at(30001,'device.connected');await playing();
await at(30002,'device.disconnected');await playing();
assert.equal(await get("active?.e.id"),'device.disconnected');
await click('#stop');await click('#settings');await choose('#mode','Silent');await click('#close');
await at(30003,'urgent');await match('#scene',/Silent/);await idle();assert.ok(await p.isVisible('#urgentAlert'));
await click('#dismissAlerts');await match('#status',/^Simulated warnings dismissed$/);
await at(30004,'urgent');await idle();
await click('#settings');await choose('#mode','Full');await click('#close');await idle();
await at(35000,'timer');await playing();
const timerStatus=await get("$('status').textContent");
await click('#dismissAlerts');assert.equal(await get("active?.e.id"),'timer');
assert.equal(await get("$('status').textContent"),timerStatus);
await at(35001,'urgent');await playing();await click('#dismissAlerts');await idle();
await p.reload();
console.log('Mute during decode, critical warnings, copy priority, 10 s and 30 s limits, timer exception, reversal and silent visual status OK');
const embedded=await p.evaluate(async()=>{
 const off=new OfflineAudioContext(2,1,48000);
 for(const [k,s] of Object.entries(sounds)){
    const b=await off.decodeAudioData(Uint8Array.from(atob(s.pcm),x=>x.charCodeAt(0)).buffer);
    if(b.length!==48*s.ms||b.numberOfChannels!==2||b.sampleRate!==48000)throw Error(k);
 }
 return Object.keys(sounds).length;
});
console.log('Offline decode',embedded);

assert.equal(embedded,154);
for(const e of await get('events')){
 const actual=await p.evaluate(k=>sounds[k].pcm,'family/'+e.id);
 assert.equal(Buffer.compare(Buffer.from(actual,'base64'),require('node:fs').readFileSync(path.join(home,e.master))),0,e.id);
}
await click('[data-show=context]');await click('#extras');await click('#speech');await click('[data-sim="access.anchor"]');await idle();await match('#scene',/Assistive speech/);
await click('#speech');await click('[data-sim="access.anchor"]');await playing();await click('#stop');
await click('#install');await playing();assert.equal(await get('active.e.id'),'install.ready');
await click('[data-install="install.failed"]');await playing();assert.equal(await get('active.e.id'),'install.failed');
await click('#stop');await click('#install');await click('[data-install="install.done"]');await playing();
assert.equal(await get('active.e.id'),'install.done');
assert.deepEqual(errors,[]);
console.log('PASS',browser.version(),'all 59 exact masters, new controls, assistance, installer decisions, no external requests');
} finally {await browser.close();}
})().catch(err=>{console.error(err);process.exitCode=1;});
