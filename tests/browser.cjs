// Test only. Usage: node tests/browser.cjs /path/to/litelink /path/to/chromium
// Requires playwright-core.
const {chromium} = require(process.env.LITELINK_PLAYWRIGHT || 'playwright-core');
const {spawn,execFileSync} = require('node:child_process');
const {randomBytes,pbkdf2Sync,X509Certificate} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const assert = require('node:assert/strict');
const bin=path.resolve(process.argv[2]);
const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'litelink-test-'));
const children=[];
const token=()=>randomBytes(24).toString('base64url');
function prepare(name,peers){
  const dir=path.join(tmp,name);
  fs.mkdirSync(dir);
  if(name==='office')execFileSync(bin,['--dir',dir,'--seed','udp://vpn.example.com:11010','create'],{windowsHide:true,stdio:'ignore'});
  const password=token(),salt=token();
  const hash=pbkdf2Sync(password,salt,600000,32,'sha256').toString('base64url');
  fs.writeFileSync(path.join(dir,'device.json'),JSON.stringify({name,salt,hash,peers}));
  execFileSync(bin,['--dir',dir,'new-cert'],{windowsHide:true});
  const pin=new X509Certificate(fs.readFileSync(path.join(dir,'cert.pem'))).fingerprint256.replaceAll(':','').toLowerCase();
  const p=spawn(bin,['--dir',dir,'--listen','127.0.0.1:0','serve'],{cwd:dir,windowsHide:true,stdio:['ignore','pipe','inherit']});
  children.push(p);
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error('startup timeout')),12000);
    p.once('exit',code=>{clearTimeout(timer);reject(Error('exit '+code))});
    p.once('error',reject);
    let s='';
    p.stdout.on('data',bytes=>{
      s+=bytes;
      const hit=s.match(/https:\/\/(127\.0\.0\.1:\d+)\//);
      if(hit){clearTimeout(timer);resolve({password,pin,dir,address:hit[1],url:hit[0]})}
    })
  });
}
async function firstUse(browser){
  const dir=path.join(tmp,'onboarding');
  fs.mkdirSync(dir);
  const child=spawn(bin,['--dir',dir,'--listen','127.0.0.1:0','serve'],{cwd:dir,windowsHide:true,stdio:['ignore','pipe','inherit']});
  children.push(child);
  const url=await new Promise((resolve,reject)=>{
    let s='';
    const timer=setTimeout(()=>reject(Error('no setup link')),12000);
    child.stdout.on('data',bytes=>{
      s+=bytes;
      const match=s.match(/https:\/\/127\.0\.0\.1:\d+\/#setup=[A-Za-z0-9_-]{32}/);
      if(match){clearTimeout(timer);resolve(match[0]);}
    });
  });
  const context=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:375,height:740}});
  const page=await context.newPage();
  page.setDefaultTimeout(12000);
  page.on('pageerror',err=>console.error(err.message));
  await page.goto(url);
  await page.waitForSelector('#first-use:visible');
  assert(!page.url().includes('#setup'));
  const host=new URL(url).origin;
  for(const route of ['/network','/hosting']){
    assert.equal((await context.request.get(host+route)).status(),401);
  }
  const password=token();
  await page.fill('#setup-name','办公室电脑');
  await page.fill('#password',password);
  await page.fill('#setup-confirm',password);
  await page.click('#sign-in');
  await page.waitForSelector('#create-network');
  const measure=async()=>assert(await page.evaluate(()=>{
    const d=document.querySelector('.settings-body');
    return d.scrollWidth<=d.clientWidth+1 && document.documentElement.scrollWidth<=innerWidth+1;
  }));
  await measure();
  if(process.env.LITELINK_SCREENSHOTS)await page.screenshot({path:'.tools/network-mobile.png'});
  await page.click('#create-network');
  await page.fill('#mesh-port','11020');
  await page.selectOption('#mesh-transport','proxy');
  assert.equal(await page.getAttribute('#seed','placeholder'),'wss://vpn.example.com/mesh');
  await page.fill('#seed','vpn.example.com');
  await page.fill('#net-password',password);
  await page.route(host+'/network',async route=>{
    if(route.request().method()!=='POST')return route.continue();
    await route.fulfill({status:400});
  });
  const change=page.waitForRequest(req=>req.method()==='POST'&&req.url()===host+'/network');
  await page.click('#net-submit');
  const operation=(await change).postDataJSON().change;
  assert.equal(operation.seed,'wss://vpn.example.com/mesh');
  assert.deepEqual(operation.listen,{port:11020,transport:'proxy'});
  await page.waitForSelector('#net-submit:enabled');
  await page.unroute(host+'/network');
  await page.selectOption('#mesh-transport','tcp');
  assert.equal(await page.getAttribute('#seed','placeholder'),'tcp://vpn.example.com:11020');
  await page.uncheck('#mesh-auto');
  await measure();
  if(process.env.LITELINK_SCREENSHOTS)await page.screenshot({path:'.tools/port-mobile.png'});
  await page.fill('#seed','file:///not-valid');
  await page.fill('#net-password',password);
  await page.click('#net-submit');
  await page.waitForSelector('#settings-message.problem');
  await page.click('#net-back');
  await page.click('#join-network');
  assert.equal(await page.inputValue('#mesh-port'),'11010');
  assert(await page.isChecked('#mesh-auto'));
  await measure();
  await page.fill('#join-value','invalid-token');
  await page.fill('#net-password',password);
  await page.click('#net-submit');
  await page.waitForSelector('#settings-message.problem');
  assert(!fs.existsSync(path.join(dir,'network.json')));
  await page.click('#net-back');
  await page.setViewportSize({width:1080,height:800});
  if(process.env.LITELINK_SCREENSHOTS)await page.screenshot({path:'.tools/network-desktop.png'});
  await page.click('[data-page=hosting]');
  await page.waitForSelector('#host-form:visible');
  const initial=await (await context.request.get(host+'/hosting')).json();
  assert.equal(initial.startup.enabled,null);
  assert(await page.isDisabled('#startup-switch'));
  assert.equal((await context.request.post(host+'/hosting',{headers:{Origin:host},
    data:{password,instance:initial.instance,revision:initial.revision,change:{action:'startup',enabled:true}}})).status(),409);
  await page.setViewportSize({width:375,height:740});
  await measure();
  if(process.env.LITELINK_SCREENSHOTS)await page.screenshot({path:'.tools/startup-mobile.png'});
  // The isolated server cannot change this account's login items. Exercise the UI
  // with a fixture here; startup.py and the native registry test verify OS writes.
  let enabled=false;
  const writes=[];
  await page.route(host+'/hosting',async route=>{
    const req=route.request();
    if(req.method()==='POST'){
      const body=req.postDataJSON();
      writes.push(body.change);
      if(body.password!==password)return route.fulfill({status:403});
      enabled=body.change.enabled;
    }
    return route.fulfill({json:{...initial,startup:{enabled,mode:'login',message:'当前用户登录后启动。'}}});
  });
  await page.click('[data-page=entry]');
  await page.click('[data-page=hosting]');
  await page.waitForSelector('#startup-switch:enabled');
  await page.click('#startup-switch');
  await page.fill('#startup-password','cancelled');
  await page.click('#startup-cancel');
  assert.equal(await page.inputValue('#startup-password'),'');
  assert.equal(writes.length,0);
  await page.click('#startup-switch');
  await page.fill('#startup-password','incorrect');
  await page.click('#startup-confirm');
  await page.waitForSelector('#startup-feedback.problem');
  assert.equal(await page.getAttribute('#startup-switch','aria-checked'),'false');
  for(const want of [true,false]){
    if(!want)await page.click('#startup-switch');
    await page.fill('#startup-password',password);
    await page.click('#startup-confirm');
    await page.waitForSelector('#startup-switch[aria-checked="'+want+'"]:enabled');
    assert.deepEqual(writes.at(-1),{action:'startup',enabled:want});
    await measure();
  }
  await page.unroute(host+'/hosting');
  await page.click('[data-page=entry]');
  await page.click('[data-page=hosting]');
  await page.waitForSelector('#startup-switch:disabled');
  await page.setViewportSize({width:1080,height:800});
  await page.selectOption('#host-mode','generate');
  await page.fill('#host-password',password);
  page.once('dialog',dlg=>dlg.accept());
  await page.click('#host-submit');
  await page.waitForFunction(()=>document.querySelector('#settings-message').textContent.includes('已应用'));
  const rotated=await (await context.request.get(host+'/hosting')).json();
  assert.notEqual(rotated.pin,initial.pin);
  assert(fs.existsSync(path.join(dir,'identity.pem')));
  assert(!JSON.stringify(rotated).includes('PRIVATE KEY'));
  await page.selectOption('#host-mode','import');
  await page.setInputFiles('#cert-file',path.join(dir,'cert.pem'));
  await page.setInputFiles('#key-file',path.join(dir,'key.pem'));
  await page.fill('#host-password',password);
  page.once('dialog',dlg=>dlg.accept());
  const saved=page.waitForResponse(r=>r.url()===host+'/hosting' && r.request().method()==='POST');
  await page.click('#host-submit');
  const imported=await (await saved).json();
  assert.equal(imported.pin,initial.pin);
  const setup=await context.request.post(host+'/network',{data:{
    instance:initial.instance,generation:1,password,change:{action:'create',seed:'udp://x:11010'}
  },headers:{Origin:'https://bad.invalid'}});
  assert.equal(setup.status(),403);
  assert(!fs.existsSync(path.join(dir,'network.json')));
  await page.click('#dismiss');
  await page.click('#open-network');
  await page.waitForSelector('#create-network');
  const shutdown=await context.request.post(host+'/hosting',{headers:{Origin:host},
    data:{password,instance:imported.instance,revision:imported.revision,change:{action:'shutdown'}}});
  assert.equal(shutdown.status(),200);
  await context.close();
  if(child.exitCode===null) await new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error('shutdown timeout')),8000);
    child.once('exit',()=>{clearTimeout(timer);resolve()});
  });
  assert.equal(child.exitCode,0);
  console.log('PASS: onboarding, anonymous access denied, create/join validation, certificate renewal, mobile layout');
}
async function run(){
  let browser;
  try{
    const target=await prepare('office',[]);
    const peer={name:'office',pin:target.pin,address:target.address};
    const gate=await prepare('entry',[peer,{...peer,name:'mismatch',pin:'0'.repeat(64)}]);
    browser=await chromium.launch({executablePath:process.argv[3],headless:true});
    // A CLI-created network should be manageable without starting a real adapter.
    const office=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:375,height:740}});
    const managed=await office.newPage();
    managed.setDefaultTimeout(11000);
    await managed.goto(target.url);
    await managed.fill('#password',target.password);
    await managed.click('#sign-in');
    await managed.click('#open-network');
    await managed.waitForSelector('#start-network');
    assert.equal(await managed.textContent('#saved-seed'),'udp://vpn.example.com:11010');
    assert.equal((await (await office.request.get(target.url+'network')).json()).invite,null);
    await managed.click('#invite-network');
    await managed.fill('#net-password',target.password);
    await managed.click('#net-submit');
    await managed.waitForSelector('#invite-box');
    assert((await managed.inputValue('#invite-value')).startsWith('litelink1.'));
    await managed.click('#hide-invite');
    assert.equal(await managed.inputValue('#invite-value'),'');
    await managed.click('#forget-network');
    await managed.fill('#net-password',target.password);
    await managed.click('#net-submit');
    await managed.waitForSelector('#create-network');
    assert(!fs.existsSync(path.join(target.dir,'network.json')));
    await office.close();
    await firstUse(browser);
    const ctx=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:392,height:780}});
    const page=await ctx.newPage();
    page.setDefaultTimeout(11000);
    page.on('pageerror',err=>console.error(err.message));
    page.on('console',msg=>{if(msg.text().includes('Content Security Policy'))console.error(msg.text())});
    await page.goto(gate.url);
    assert.match(await page.title(),/^LiteLink/);
    assert.equal((await page.locator('.brand').innerText()).trim(),'LiteLink');
    assert.equal((await ctx.request.get(gate.url+'settings')).status(),401);
    assert.equal((await ctx.request.post(gate.url+'login',{data:{password:'invalid'},headers:{Origin:'https://bad.invalid'}})).status(),403);
    await page.fill('#password',gate.password);
    await page.click('#login button');
    await page.waitForSelector('#open-settings');
    const getSettings=()=>ctx.request.get(gate.url+'settings');
    const original=await (await getSettings()).json();
    assert.deepEqual(Object.keys(original).sort(),['instance','listen','name','peers','pin','revision']);
    const post=(change,current_password,origin=new URL(gate.url).origin)=>ctx.request.post(gate.url+'settings',{
      data:{instance:original.instance,revision:original.revision,change,current_password},headers:{Origin:origin}
    });
    const rename={action:'rename',name:'entry-2'};
    assert.equal((await post(rename,null,'https://bad.invalid')).status(),403);
    assert.equal((await post({action:'add',peer:{...peer,name:'bad',address:'8.8.8.8:443'}},gate.password)).status(),400);
    assert.equal((await post({action:'remove',index:0},'bad-pass')).status(),403);
    assert.equal((await post({action:'rename',name:'x'.repeat(2500)})).status(),413);
    await page.click('#open-settings');
    await page.waitForSelector('#settings[open]');
    assert.equal(await page.textContent('#pin'),gate.pin);
    const measure=async()=>assert(await page.evaluate(()=>{
      const d=document.querySelector('#settings');
      return d.clientWidth>=d.scrollWidth && d.querySelector('.settings-body').clientWidth>=d.querySelector('.settings-body').scrollWidth && document.documentElement.scrollWidth<=innerWidth+1;
    }));
    await measure();
    if(process.env.LITELINK_SCREENSHOTS) await page.screenshot({path:'.tools/mobile.jpg'});
    await page.fill('#device-name','entry-2');
    await page.click('#rename button');
    await page.waitForFunction(()=>document.getElementById('settings-message').textContent.includes('已保存'));
    assert.equal((await post(rename)).status(),409);
    assert.equal(JSON.parse(fs.readFileSync(path.join(gate.dir,'device.json'))).name,'entry-2');
    await page.click('[data-page=peers]');
    await page.click('#add-peer');
    await page.fill('#peer-name','test-peer');
    await page.fill('#peer-address',peer.address);
    await page.fill('#peer-pin',peer.pin.toUpperCase());
    if(process.env.LITELINK_SCREENSHOTS) await page.screenshot({path:'.tools/new-device.jpg'});
    await page.fill('#peer-auth',gate.password);
    await measure();
    await page.click('#peer-form .primary');
    await page.waitForSelector('#registrations .registration:nth-child(3)');
    await page.click('#registrations .registration:nth-child(3) button');
    await page.fill('#peer-name','rename-test');
    await page.fill('#peer-auth',gate.password);
    await page.click('#peer-form .primary');
    await page.waitForSelector('button[aria-label="编辑 rename-test"]');
    await page.click('button[aria-label="编辑 rename-test"]');
    await page.fill('#peer-auth',gate.password);
    page.once('dialog',d=>d.accept());
    await page.click('#remove-peer');
    await page.waitForSelector('#peer-list:visible');
    assert.deepEqual((await (await getSettings()).json()).peers,original.peers);
    await page.click('#dismiss');
    await page.locator('#devices button').nth(2).click();
    await page.fill('#pass',target.password);
    await page.click('#connect button');
    await page.waitForFunction(()=>document.getElementById('state').textContent.includes('证书不匹配'));
    await page.locator('#devices button').nth(1).click();
    await page.fill('#pass',gate.password);
    await page.click('#connect button');
    await page.waitForFunction(()=>document.getElementById('state').textContent.includes('拒绝访问'));
    for(const i of [1,0]){
      await page.locator('#devices button').nth(i).click();
      if(i)await page.fill('#pass',target.password);
      await page.click('#connect button');
      await page.waitForSelector('#state.live');
      await page.setViewportSize({width:i?390:1000,height:i?720:800});
      await page.keyboard.type(process.platform==='win32'?"Write-Output ('browser-'+'works')":"printf 'browser-%s\\n' 'works'");
      await page.keyboard.press('Enter');
      await page.waitForFunction(()=>{
        const buffer=active.term.buffer.active;
        for(let i=0;i<buffer.length;i++)if(buffer.getLine(i).translateToString().includes('browser-works'))return true;
        return false;
      });
      assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1));
      if(i)await page.click('#stop');
    }
    await page.click('#open-settings');
    await page.waitForSelector('#settings[open]');
    await measure();
    if(process.env.LITELINK_SCREENSHOTS) await page.screenshot({path:'.tools/desktop.jpg'});
    assert(await page.locator('#state.live').count());
    await page.click('[data-page=security]');
    const replacement=token();
    const oldCookie=(await ctx.cookies()).find(c=>c.name==='__Host-litelink');
    await page.fill('#current',gate.password);
    await page.fill('#new-password',replacement);
    await page.fill('#confirm-password',replacement);
    await page.click('#change-password button');
    await page.waitForSelector('#login:visible');
    assert.equal((await ctx.request.get(gate.url+'settings',{headers:{Cookie:oldCookie.name+'='+oldCookie.value}})).status(),401);
    const after=JSON.parse(fs.readFileSync(path.join(gate.dir,'device.json')));
    assert.equal(after.hash,pbkdf2Sync(replacement,after.salt,600000,32,'sha256').toString('base64url'));
    assert(!JSON.stringify(after).includes(replacement));
    await page.fill('#password',gate.password);
    await page.click('#login button');
    await page.waitForFunction(()=>document.getElementById('error').textContent.includes('无法登录'));
    await page.fill('#password',replacement);
    await page.click('#login button');
    await page.waitForSelector('#open-settings');
    const cookie=(await ctx.cookies()).find(c=>c.name==='__Host-litelink');
    assert(cookie.httpOnly && cookie.secure);
    await page.click('#logout');
    await page.waitForSelector('#login:visible');
    assert.equal((await ctx.request.get(gate.url+'settings',{headers:{Cookie:cookie.name+'='+cookie.value}})).status(),401);
    console.log('PASS: settings, peer CRUD, password rotation, revocation, origin, wrong pin, remote auth, local & remote PTY, resize, logout');
  }finally{
    await browser?.close();
    await Promise.all(children.map(p=>new Promise(done=>{
      if(p.exitCode!=null||p.signalCode!=null)return done();
      p.once('exit',done);p.kill();
    })));
    fs.rmSync(tmp,{recursive:true,force:true});
  }
}
run().catch(e=>{console.error(e);process.exitCode=1});
