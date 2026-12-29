import { spawn } from 'child_process';
const exe = process.argv[2];
const bridge = spawn(exe, ['--agent'], { stdio: ['pipe', 'pipe', 'inherit'] });
let rest = '', id = 0; const waiting = new Map();
bridge.stdout.on('data', d => { rest += d; let i; while ((i = rest.indexOf('\n')) >= 0) { const l = rest.slice(0, i); rest = rest.slice(i + 1); try { const m = JSON.parse(l); waiting.get(m.id)?.(m); } catch {} } });
const ask = (method, params) => new Promise(done => { const n = ++id; const t = setTimeout(() => done({ late: true }), 45000); waiting.set(n, m => { clearTimeout(t); done(m); }); bridge.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
const call = async (name, args) => { const m = await ask('tools/call', { name, arguments: args }); const c = m.result?.content ?? []; return { text: c.filter(x => x.type === 'text').map(x => x.text).join('\n') || JSON.stringify(m).slice(0, 300), picture: c.find(x => x.type === 'image')?.data }; };
const sleep = s => new Promise(r => setTimeout(r, s * 1000));
const shot = async (tab, name) => { const p = await call('take_screenshot', { tab }); console.log(`SHOT ${name} ${p.picture ? '' : p.text.slice(0, 200)}`); if (p.picture) for (let i = 0; i < p.picture.length; i += 8000) console.log(`PICTURE ${name} ${p.picture.slice(i, i + 8000)}`); };
await ask('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'trial', version: '1' } });
for (const [n, address] of ['https://www.youtube.com/watch?v=aqz-KE-bpKQ', 'https://www.tiktok.com/@scout2015/video/6718335390845095173', 'https://www.w3schools.com/html/html5_video.asp'].entries()) {
  const p = await call('open_page', { address, clean: false }); const tab = /Tab: (\w+)/.exec(p.text)?.[1];
  console.log(`==== shell ${address}\n${p.text.slice(0, 1500)}`); await sleep(10); await shot(tab, `shell${n}a`);
  const c = await call('click', { tab, x: 480, y: 330 }); console.log(c.text.slice(0, 600)); await sleep(8); await shot(tab, `shell${n}b`); await sleep(4); await shot(tab, `shell${n}c`);
  const l = await call('page_log', { tab }); console.log(l.text.slice(0, 4000));
}
bridge.kill(); process.exit(0);
