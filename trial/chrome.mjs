import { chromium } from 'playwright-core'; import fs from 'fs';
const b = await chromium.launch({ channel: 'chrome' });
const p = await b.newPage({ viewport: { width: 1186, height: 802 } });
await p.goto('https://github.com/', { waitUntil: 'load' });
for (let i = 0; i < 25; i++) { await p.mouse.wheel(0, 700); await p.waitForTimeout(250); }
fs.writeFileSync('chrome.txt', await p.evaluate(fs.readFileSync('trial/look.js', 'utf8')));
await p.evaluate(() => scrollTo(0, 0)); await p.waitForTimeout(500);
await p.screenshot({ path: 'chrome.png', fullPage: true }); await b.close();
