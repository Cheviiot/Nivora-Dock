import {Backend, init, credentialsCallback, displayControl} from '/vendor/iron-remote-desktop-rdp.js';

const $ = id => document.getElementById(id);
const desktop=$('desktop'), status=$('status'), message=$('message'), handle=$('handle'), tools=$('tools'), toggle=$('toggle');
let control, generation=0, connected=false, manual=false, retryTimer, resizeTimer;
let moduleReady;
const setStatus = (text, loading=true) => {
  message.textContent=text;
  status.hidden=false; handle.hidden=true;
  $('spinner').hidden=!loading; $('retry').hidden=loading;
};
function closeTools(){tools.hidden=true;toggle.setAttribute('aria-expanded','false')}
function stop(){
  generation++; connected=false; clearTimeout(retryTimer); clearTimeout(resizeTimer);
  try{control?.shutdown()}catch{} control=undefined; desktop.replaceChildren(); closeTools();
}
function retryLater(id, attempt){
  if(id!==generation || manual)return;
  if(attempt>=8){setStatus('Не удалось подключиться. Попробуйте снова.',false);return}
  setStatus('Ожидаем запуска Ubuntu…');
  retryTimer=setTimeout(()=>connect(attempt+1),Math.min(12000,2000+attempt*1500));
}
async function connect(attempt=0){
  manual=false; stop(); const id=generation;
  setStatus(attempt?'Ожидаем запуска Ubuntu…':'Подключаем рабочий стол…');
  try{
    moduleReady ||= (async()=>{
      await init('warn');
      await import('/vendor/iron-remote-desktop.js');
      await customElements.whenDefined('iron-remote-desktop');
    })();
    await moduleReady;
    if(id!==generation)return;
    const el=document.createElement('iron-remote-desktop');
    el.setAttribute('scale','fit');el.setAttribute('flexcenter','true');el.module=Backend;
    const ready=new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(new Error('client timeout')),15000);
      el.addEventListener('ready',e=>{clearTimeout(timer);resolve(e.detail.irgUserInteraction)},{once:true});
    });
    desktop.append(el);
    control=await ready;
    if(id!==generation)return;
    control.setEnableClipboard(false);control.setEnableAutoClipboard(false);
    const response=await fetch('/api/session',{method:'POST',headers:{'Content-Type':'application/json','X-Desktop-Request':'1'},body:'{}',cache:'no-store',credentials:'same-origin'});
    if(!response.ok)throw new Error('session unavailable');
    const session=await response.json();
    if(id!==generation)return;
    const url=new URL('/jet/rdp',location.href);url.protocol=location.protocol==='https:'?'wss:':'ws:';
    const size=()=>({width:Math.max(640,Math.min(3840,Math.round(desktop.clientWidth/2)*2)),height:Math.max(480,Math.min(2160,Math.round(desktop.clientHeight/2)*2))});
    const config=control.configBuilder().withDestination(session.destination).withProxyAddress(url.href).withAuthToken(session.token)
      .withDesktopSize(size()).withExtension(displayControl(true)).withExtension(credentialsCallback(()=>({username:session.username,password:session.password}))).build();
    const info=await control.connect(config);
    if(id!==generation)return;
    control.setVisibility(true);connected=true;status.hidden=true;handle.hidden=false;
    el.focus();
    info.run().then(()=>{if(id===generation){connected=false;retryLater(id,0)}}).catch(()=>retryLater(id,0));
  }catch{if(id===generation){connected=false;retryLater(id,attempt)}}
}
toggle.onclick=()=>{tools.hidden=!tools.hidden;toggle.setAttribute('aria-expanded',String(!tools.hidden))};
desktop.addEventListener('pointerdown',closeTools);
$('full').onclick=async()=>{try{if(document.fullscreenElement)await document.exitFullscreen();else await document.documentElement.requestFullscreen()}catch{}closeTools()};
$('fit').onclick=()=>{if(connected)control.resize(Math.max(640,Math.min(3840,desktop.clientWidth)),Math.max(480,Math.min(2160,desktop.clientHeight)));closeTools()};
$('super').onclick=()=>{if(connected)control.metaKey();closeTools()};
$('reconnect').onclick=()=>connect();
$('disconnect').onclick=()=>{manual=true;stop();setStatus('Сеанс отключён. Приложения продолжают работать.',false)};
$('retry').onclick=()=>connect();
window.addEventListener('resize',()=>{clearTimeout(resizeTimer);resizeTimer=setTimeout(()=>{if(connected)try{control.resize(Math.max(640,Math.min(3840,desktop.clientWidth)),Math.max(480,Math.min(2160,desktop.clientHeight)))}catch{}},250)});
window.addEventListener('pagehide',()=>stop());
connect();
