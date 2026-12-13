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
  fs.writeFileSync(path.join(dir,'device.json'),JSON.stringify({Name:name,Salt:salt,Hash:hash,Peers:peers}));
  execFileSync(bin,['--dir',dir,'new-cert'],{windowsHide:true});
  const pin=new X509Certificate(fs.readFileSync(path.join(dir,'cert.pem'))).fingerprint256.replaceAll(':','').toLowerCase();
  const p=spawn(bin,['-dir',dir,'--listen','127.0.0.1:0','serve'],{cwd:dir,windowsHide:true,stdio:['ignore','pipe','inherit']});
  children.push(p);
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error('startup timeout')),12000);
    p.once('exit',code=>{clearTimeout(timer);reject(Error('exit '+code))});
    p.once('error',reject);
    let s='';
    p.stdout.on('data',bytes=>{
      s+=bytes;
      const hit=s.match(/https:\/\/(127\.0\.0\.1:\d+)\//);
      if(hit){clearTimeout(timer);resolve({password,pin,address:hit[1],url:hit[0]})}
    })
  });
}
async function run(){
  let browser;
  try{
    const target=await prepare('office',null);
    const peer={Name:'office',Pin:target.pin,Address:target.address};
    const gate=await prepare('entry',[peer,{...peer,Name:'mismatch',Pin:'0'.repeat(64)}]);
    browser=await chromium.launch({executablePath:process.argv[3],headless:true});
    const ctx=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width:392,height:780}});
    const page=await ctx.newPage();
    page.setDefaultTimeout(11000);
    page.on('pageerror',err=>console.error(err.message));
    page.on('console',msg=>{if(msg.text().includes('Content Security Policy'))console.error(msg.text())});
    await page.goto(gate.url);
    assert.match(await page.title(),/^LiteLink/);
    assert.equal((await page.locator('.brand').innerText()).trim(),'LiteLink');
    assert.equal((await ctx.request.get(gate.url+'devices')).status(),401);
    assert.equal((await ctx.request.post(gate.url+'login',{data:{password:'invalid'},headers:{Origin:'https://bad.invalid'}})).status(),403);
    await page.fill('#password',gate.password);
    await page.click('#login button');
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
    const cookie=(await ctx.cookies()).find(c=>c.name==='__Host-litelink');
    assert(cookie.httpOnly && cookie.secure);
    await page.click('#logout');
    await page.waitForSelector('#login:visible');
    assert.equal((await ctx.request.get(gate.url+'devices',{headers:{Cookie:cookie.name+'='+cookie.value}})).status(),401);
    console.log('PASS: legacy profile, origin, wrong pin, remote auth, local & remote PTY, resize, logout');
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
