'use strict';
(() => {
  const dialog=$('settings');
  const message=$('settings-message');
  let editing=-1, busy=false;

  function report(text='', error=false) {
    message.textContent=text;
    message.classList.toggle('problem',error);
    if(text) message.scrollIntoView({block:'nearest'});
  }
  function resetForms() {
    $('peer-form').reset();
    $('change-password').reset();
    $('rename').reset();
    editing=-1;
  }
  function page(id) {
    window.networkPanel?.leave();
    resetForms();
    report();
    for(const btn of $('categories').children) {
      const chosen=btn.dataset.page===id;
      btn.setAttribute('aria-pressed',String(chosen));
      show(btn.dataset.page,chosen);
    }
    window.networkPanel?.enter(id);
    $('device-name').value=settings.name;
    $('listen').textContent=settings.listen;
    $('pin').replaceChildren(...settings.pin.match(/.{8}/g).map(group=>{
      const span=document.createElement('span');
      span.textContent=group;
      return span;
    }));
    show('peer-list',true);
    show('peer-form',false);
    $('registrations').replaceChildren(...settings.peers.map((peer,index)=>{
      const row=document.createElement('div');
      row.className='row registration';
      const details=document.createElement('div');
      const name=document.createElement('strong');
      name.textContent=peer.name;
      const address=document.createElement('code');
      address.textContent=peer.address;
      details.append(name,address);
      const button=document.createElement('button');
      button.textContent='编辑';
      button.setAttribute('aria-label','编辑 '+peer.name);
      button.onclick=()=>edit(index);
      row.append(details,button);
      return row;
    }));
    if(!settings.peers.length) $('registrations').textContent='还没有登记目标设备。';
    $('add-peer').disabled=settings.peers.length>=64;
    dialog.querySelector('.settings-body').scrollTop=0;
  }
  function edit(index) {
    report();
    editing=index;
    const peer=settings.peers[index];
    $('peer-form').reset();
    $('peer-heading').textContent=peer?'编辑设备':'添加设备';
    if(peer) {
      $('peer-name').value=peer.name;
      $('peer-address').value=peer.address;
      $('peer-pin').value=peer.pin;
    }
    show('remove-peer',!!peer);
    show('peer-list',false);
    show('peer-form',true);
    dialog.querySelector('.settings-body').scrollTop=0;
    $('peer-name').focus();
  }
  function lock(value) {
    busy=value;
    for(const el of dialog.querySelectorAll('button,input')) el.disabled=value;
    if(!value && settings) $('add-peer').disabled=settings.peers.length>=64;
  }
  async function save(change,current_password) {
    if(busy) return;
    lock(true);
    report('正在保存…');
    const body=JSON.stringify({instance:settings.instance,revision:settings.revision,change,current_password});
    for(const input of dialog.querySelectorAll('[type=password]')) input.value='';
    try {
      const result=await fetch('/settings',{method:'POST',headers:{'Content-Type':'application/json'},body});
      if(result.status===401) return signedOut('登录已失效，请重新登录。');
      if(!result.ok) {
        const invalid=change.action==='password'?'密码至少 12 个字符，最多 256 字节。':'请检查名称是否重复、地址是否为私网 IP 和端口、指纹是否正确。';
        return report(({
          400:invalid,422:invalid,403:'当前入口密码错误或请求来源无效。',
          409:'配置已更改。请关闭并重新打开设置，若从命令行更改过配置，请重启入口。',
          429:'验证过于频繁，请稍后再试。'
        })[result.status] || '保存失败，请检查入口的配置文件权限。',true);
      }
      if(change.action==='password') return signedOut('密码已更新，请使用新密码登录。');
      renderDevices(await result.json());
      page(change.action==='rename'?'entry':'peers');
      report(change.action==='remove'?'已移除设备。':'已保存，设置已生效。');
    } catch {
      report('未能确认保存结果，请重新打开设置核对。',true);
    } finally { lock(false); }
  }
  $('open-settings').onclick=()=>openPanel('entry');
  $('open-network').onclick=()=>openPanel('network');
  async function openPanel(id) {
    const btn=id==='network'?$('open-network'):$('open-settings');
    btn.disabled=true;
    try {
      const r=await fetch('/settings');
      if(r.status===401) return signedOut('登录已失效，请重新登录。');
      if(!r.ok) throw Error();
      const data=await r.json();
      if(!settings) return;
      if(data.instance!==settings.instance || data.revision!==settings.revision) renderDevices(data);
      if(dialog.open)return;
      dialog.showModal();
      page(id);
    } catch {status('读取设置失败，请重试。');}
    finally {btn.disabled=false;}
  };
  $('dismiss').onclick=()=>dialog.close();
  dialog.oncancel=e=>{if(busy)e.preventDefault()};
  window.settingsUI={report,lock,register(peer){
    page('peers');
    edit(-1);
    $('peer-name').value=peer.name||peer.ip;
    $('peer-address').value=peer.ip+':8443';
    $('peer-pin').focus();
  }};
  dialog.onclose=()=>{
    window.networkPanel?.leave();
    resetForms();
    $('registrations').replaceChildren();
    $('listen').textContent=$('pin').textContent='';
    active?.term.focus();
  };
  for(const btn of $('categories').children) btn.onclick=()=>page(btn.dataset.page);
  $('copy-pin').onclick=async()=>{
    try {await navigator.clipboard.writeText(settings.pin);report('已复制证书指纹。');}
    catch {report('无法写入剪贴板，请手动选中指纹复制。',true);}
  };
  $('rename').onsubmit=e=>{
    e.preventDefault();
    const name=$('device-name').value.trim();
    if(!name || settings.peers.some(p=>p.name===name) || encoder.encode(name).length>128)
      return report('请输入唯一的设备名，最长 128 字节。',true);
    save({action:'rename',name});
  };
  $('add-peer').onclick=()=>edit(-1);
  $('cancel-peer').onclick=()=>page('peers');
  $('peer-form').onsubmit=e=>{
    e.preventDefault();
    const peer={
      name:$('peer-name').value.trim(),
      address:$('peer-address').value.trim(),
      pin:$('peer-pin').value.replace(/[\s:]/g,'').toLowerCase()
    };
    if(!peer.name || encoder.encode(peer.name).length>128 || peer.name===settings.name ||
       settings.peers.some((p,i)=>i!==editing && p.name===peer.name))
      return report('请输入唯一的设备名，最长 128 字节。',true);
    if(!/^[0-9a-f]{64}$/.test(peer.pin)) return report('指纹需包含 64 个十六进制字符。',true);
    save(editing<0?{action:'add',peer}:{action:'edit',index:editing,peer},$('peer-auth').value);
  };
  $('remove-peer').onclick=()=>{
    if(editing<0 || !$('peer-auth').reportValidity()) return;
    if(confirm('移除「'+settings.peers[editing].name+'」并断开它的终端？'))
      save({action:'remove',index:editing},$('peer-auth').value);
  };
  $('change-password').onsubmit=e=>{
    e.preventDefault();
    const password=$('new-password').value;
    if(password!==$('confirm-password').value) return report('两次输入的新密码不一致。',true);
    if(password===$('current').value) return report('新密码需与当前密码不同。',true);
    save({action:'password',new_password:password},$('current').value);
  };
})();
