(() => {
  const want = ['display','position','width','height','min-height','max-height','aspect-ratio','grid-template-columns','grid-template-rows','grid-row','grid-column','overflow-x','container-type','contain','inset','object-fit','transform','margin-top','flex','align-items','align-self'];
  const say = e => { const r = e.getBoundingClientRect(), s = getComputedStyle(e);
    return e.tagName.toLowerCase() + '.' + String(e.getAttribute('class')||'').slice(0,160) + ' [' + [r.left, r.top + scrollY, r.width, r.height].map(Math.round).join(' ') + '] ' +
      want.map(n => [n, s.getPropertyValue(n)]).filter(([n,v]) => v && !['auto','none','normal','visible','static','0px','auto auto','0 1 auto','auto / auto'].includes(v)).map(([n,v]) => n + ':' + v).join('; '); };
  const out = ['page ' + innerWidth + 'x' + innerHeight + ' high ' + document.documentElement.scrollHeight];
  const find = t => [...document.querySelectorAll('h1,h2,h3,h4,a,button,span,p')].filter(e => e.textContent.trim().startsWith(t));
  for (const t of ['More ways to use GitHub','See plans and pricing','Explore Actions']) {
    const all = find(t); out.push('=== ' + t + ' x' + all.length);
    for (let e = all[all.length - 1], n = 0; e && n < 14; e = e.parentElement, n++) out.push(say(e));
  }
  const h = find('More ways to use GitHub')[0]; let s = h; while (s && s.tagName !== 'SECTION' && s.parentElement && s.parentElement.children.length < 3) s = s.parentElement;
  const tree = (e, d) => { if (d > 11 || out.length > 260) return; out.push(' '.repeat(d) + say(e)); for (const c of e.children) if (!['SCRIPT','STYLE'].includes(c.tagName)) tree(c, d + 1); };
  if (s) { const p = s.previousElementSibling; out.push('=== before'); if (p) tree(p, 0); }
  return out.join('\n');
})()
