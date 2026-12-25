"""Opens and closes tabs in the trial build and prints what each step does to the memory.
measure.py PROGRAM PLAN, where PLAN is a list like: open:site1,open:site2,close*2,trim"""
import json, os, subprocess, sys, tempfile, time
import psutil
PROGRAM, PLAN = os.path.abspath(sys.argv[1]), sys.argv[2]
SETTLE = float(os.environ.get('SETTLE', '5'))
folder = tempfile.mkdtemp(prefix='c')
env = {**os.environ, 'HEDGEWREN_TRY': '1', 'HEDGEWREN_FOLDER': folder + '/remembered', 'TMPDIR': folder, 'TMP': folder, 'TEMP': folder}
if 'local' in PLAN: [env.pop(name, None) for name in ('HTTPS_PROXY', 'https_proxy')]
browser = subprocess.Popen([PROGRAM], stdin=subprocess.PIPE, stderr=open(folder + '/errors', 'w'), env=env)
def order(text): browser.stdin.write((text + '\n').encode()); browser.stdin.flush()
def ask(what):
    file = f'{folder}/{what}-{time.time()}'
    order(f'{what} {file}')
    for _ in range(100):
        time.sleep(.1)
        if os.path.exists(file) and os.path.getsize(file):
            time.sleep(.1); return open(file).read()
    return ''
MB = 1e6
def own(process):
    """What only this process uses, with what the system moved out."""
    try:
        info = process.memory_full_info()
        return info.private if os.name == 'nt' else info.uss
    except psutil.Error: return 0
main = psutil.Process(browser.pid)
def pages(): return [p for p in main.children(recursive=True) if p.is_running() and p.status() != 'zombie']
def show(step):
    others = pages()
    text = ask('heap')
    heap = dict((line.split()[0], int(line.split()[1])) for line in text.splitlines() if not line.startswith('heap'))
    if step.startswith(('start', 'close', 'gpu', 'trim', 'pressure')): print(''.join('      ' + line[:700] + '\n' for line in text.splitlines() if line.startswith('heap-others')), end='')
    report = {}
    try:
        for process in json.loads(ask('report'))['results']:
            if not process['isMainProcess']: continue
            for item in process['reports']:
                name = '/'.join(item['path'][:2])
                if 'smaps' in name or name in ('vsize', 'resident') or name.startswith('system-heap'): continue
                report[name] = report.get(name, 0) + item['size'] / MB
    except ValueError: report = {'no report': 0}
    resident = main.memory_info().rss / MB
    print(f'{step:28} browser {own(main)/MB:6.0f} MB (resident {resident:5.0f}) | {len(others)} pages {sum(map(own, others))/MB:6.0f} MB | ' + ' '.join(f'{k} {v/MB:.0f}' for k, v in heap.items()) + ' | ' + ' '.join(f'{k} {v:.0f}' for k, v in sorted(report.items(), key=lambda x: -x[1]) if v > 1), flush=True)
time.sleep(SETTLE); show('start')
for step in PLAN.split(','):
    if step == 'show': continue
    name, _, count = step.partition('*')
    for _ in range(int(count or 1)):
        what, _, rest = name.partition(':')
        if what == 'open': order('open ' + rest.replace('local', 'http://127.0.0.')); time.sleep(SETTLE)
        elif what == 'wait': time.sleep(float(rest))
        else: order(what); time.sleep(1)
    time.sleep(2); show(step)
print([line.strip() for line in open(folder + '/errors') if line.startswith('trial')])
order('close'); browser.kill()
