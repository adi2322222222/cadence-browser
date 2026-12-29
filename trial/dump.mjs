// Prints the first pieces of the films that a page loaded, so that they can be played here again.
import fs from 'fs'; import { execSync } from 'child_process';
let left = 7e6; const seen = new Set();
for (const n of process.argv.slice(2)) {
  if (!fs.existsSync(`out/${n}.txt`)) continue;
  const all = fs.readFileSync(`out/${n}.txt`, 'utf8').split('\n').filter(Boolean);
  let k = 0;
  for (const u of all) {
    if (seen.has(u) || !/m3u8|\.mpd|\.m4s|\.ts(\?|$)|segment|init|\.mp4|\.webm|playlist|chunk.*(mp4|ts)/.test(u) || /\.(js|css|jpg|png|webp)(\?|$)/.test(u)) continue;
    seen.add(u); if (left < 0) break;
    try { const r = await fetch(u); const d = Buffer.from(await r.arrayBuffer()); console.log(`FILE ${n}-${k} ${r.status} ${d.length} ${u}`);
      if (d.length < 3e6) { left -= d.length; const t = d.toString('base64'); for (let i = 0; i < t.length; i += 8000) console.log(`DATA ${n}-${k} ${t.slice(i, i + 8000)}`); } } catch (e) { console.log('FAILED', u, e.message); }
    k++;
  }
}
if (process.argv.includes('0')) {
  execSync('npm install --no-save --silent playwright-core'); const { chromium } = await import('playwright-core');
  const b = await chromium.launch({ channel: 'chrome' }); const p = await b.newPage();
  p.on('request', r => { if (/vimeocdn.com\/exp|vod-adaptive/.test(r.url())) console.log('CHROME', r.url().slice(0, 900)); });
  p.on('console', m => console.log('CHROME says', m.text().slice(0, 300)));
  await p.goto('https://player.vimeo.com/video/76979871'); await p.waitForTimeout(6000); await p.mouse.click(400, 300); await p.waitForTimeout(6000);
  console.log('CHROME', await p.evaluate(() => JSON.stringify([...document.querySelectorAll('video')].map(v => [v.currentSrc, v.readyState, v.currentTime, v.error?.message, v.videoWidth, !!v.mediaKeys]))));
  await b.close();
}
process.exit(0);
