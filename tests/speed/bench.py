import json, os, re, subprocess, sys, time
import psutil
from mcp import MCP
PORT = 8770
HERE = os.path.dirname(os.path.abspath(__file__))
LOG = os.path.join(HERE, 'server.log')
BASE, NEW, LTO = [os.path.abspath(p) for p in sys.argv[1:4]]
FAST = {'TRY_FAST': '127.0.0.1 browserbench.org bing.com duckduckgo.com github.com bbc.com wikipedia.org digi24.ro python.org'}
SITES = ['https://en.wikipedia.org/wiki/Bucharest', 'https://github.com/servo/servo', 'https://www.bbc.com/news', 'https://www.digi24.ro/', 'https://www.bing.com/search?q=garden+chairs']
server = subprocess.Popen([sys.executable, os.path.join(HERE, 'server.py'), str(PORT)], stdout=open(LOG, 'w'))
time.sleep(1)
say = lambda *a: print(*a, flush=True)
def lines(): return open(LOG).read().splitlines()
def tab(t): return t.split('Tab: ')[1].split()[0]
def mb(p):
    try: return round(p.memory_info().private / 1e6)
    except Exception: return 0
class Run:
    def __init__(s, exe, env): s.m = MCP(exe, env); s.p = psutil.Process(s.m.p.pid)
    def __enter__(s): return s
    def __exit__(s, *a): s.m.close()
    def main(s): return mb(s.p)
    def pages(s): return [mb(c) for c in s.p.children()]
    def cpu(s): return sum(s.p.cpu_times()[:2]), sum(sum(c.cpu_times()[:2]) for c in s.p.children())
def scripts(name, exe, env={}):
    n = len(lines()); 
    subprocess.run([exe, '--check', f'http://127.0.0.1:{PORT}/bench2.html'], env={**os.environ, **env}, capture_output=True, timeout=100)
    r = json.loads(lines()[n].split(' ', 1)[1]) if len(lines()) > n else {}
    r.pop('ua', None); say('SCRIPTS', name, json.dumps(r))
def speedometer(name, exe, env={}):
    with Run(exe, env) as r:
        s = time.time(); t = tab(r.m.call('open_page', address='https://browserbench.org/Speedometer3.1/?iterationCount=1&startAutomatically=true')[1])
        peak = 0; score = None
        while time.time() - s < 150:
            x = r.m.call('wait_for', tab=t, text='Score', seconds=5)[1]; peak = max([peak] + r.pages())
            f = re.search(r'Score\s+([\d.]+)', x)
            if f: score = f[1]; break
        say('SPEEDOMETER', name, 'score', score, 'seconds', round(time.time() - s), 'page peak MB', peak, 'browser MB', r.main())
def cache(name, exe, env={}):
    with Run(exe, env) as r:
        r.m.call('open_page', address=f'http://127.0.0.1:{PORT}/t.html'); a = r.main()
        t = tab(r.m.call('open_page', address=f'http://127.0.0.1:{PORT}/cache.html')[1])
        ok = 'ALLDONE' in r.m.call('wait_for', tab=t, text='ALLDONE', seconds=30)[1]; b = r.main()
        r.m.call('close_tab', tab=t); time.sleep(5); say('CACHE', name, 'done', ok, 'before', a, 'after', b, 'closed', r.main())
def downloads(name, exe, env={}):
    with Run(exe, env) as r:
        t = tab(r.m.call('open_page', address=f'http://127.0.0.1:{PORT}/dl.html')[1])
        x = r.m.call('wait_for', tab=t, text='ALLDONE', seconds=30)[1]; a = r.pages(); time.sleep(8)
        say('DOWNLOADS', name, re.findall(r'ALLDONE [^\n]*', x)[-1:], 'pages', a, 'after 8 s', r.pages(), 'browser', r.main())
def groups(place):
    out = {}
    for l in open(place):
        pid, size, kind, path = l.split(' ', 3)
        key = (pid, kind, '/'.join(path.strip().split('/')[:3])); out[key] = out.get(key, 0) + int(size)
    return sorted(out.items(), key=lambda x: -x[1])[:28]
def sites(name, exe, env={}, report=False):
    place = os.path.join(HERE, 'report.txt'); env = {**env, 'TRY_REPORT': place}
    def ask(when):
        if not report: return
        if os.path.exists(place): os.remove(place)
        open(place + '.ask', 'w').close(); t = time.time()
        while time.time() - t < 15 and not os.path.exists(place):
            r.m.call('read_page', tab=first); time.sleep(.5)
        time.sleep(1)
        if os.path.exists(place):
            say('REPORT', name, when, 'browser is', r.p.pid)
            for (pid, kind, path), size in groups(place): say('   %8.1f MB %s %s %s' % (size / 1e6, pid, kind, path))
    with Run(exe, env) as r:
        first = tab(r.m.call('open_page', address=f'http://127.0.0.1:{PORT}/t.html')[1]); start = r.main(); tabs = []; c = r.cpu(); took = []
        for u in SITES:
            d, x = r.m.call('open_page', address=u); took.append(round(d, 1)); tabs.append(tab(x)); time.sleep(2)
        time.sleep(4); e = r.cpu(); m, p = r.main(), r.pages(); ask('open')
        for t in tabs: r.m.call('close_tab', tab=t)
        time.sleep(6); say('SITES', name, 'took', took, 'browser', start, '->', m, 'pages', sum(p), p, 'closed', r.main(), 'cpu browser %.1f pages %.1f' % (e[0] - c[0], e[1] - c[1])); ask('closed')
GC = {'gc tight': dict(TRY_GC_MAX='150', TRY_GC_MIN='120', TRY_GC_LOW='120'), 'gc compact': dict(TRY_GC_COMPACT='1'), 'gc malloc 16': dict(TRY_GC_MALLOC='16', TRY_GC_MAX='150', TRY_GC_MIN='120')}
jobs = []
for i in (1, 2):
    jobs += [(scripts, 'base', BASE), (scripts, 'new', NEW), (scripts, 'new fast', NEW, FAST), (scripts, 'lto', LTO), (scripts, 'lto fast', LTO, FAST)]
    jobs += [(speedometer, 'base', BASE), (speedometer, 'new fast', NEW, FAST), (speedometer, 'lto', LTO), (speedometer, 'lto fast', LTO, FAST)]
    jobs += [(sites, 'base', BASE), (sites, 'new', NEW), (sites, 'new fast', NEW, FAST), (sites, 'lto fast', LTO, FAST)]
jobs += [(cache, 'base', BASE), (cache, 'new', NEW), (downloads, 'base', BASE), (downloads, 'new', NEW), (downloads, 'new fast', NEW, FAST)]
for n, e in GC.items(): jobs += [(downloads, n, NEW, e), (speedometer, n, NEW, e), (speedometer, n + ' fast', NEW, {**e, **FAST})]
jobs += [(sites, 'report', NEW, {}, True)]
try:
    for f, *a in jobs:
        try: f(*a)
        except Exception as e: say('FAILED', f.__name__, a[0], repr(e)[:200])
finally: server.kill()
