import {
  Backend, init, credentialsCallback, displayControl, audioPlayback, gfxH264, colorDepth,
} from '/vendor/iron-remote-desktop-rdp.js';

const $ = id => document.getElementById(id);
const desktop=$('desktop'), status=$('status'), message=$('message'), handle=$('handle'), tools=$('tools'), toggle=$('toggle');
const textInput=$('text-input');
let control, generation=0, connected=false, manual=false, retryTimer, resizeTimer;
let moduleReady, request, watchdog, framebuffer;
const audio=createAudioPlayer();

function size(){
  // Match the CSS viewport 1:1 so text stays readable on phones and in small
  // windows; only cap at the desktop size supported by the web client.
  const w=Math.max(1,desktop.clientWidth), h=Math.max(1,desktop.clientHeight);
  const scale=Math.min(1,3840/w,2160/h);
  return {width:Math.max(2,Math.round(w*scale/2)*2),height:Math.max(2,Math.round(h*scale/2)*2)};
}
function resize(){
  if(!connected)return;
  const {width,height}=size();
  const current=control;
  try{
    current.resize(width,height);
    // IronRDP writes the remote pixel size during resize. Fit after that DOM update.
    requestAnimationFrame(()=>{if(current===control&&connected)current.setScale('fit')});
  }catch{retryLater(generation,0)}
}
function createAudioPlayer(){
  let context=null, output=null, nextTime=0;
  function ensure(){
    if(context)return context;
    const AudioContextClass=window.AudioContext||window.webkitAudioContext;
    if(!AudioContextClass)return null;
    context=new AudioContextClass();
    output=context.createGain();
    output.gain.value=1;
    output.connect(context.destination);
    return context;
  }
  function resume(){
    if(context&&context.state==='suspended')context.resume().catch(()=>{});
  }
  window.addEventListener('pointerdown',resume,{capture:true,passive:true});
  window.addEventListener('keydown',resume,{capture:true});
  return {
    reset(){nextTime=0},
    handle(message){
      if(!message||typeof message!=='object')return;
      if(message.type==='close'){nextTime=0;return}
      if(message.type!=='wave')return;
      const ctx=ensure();if(!ctx)return;
      const {sampleRate,channels,data}=message;
      if(!sampleRate||!channels||!data||!data.byteLength)return;
      const frames=Math.floor(data.byteLength/2/channels);
      if(frames<=0)return;
      const buffer=ctx.createBuffer(channels,frames,sampleRate);
      const view=new DataView(data.buffer,data.byteOffset,data.byteLength);
      for(let channel=0;channel<channels;channel++){
        const samples=buffer.getChannelData(channel);
        for(let frame=0,offset=channel;frame<frames;frame++,offset+=channels){
          samples[frame]=view.getInt16(offset*2,true)/32768;
        }
      }
      const source=ctx.createBufferSource();
      source.buffer=buffer;
      source.connect(output);
      const now=ctx.currentTime;
      // Keep a small jitter buffer but never let a stalled tab build a long delay.
      if(nextTime<now+0.02||nextTime>now+0.7)nextTime=now+0.06;
      source.start(nextTime);
      nextTime+=buffer.duration;
    },
  };
}
function downloadProfile(){
  const lines=[
    'full address:s:'+location.hostname+':14389','username:s:desktop',
    'prompt for credentials:i:1','enablecredsspsupport:i:1','authentication level:i:2',
    'dynamic resolution:i:1','smart sizing:i:1','redirectclipboard:i:0',
    'redirectdrives:i:0','redirectprinters:i:0','redirectsmartcards:i:0',
    'audiomode:i:0',''
  ];
  const text='\ufeff'+lines.join('\r\n');
  const data=new DataView(new ArrayBuffer(text.length*2));
  for(let i=0;i<text.length;i++)data.setUint16(i*2,text.charCodeAt(i),true);
  const a=document.createElement('a');
  a.href=URL.createObjectURL(new Blob([data],{type:'application/x-rdp'}));
  a.download='Ubuntu.rdp';a.click();
  setTimeout(()=>URL.revokeObjectURL(a.href),10000);
  closeTools();
}
const setStatus = (text, loading=true) => {
  message.textContent=text;
  status.hidden=false; handle.hidden=true;
  $('spinner').hidden=!loading; $('retry').hidden=loading;
};
function closeTools(){tools.hidden=true;toggle.setAttribute('aria-expanded','false')}
function resetTextInput(){textInput.value='';textInput.dataset.sent=''}
function stop(){
  framebuffer?.disconnect();
  generation++; connected=false; clearTimeout(watchdog); request?.abort(); clearTimeout(retryTimer); clearTimeout(resizeTimer);
  try{control?.shutdown()}catch{} control=undefined; desktop.replaceChildren(); closeTools();
  audio.reset(); resetTextInput(); textInput.blur();
}
function retryLater(id, attempt){
  if(id!==generation || manual)return;
  stop();
  if(attempt>=8){setStatus('Не удалось подключиться. Попробуйте снова.',false);return}
  setStatus('Ожидаем запуска Ubuntu…');
  retryTimer=setTimeout(()=>connect(attempt+1),Math.min(12000,2000+attempt*1500));
}
async function connect(attempt=0){
  manual=false; stop(); const id=generation;
  setStatus(attempt?'Ожидаем запуска Ubuntu…':'Подключаем рабочий стол…');
  watchdog=setTimeout(()=>retryLater(id,attempt),45000);
  try{
    moduleReady ||= (async()=>{
      await init('warn');
      await import('/vendor/iron-remote-desktop.js');
      await customElements.whenDefined('iron-remote-desktop');
    })().catch(error=>{moduleReady=undefined;throw error});
    await moduleReady;
    if(id!==generation)return;
    const el=document.createElement('iron-remote-desktop');
    el.setAttribute('scale','fit');el.setAttribute('flexcenter','true');el.module=Backend;
    const ready=new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(new Error('client timeout')),15000);
      el.addEventListener('ready',e=>{clearTimeout(timer);resolve(e.detail.irgUserInteraction)},{once:true});
    });
    desktop.append(el);
    const current=await ready;
    if(id!==generation){current.shutdown();return}
    control=current;
    request=new AbortController();
    control.setEnableClipboard(false);control.setEnableAutoClipboard(false);
    const response=await fetch('/api/session',{signal:request.signal,method:'POST',headers:{'Content-Type':'application/json','X-Desktop-Request':'1'},body:'{}',cache:'no-store',credentials:'same-origin'});
    if(!response.ok)throw new Error('session unavailable');
    const session=await response.json();
    if(id!==generation)return;
    const url=new URL('/jet/rdp',location.href);url.protocol=location.protocol==='https:'?'wss:':'ws:';
    const config=control.configBuilder().withDestination(session.destination).withProxyAddress(url.href).withAuthToken(session.token)
      .withDesktopSize(size())
      .withExtension(displayControl(true))
      .withExtension(colorDepth(32))
      .withExtension(gfxH264(true))
      .withExtension(audioPlayback(message=>audio.handle(message)))
      .withExtension(credentialsCallback(()=>({username:session.username,password:session.password}))).build();
    const info=await control.connect(config);
    if(id!==generation)return;
    // The server acknowledges display changes asynchronously. Refit only
    // against the new framebuffer, even when it arrives after the resize event.
    const canvas=el.shadowRoot.querySelector('canvas');
    framebuffer=new MutationObserver(()=>{
      if(id===generation&&connected)current.setScale('fit');
    });
    framebuffer.observe(canvas,{attributes:true,attributeFilter:['width','height']});
    clearTimeout(watchdog);
    control.setVisibility(true);connected=true;status.hidden=true;handle.hidden=false;
    el.focus();
    info.run().then(()=>{if(id===generation){connected=false;retryLater(id,0)}}).catch(()=>retryLater(id,0));
  }catch{if(id===generation){connected=false;retryLater(id,attempt)}}
}

