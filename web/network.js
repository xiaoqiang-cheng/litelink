'use strict';
(() => {
  const {report, lock, register}=window.settingsUI;
  const actions={
    create:['创建网络','创建并启动','虚拟 IP 上将开放受密码保护的终端。'],
    join:['加入网络','加入并启动','仅加入可信网络。虚拟 IP 上将开放受密码保护的终端。'],
    configure:['修改网络','保存并启动','保留网络密钥，使用新地址启动。'],
    start:['启动组网','启动','启动后可在本页查看网卡和路由状态。'],
    stop:['停止组网','停止','断开当前网络并关闭自动恢复。通过虚拟网络访问时，此页面也会断开。'],
    invite:['查看加入令牌','显示令牌','令牌允许其他设备加入网络，请勿公开分享。'],
    forget:['退出网络','退出并删除配置','只删除本机的组网配置。重新加入需要令牌，其他成员不受影响。']
  };
  const phases={starting:'正在申请权限',assigning:'正在分配 IP',running:'网卡已启动',failed:'启动失败',stopping:'正在停止',stopped:'已停止'};
  let tab='', data, host, generation, mode, timer, epoch=0, saving=false, hideTimer;
  const text=(id,value)=>{$(id).textContent=value};
  function hideInvite(){
    clearTimeout(hideTimer);
    $('invite-value').value='';
    show('invite-box',false);
  }
  function leave(){
    epoch++;
    clearTimeout(timer);
    hideInvite();
    tab='';
    data=host=mode=null;
    $('net-form').reset();
    $('host-form').reset();
    $('startup-form').reset();
    show('startup-card',false);
    show('startup-form',false);
    text('startup-feedback','');
    $('discovered').replaceChildren();
    show('net-form',false);
    for(const id of ['net-summary','net-options','net-guide','discovery','host-form'])show(id,false);
    text('net-warning','');
    text('engine','');
    text('access-info','');
  }
  function enter(id){
    if(!['network','hosting'].includes(id))return;
    tab=id;
    text('net-phase','正在读取');
    text('net-intro','');
    load();
  }
  async function load(){
    const current=epoch;
    clearTimeout(timer);
    if(!tab || document.hidden || saving)return;
    try {
      const r=await fetch('/'+tab);
      if(epoch!==current || saving)return;
      if(r.status===401)return signedOut('登录已失效，请重新登录。');
      if(!r.ok)throw Error();
      const info=await r.json();
      if(epoch!==current || saving)return;
      if(info.instance!==settings.instance)return signedOut('入口已重启，请重新登录。');
      if(tab==='network')render(info);
      else renderHost(info);
    }catch{
      if(epoch===current){
        text('net-phase','状态未知');
        report('无法读取当前状态，请检查入口连接。',true);
      }
    }finally{
      if(epoch===current && tab==='network' && !saving && !document.hidden)
        timer=setTimeout(load,2500);
    }
  }
  const protocols={both:'UDP + TCP',tcp:'TCP',udp:'UDP',proxy:'WSS 反代'};
  function endpointHint(){
    const joining=mode==='join';
    const port=$('mesh-port').value||data.defaults.port;
    if(!joining && $('mesh-transport').value==='proxy'){
      $('seed').placeholder='wss://vpn.example.com/mesh';
      text('seed-help','填写域名即可。需使用有效 HTTPS 证书，将 /mesh 转发到本机 127.0.0.1:'+port+'。');
      return;
    }
    const protocol=$('mesh-transport').value==='tcp'?'tcp':'udp';
    $('seed').placeholder=joining?'使用令牌中的地址':protocol+'://vpn.example.com:'+port;
    text('seed-help',joining?'留空使用令牌中的地址。下方端口只用于本机监听。':
      '仅填域名或 IP 时使用 '+protocol.toUpperCase()+' 和本机端口 '+port+'。有端口映射时请填完整的对外地址。');
  }
  $('mesh-port').oninput=endpointHint;
  $('mesh-transport').onchange=endpointHint;
  function render(info){
    if(data && info.revision<data.revision)return;
    if(data && info.generation!==data.generation && !saving){
      hideInvite();
      if(mode){mode=null;$('net-form').reset();report('网络状态已改变，请重新操作。',true);}
    }
    data=info;
    const {configured,phase,seed,ip,report:routes,address,resume,error}=info;
    const ready=phase==='running';
    const idle=['failed','stopped'].includes(phase);
    text('net-phase',configured?phases[phase]:'未组网');
    $('net-phase').dataset.phase=phase;
    text('net-intro',!configured?'第一台设备创建网络，其他设备使用同一个令牌加入。':
      ready?'网卡已启动。设备互通情况请查看下方路由。':
      phase==='starting'?'等待本机授权与引擎启动，可能需要几秒钟。':
      phase==='assigning'?'等待可达的网络成员分配地址。请确认引导设备已启动且地址可达。':'组网与终端可独立运行。');
    show('net-options',!configured && !mode);
    show('net-guide',!configured && !mode);
    show('net-summary',configured && !mode);
    show('net-form',!!mode);
    show('discovery',!mode && ready);
    text('net-warning',error||'');
    text('engine','LiteLink '+info.version+'  ·  EasyTier '+info.engine+'  ·  '+(info.managed?'系统组网服务':'本机授权模式'));
    if(!configured)return;
    text('virtual-ip',routes.ip || '—');
    text('peer-count',ready?String(routes.devices.length):'—');
    text('saved-seed',seed);
    text('saved-listen',protocols[info.listen.transport]+' · '+info.listen.port);
    text('saved-ip',ip || '自动分配');
    text('mesh-web',address?'https://'+address:'未开放');
    text('resume',resume?'自动恢复组网':'保持停止');
    show('start-network',idle);
    show('edit-network',idle);
    show('forget-network',idle);
    show('stop-network',phase!=='stopping' && (!idle || resume));
    text('stop-network',idle?'取消自动恢复':'停止组网');
    if(!ready)return;
    const rows=routes.devices.map(device=>{
      const row=document.createElement('div');
      row.className='registration row';
      const desc=document.createElement('div');
      const name=document.createElement('strong');
      name.textContent=device.name||'未命名设备';
      const ipText=document.createElement('code');
      ipText.textContent=device.ip;
      desc.append(name,ipText);
      const btn=document.createElement('button');
      const index=settings.peers.findIndex(p=>p.address.split(':')[0]===device.ip);
      btn.textContent=index<0?'登记':'选择设备';
      btn.onclick=()=>{
        if(index<0)register(device);
        else{$('settings').close();select(index+1);}
      };
      row.append(desc,btn);
      return row;
    });
    $('discovered').replaceChildren(...rows);
    if(!rows.length)text('discovered','尚未发现其他设备。请确认引导地址可达，并在另一台设备上加入网络。');
  }
  function action(id){
    if(!data||saving)return;
    hideInvite();
    mode=id;
    generation=data.generation;
    report();
    $('net-form').reset();
    const plan=['join','create','configure'].includes(id);
    const joining=id==='join';
    const [title,submit,tip]=actions[id];
    text('network-action',title);
    text('net-submit',submit);
    text('net-explain',tip+(plan||id==='start'?(data.managed?' 将使用已配置的系统组网服务。':' 可能需要在本机批准网卡权限。'):''));
    show('join-field',joining);
    $('join-value').required=joining;
    for(const el of ['seed-field','seed-help','ip-field'])show(el,plan);
    show('mesh-listen',plan);
    show('mesh-resume',plan||id==='start');
    const listen=id==='configure'?data.listen:data.defaults;
    $('mesh-port').value=listen.port;
    $('mesh-transport').value=joining&&listen.transport==='proxy'?'both':listen.transport;
    if(id==='create' && listen.transport==='proxy' && location.port==='' && location.hostname.includes('.'))
      $('seed').value=location.hostname;
    $('mesh-port').required=plan;
    $('seed').required=plan&&!joining;
    text('seed-label',joining?'替换引导地址（可选）':'引导地址');
    if(plan)endpointHint();
    if(id==='configure'){
      $('seed').value=data.seed;
      $('fixed-ip').value=data.ip||'';
    }
    render(data);
    $(joining?'join-value':plan?'seed':'net-password').focus();
  }
  for(const id of ['create','join','start','stop','invite','forget','edit']){
    $(id+'-network').onclick=()=>action(id==='edit'?'configure':id);
  }
  $('net-back').onclick=()=>{mode=null;$('net-form').reset();render(data);report();};
  $('hide-invite').onclick=hideInvite;
  $('copy-invite').onclick=async()=>{
    try{await navigator.clipboard.writeText($('invite-value').value);report('令牌已复制，请注意剪贴板安全。');}
    catch{$('invite-value').select();report('请手动复制选中的令牌。');}
  };
  $('net-form').onsubmit=e=>{
    e.preventDefault();
    const change={action:mode};
    if(['create','join','configure','start'].includes(mode))change.resume=$('mesh-auto').checked;
    if(['create','join','configure'].includes(mode)){
      let seed=$('seed').value.trim();
      change.listen={port:Number($('mesh-port').value),transport:$('mesh-transport').value};
      const joining=mode==='join';
      if(seed && !seed.includes('://')){
        const scheme=joining?'udp':({tcp:'tcp',proxy:'wss'})[change.listen.transport]||'udp';
        seed=scheme+'://'+seed;
      }
      if(seed.startsWith('wss://')){
        if(!seed.slice(6).includes('/'))seed+='/mesh';
      }else if(seed && !/:\d+$/.test(seed))seed+=':'+(joining?11010:change.listen.port);
      change.seed=seed||null;
      change.ip=$('fixed-ip').value.trim()||null;
      if(mode==='join')change.token=$('join-value').value.trim();
    }
    save({generation,change},$('net-password'));
  };
  function renderHost(info){
    host=info;
    text('access-info','主入口 '+info.listen+(info.extra?' · 额外入口 '+info.extra:'')+
      (info.elevated?'。管理员模式仅允许回环地址。':'')+(info.warning?' 上次保存的额外入口未能启动。':''));
    $('host-address').value=info.extra||'';
    const known=typeof info.startup.enabled==='boolean';
    const toggle=$('startup-switch');
    toggle.disabled=!known;
    toggle.setAttribute('aria-checked',String(info.startup.enabled===true));
    toggle.textContent=known?(info.startup.enabled?'已开启':'已关闭'):'不可用';
    text('startup-description',info.startup.message+(known?' 自启不打开浏览器。恢复组网可能仍需系统授权。':''));
    show('startup-card',true);
    show('startup-form',false);
    $('startup-form').reset();
    show('host-form',true);
    hostMode();
  }
  $('startup-switch').onclick=()=>{
    if(saving || !host || host.startup.enabled===null)return;
    const opening=$('startup-form').hidden;
    text('startup-confirm',host.startup.enabled?'确认关闭自启':'确认开启自启');
    text('startup-feedback','');
    $('startup-form').reset();
    show('startup-form',opening);
    if(opening)$('startup-password').focus();
  };
  $('startup-cancel').onclick=()=>{
    $('startup-form').reset();
    show('startup-form',false);
    text('startup-feedback','');
  };
  $('startup-form').onsubmit=e=>{
    e.preventDefault();
    if(!host || typeof host.startup.enabled!=='boolean')return;
    save({revision:host.revision,change:{action:'startup',enabled:!host.startup.enabled}},$('startup-password'));
  };
  function hostMode(){
    const op=$('host-mode').value;
    const cert=op==='generate'||op==='import';
    show('address-field',op==='listen');
    show('cert-ip-field',op==='generate');
    show('cert-fields',op==='import');
    for(const id of ['cert-file','key-file'])$(id).required=op==='import';
    $('host-password').value='';
    $('host-submit').disabled=cert && host.external;
    text('host-tip',cert?(host.external?'本次启动已通过命令行指定证书，请移除启动参数后再更改。':
      '更新后新连接将使用新证书，请重新核对并更新其他入口保存的指纹。'):
      op==='shutdown'?'将关闭本机所有网页入口、终端和当前组网进程。':'');
    text('host-submit',op==='shutdown'?'关闭 LiteLink':'应用设置');
  }
  $('host-mode').onchange=hostMode;
  $('host-form').onsubmit=async e=>{
    e.preventDefault();
    if(!host || saving)return;
    const op=$('host-mode').value;
    const change={action:op};
    if(op==='listen')change.address=$('host-address').value.trim()||null;
    if(op==='generate')change.ip=$('cert-ip').value.trim()||null;
    const originalHost=host;
    if(op==='import'){
      const cert=$('cert-file').files[0],key=$('key-file').files[0];
      if(!cert||!key||cert.size+key.size>100000)return report('证书与私钥合计不得超过 100 KB。',true);
      try{change.cert=await cert.text();change.key=await key.text();}
      catch{return report('无法读取证书文件。',true);}
    }
    if(host!==originalHost || tab!=='hosting')return;
    if(op!=='listen'&&!confirm(op==='shutdown'?'确认关闭当前 LiteLink？':'确认替换当前 HTTPS 证书？'))return;
    save({revision:host.revision,change},$('host-password'));
  };
  async function save(payload,input){
    if(saving || !tab)return;
    const current=++epoch;
    clearTimeout(timer);
    saving=true;
    lock(true);
    $('host-mode').disabled=true;
    $('mesh-transport').disabled=true;
    const startup=payload.change.action==='startup';
    const notice=(message,error=false)=>{
      if(!startup)return report(message,error);
      text('startup-feedback',message);
      $('startup-feedback').classList.toggle('problem',error);
    };
    notice('正在提交…');
    const body=JSON.stringify({...payload,instance:settings.instance,password:input.value});
    input.value='';
    try{
      const result=await fetch('/'+tab,{method:'POST',headers:{'Content-Type':'application/json'},body});
      if(current!==epoch)return;
      if(result.status===401)return signedOut('登录已失效，请重新登录。');
      if(!result.ok){
        const invalid=tab==='network'?'请核对引导地址与监听协议、端口、令牌和虚拟 IP。':'请检查监听地址、证书、私钥或运行权限。';
        return notice(({503:'系统未确认更改。请检查本机授权或启动项冲突，重新打开设置核对。',400:invalid,422:invalid,403:'请核对当前入口密码。',409:'配置已改变或地址被占用，请刷新后重试。',413:'提交内容过大。',429:'验证次数过多，请稍后再试。'})[result.status]||'保存失败，请检查配置目录权限。',true);
      }
      const info=await result.json();
      if(current!==epoch)return;
      if(tab==='network'){
        mode=null;
        $('net-form').reset();
        const token=info.invite;
        delete info.invite;
        render(info);
        if(token){
          $('invite-value').value=token;
          show('invite-box',true);
          hideTimer=setTimeout(hideInvite,60000);
        }
        report(payload.change.action==='forget'?'已退出本机网络。':'');
        $('settings').querySelector('.settings-body').scrollTop=0;
      }else{
        if(startup){
          const confirmed=info.startup.enabled===payload.change.enabled;
          renderHost(info);
          notice(confirmed?(info.startup.enabled?'已登记自启。':'已关闭自启，当前服务继续运行。'):'状态未确认，请重新打开设置核对。',!confirmed);
          return;
        }
        $('host-form').reset();
        renderHost(info);
        if(settings)settings.pin=info.pin;
        report(payload.change.action==='shutdown'?'已请求关闭，请查看本机进程。':'已应用。当前证书指纹可在「本机」查看。');
      }
    }catch{notice('未能确认操作结果，请检查本机网络与服务状态。',true);}
    finally{
      saving=false;
      lock(false);
      $('host-mode').disabled=false;
      $('mesh-transport').disabled=false;
      if(tab==='hosting' && host){
        $('startup-switch').disabled=typeof host.startup.enabled!=='boolean';
        $('host-submit').disabled=host.external && ['generate','import'].includes($('host-mode').value);
      }
      if(current===epoch && tab==='network' && !document.hidden)timer=setTimeout(load,800);
    }
  }
  document.addEventListener('visibilitychange',()=>{
    if(document.hidden){clearTimeout(timer);hideInvite();}
    else if(tab==='network')load();
  });
  window.networkPanel={enter,leave};
})();
