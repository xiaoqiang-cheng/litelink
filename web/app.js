'use strict';
const $ = id => document.getElementById(id);
const show = (id, enabled) => { $(id).hidden = !enabled };
$('where').textContent = location.host;
let nodes = [], selected = 0, active, settings;
function status(text, live = false) {
  $('state').textContent = text;
  $('state').classList.toggle('live', live);
}
function closeTerminal(message='已断开') {
  if (active) {
    const old = active;
    active = null;
    old.observer.disconnect();
    old.socket.close();
    old.term.dispose();
  }
  $('screen').replaceChildren();
  status(message);
  for (const id of ['screen', 'stop', 'keys']) show(id, false);
  show('connect', true);
  $('pass').value = '';
}
function select(i) {
  if (active && !confirm('切换设备会关闭当前终端，继续吗？')) return;
  closeTerminal('未连接');
  selected = i;
  [...$('devices').children].forEach((btn,n) => btn.setAttribute('aria-pressed', String(n===i)));
  $('title').textContent = $('target').textContent = nodes[i];
  show('extra', i>0);
  $('pass').required = i>0;
  $('hint').textContent = i ? '请求将通过当前入口转发。目标设备会单独验证密码。' : '以入口设备上运行 LiteLink 的用户身份打开终端。';
}
function signedOut(message='') {
  if ($('settings').open) $('settings').close();
  closeTerminal();
  settings = null;
  nodes = [];
  $('devices').replaceChildren();
  show('login',true);
  for (const id of ['workspace','logout','open-settings','open-network']) show(id,false);
  $('error').textContent = message;
}
function renderDevices(data) {
  if (settings && settings.instance===data.instance && data.revision < settings.revision) return;
  const previous = settings?.peers[selected-1];
  settings = data;
  nodes = [data.name, ...data.peers.map(p=>p.name)];
  const next = previous ? data.peers.findIndex(p=>p.address===previous.address && p.pin===previous.pin && p.name===previous.name)+1 : 0;
  $('devices').replaceChildren(...nodes.map((name,i)=>{
    const btn = document.createElement('button');
    btn.textContent = name;
    if(!i) {
      const label = document.createElement('small');
      label.textContent = '入口';
      btn.append(label);
    }
    btn.onclick = () => select(i);
    return btn;
  }));
  show('login',false);
  for (const id of ['workspace','logout','open-settings','open-network']) show(id,true);
  if (previous && !next) closeTerminal('设备登记已更新');
  if (!active) select(next);
  else {
    selected=next;
    $('title').textContent = $('target').textContent = nodes[next];
    [...$('devices').children].forEach((btn,n)=>btn.setAttribute('aria-pressed',String(n===next)));
  }
}
async function refresh() {
  try {
    const r = await fetch('/settings');
    if (!r.ok) return signedOut(r.status===401?'':'无法读取入口设置。');
    renderDevices(await r.json());
    return true;
  } catch {
    signedOut('无法连接入口设备。');
  }
}
$('login').onsubmit = async e => {
  e.preventDefault();
  const btn = e.submitter || $('login').querySelector('button');
  btn.disabled = true;
  $('error').textContent = '';
  try {
    if(firstUse && $('password').value!==$('setup-confirm').value) {
      $('error').textContent='两次输入的密码不一致。';return;
    }
    const body = JSON.stringify(firstUse ? {
      name:$('setup-name').value,password:$('password').value,code:setupCode || $('setup-code').value.trim()
    } : {password:$('password').value});
    $('setup-confirm').value='';
    $('password').value = '';
    const r = await fetch(firstUse?'/initialize':'/login',{method:'POST',headers:{'Content-Type':'application/json'},body});
    if (r.ok) {
      const initial=firstUse;
      setupCode='';
      $('setup-code').value='';
      onboarding(false);
      if(await refresh() && initial) $('open-network').click();
    } else if(firstUse) $('error').textContent=r.status===403?'链接无效或已过期，请再次打开 LiteLink 获取新链接。':r.status===409?'已初始化或无法保存，请刷新核对。':'请输入有效名称和至少 12 个字符的密码。';
    else $('error').textContent = r.status===429 ? '请求过多，请稍后再试。' : '无法登录，请检查访问密码。';
  } catch { $('error').textContent='无法连接入口设备。' }
  finally { btn.disabled = false }
};
$('logout').onclick = async () => {
  closeTerminal();
  try {
    const r = await fetch('/logout',{method:'POST'});
    if(!r.ok) throw Error();
    location.reload();
  } catch { alert('退出未确认，请关闭浏览器并检查网络。') }
};
$('stop').onclick = () => closeTerminal();
const encoder = new TextEncoder();
function fitKeyboard() {
  const height = window.visualViewport?.height || innerHeight;
  $('workspace').style.height = Math.max(200, height - (innerWidth <= 740 ? 76 : 116)) + 'px';
}
window.visualViewport?.addEventListener('resize',fitKeyboard);
window.addEventListener('resize',fitKeyboard);
fitKeyboard();
function send(data) {
  if (!active?.ready) return;
  const bytes = encoder.encode(data);
  if(active.socket.bufferedAmount + bytes.length > 1024*1024) {status('输入过长，请分段粘贴'); return}
  for (let i=0; i<bytes.length; i+=16384) active.socket.send(bytes.subarray(i,i+16384));
}
$('connect').onsubmit = e => {
  e.preventDefault();
  if (active) return;
  const term = new Terminal({
    cursorBlink:true, fontSize:innerWidth<740?13:15, scrollback:2500,
    fontFamily:'Consolas, Menlo, monospace',theme:{background:'#101928',foreground:'#e0e9fc',cursor:'#81d9b3'}
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  show('connect',false);
  show('screen',true);
  show('keys',true);
  show('stop',true);
  term.open($('screen'));
  status('正在连接…');
  const socket = new WebSocket('wss://'+location.host+'/terminal?device='+selected+'&revision='+settings.revision+'&instance='+settings.instance);
  socket.binaryType='arraybuffer';
  const sync = () => {
    if(active?.socket!==socket || !$('screen').clientHeight) return;
    fit.fit();
    if(active.ready) socket.send(JSON.stringify({cols:Math.min(500,term.cols),rows:Math.min(250,term.rows)}));
  };
  const observer = new ResizeObserver(sync);
  active = {socket,term,observer,ready:false};
  observer.observe($('screen'));
  socket.onopen = () => {
    if(active?.socket!==socket) return;
    if(selected) socket.send($('pass').value);
    $('pass').value='';
  };
  term.onData(send);
  socket.onmessage = event => {
    if(active?.socket!==socket) return;
    if(event.data === 'ready'){
      active.ready = true;
      status('已连接',true);
      sync(); term.focus();
    } else if(event.data instanceof ArrayBuffer) term.write(new Uint8Array(event.data));
  };
  socket.onclose = async event => {
    if(active?.socket!==socket) return;
    closeTerminal(({4401:'目标拒绝访问，请检查密码或稍后重试',4410:'目标不可达或证书不匹配',4500:'终端启动失败'})[event.code]||'连接已结束');
    try {
      const r=await fetch('/settings');
      if(r.status===401 && settings) signedOut('登录已失效，请重新登录。');
      else if(r.ok) {
        const data=await r.json();
        if(settings && (data.instance!==settings.instance || data.revision>settings.revision) && !$('settings').open) {
          renderDevices(data);
          status('设备信息有变动，请重新选择。');
        }
      }
    } catch {}
  };
};
for(const [label,input] of Object.entries({'Esc':'\x1b','Tab':'\t','Ctrl C':'\x03','Ctrl D':'\x04','↑':'\x1b[A','↓':'\x1b[B','←':'\x1b[D','→':'\x1b[C'})) {
  const btn=document.createElement('button');
  btn.textContent=label;
  btn.onpointerdown=e=>e.preventDefault();
  btn.onclick=()=>{send(input);active?.term.focus()};
  $('keys').append(btn);
}
window.addEventListener('pagehide',()=>closeTerminal());

let firstUse=false;
let setupCode=new URLSearchParams(location.hash.slice(1)).get('setup');
if(setupCode) history.replaceState(null,'',location.pathname);
function onboarding(pending,name='') {
  firstUse=pending;
  show('first-use',pending);
  show('repeat-field',pending);
  show('code-field',pending && !setupCode);
  $('setup-code').required=pending && !setupCode;
  $('setup-name').value=name;
  $('setup-name').required=$('setup-confirm').required=pending;
  $('password').minLength=pending?12:1;
  $('password').autocomplete=pending?'new-password':'current-password';
  $('login-heading').textContent=pending?'欢迎使用 LiteLink':'连接私人终端';
  $('login-hint').textContent=pending?'设置此设备的访问密码，至少 12 个字符。':'输入当前入口设备的访问密码';
  $('sign-in').textContent=pending?'保存并开始组网':'登录';
}
(async()=>{
  try {
    const r=await fetch('/initialize');
    if(!r.ok)throw Error();
    const data=await r.json();
    onboarding(data.pending,data.name);
    if(firstUse)show('login',true);
    else await refresh();
  }catch{signedOut('无法读取配置，请刷新页面。')}
})();
