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
async function run(){
  let browser;
  try{
    const target=await prepare('office',[]);
    const peer={name:'office',pin:target.pin,address:target.address};
    const gate=await prepare('entry',[peer,{...peer,name:'mismatch',pin:'0'.repeat(64)}]);
    browser=await chromium.launch({executablePath:process.argv[3],headless:true});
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