function sendTextDiff(previous, next){
  if(!connected||typeof control?.sendText!=='function'||typeof control?.sendKey!=='function'){
    return;
  }
  let prefix=0;
  const shared=Math.min(previous.length,next.length);
  while(prefix<shared&&previous.charCodeAt(prefix)===next.charCodeAt(prefix))prefix++;
  let oldEnd=previous.length, newEnd=next.length;
  while(oldEnd>prefix&&newEnd>prefix&&previous.charCodeAt(oldEnd-1)===next.charCodeAt(newEnd-1)){oldEnd--;newEnd--}
  for(let i=prefix;i<oldEnd;i++)control.sendKey('Backspace');
  const inserted=next.slice(prefix,newEnd);
  if(inserted)control.sendText(inserted);
}
let composing=false;
textInput.addEventListener('compositionstart',()=>{composing=true});
textInput.addEventListener('compositionend',()=>{
  composing=false;
  const previous=textInput.dataset.sent||'';
  sendTextDiff(previous,textInput.value);
  textInput.dataset.sent=textInput.value;
});
textInput.addEventListener('input',()=>{
  if(composing)return;
  if(!connected){resetTextInput();return}
  const previous=textInput.dataset.sent||'';
  sendTextDiff(previous,textInput.value);
  textInput.dataset.sent=textInput.value;
  if(textInput.value.length>200)resetTextInput();
});
textInput.addEventListener('blur',resetTextInput);
if(matchMedia('(pointer: coarse)').matches||navigator.maxTouchPoints>0){
  $('keyboard').hidden=false;
}

toggle.onclick=()=>{tools.hidden=!tools.hidden;toggle.setAttribute('aria-expanded',String(!tools.hidden))};
desktop.addEventListener('pointerdown',closeTools);
const fullButton=$('full');
function syncFullscreen(){
  const active=!!document.fullscreenElement;
  fullButton.classList.toggle('active',active);
  fullButton.title=active?'Выйти из полноэкранного режима':'На весь экран';
  fullButton.setAttribute('aria-label',fullButton.title);
}
document.addEventListener('fullscreenchange',syncFullscreen);
fullButton.onclick=async()=>{try{if(document.fullscreenElement)await document.exitFullscreen();else await document.documentElement.requestFullscreen()}catch{}closeTools()};
$('fit').onclick=()=>{resize();closeTools()};
$('rdp').onclick=downloadProfile;
$('super').onclick=()=>{if(connected)control.metaKey();closeTools()};
$('keyboard').onclick=()=>{
  if(!connected){closeTools();return}
  resetTextInput();
  textInput.focus({preventScroll:true});
  closeTools();
};
$('reconnect').onclick=()=>connect();
$('disconnect').onclick=()=>{manual=true;stop();setStatus('Сеанс отключён. Приложения продолжают работать.',false)};
$('retry').onclick=()=>connect();
new ResizeObserver(()=>{
  clearTimeout(resizeTimer);
  resizeTimer=setTimeout(resize,250);
}).observe(desktop);
window.addEventListener('pagehide',stop);
window.addEventListener('pageshow',e=>{if(e.persisted&&!manual)connect()});
window.addEventListener('online',()=>{if(!manual&&!connected)connect()});
window.addEventListener('keydown',e=>{
  if(e.key==='Escape'&&!tools.hidden){closeTools();toggle.focus()}
});
connect();
