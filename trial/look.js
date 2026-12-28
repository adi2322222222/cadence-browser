(() => {
  const want = ['display','position','width','height','min-width','max-width','flex','flex-direction','flex-wrap','grid-template-columns','grid-column','justify-content','align-items','box-sizing','padding-left','padding-right','gap','container-type','float','white-space'];
  const say = e => { const r = e.getBoundingClientRect(), s = getComputedStyle(e);
    return e.tagName.toLowerCase() + '.' + String(e.getAttribute('class')||'').slice(0,200) + ' [' + [r.left, r.top + scrollY, r.width, r.height].map(Math.round).join(' ') + '] ' +
      want.map(n => [n, s.getPropertyValue(n)]).filter(([n,v]) => v && !['auto','none','normal','static','0px'].includes(v)).map(([n,v]) => n + ':' + v).join('; '); };
  const out = ['page ' + innerWidth + 'x' + innerHeight];
  const b = [...document.querySelectorAll('button,a')].filter(e => e.textContent.trim() === 'Sign up for GitHub')[0];
  const up = []; for (let e = b; e && e !== document.body && up.length < 9; e = e.parentElement) up.push(e);
  const top = up[up.length - 1];
  const tree = (e, d) => { if (out.length > 200) return; out.push(' '.repeat(d) + say(e)); if (up.includes(e) || d > 5) for (const c of e.children) if (!['SCRIPT','STYLE','svg'].includes(c.tagName)) tree(c, d + 1); };
  if (top) tree(top, 0);
  return out.join('\n');
})()
