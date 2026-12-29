(() => {
  const all = [...document.querySelectorAll('svg')].filter(s => /3186ff/i.test(s.outerHTML));
  const strip = document.querySelector('.X1pLC');
  const out = ['title ' + document.title, 'drawings with the blue ' + all.length, 'strip ' + !!strip];
  for (const svg of [...new Set(all)].slice(0, 4)) {
    out.push('PARENT ' + svg.parentElement.outerHTML.slice(0, 300), 'SVG ' + svg.outerHTML.slice(0, 20000));
    for (const e of svg.querySelectorAll('*')) {
      const s = getComputedStyle(e);
      const says = ['display', 'width', 'height', 'transform', 'fill', 'stroke', 'filter', 'clipPath', 'maskImage', 'mask', 'backgroundImage', 'opacity']
        .map(n => n + '=' + s[n]).filter(t => !/=(none|auto|undefined|1|)$/.test(t)).join(' ');
      out.push('STYLE ' + e.tagName + ' .' + (e.getAttribute('class') || '') + ' ' + says.slice(0, 600));
    }
  }
  if (!all.length && strip) out.push('STRIP ' + strip.outerHTML.slice(0, 20000));
  return out.join('\n');
})()
