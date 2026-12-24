import http.server, json, os, subprocess, sys, tempfile, threading, time, urllib.parse
BIN = os.path.abspath(sys.argv[1])
CDB = r'C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe'
KINDS = {
    'both': lambda n: f"<p><input type=checkbox id=box{n}><label for=box{n}>Topic {n} of <i>many</i></label></p>",
    'boxes': lambda n: f"<p><input type=checkbox id=box{n}>Topic {n} of many</p>",
    'bare': lambda n: "<input type=checkbox>",
    'labels': lambda n: f"<p><label for=box{n}>Topic {n} of many</label></p>",
    'italic': lambda n: f"<p>Topic {n} of <i>many</i></p>",
    'text': lambda n: f"<p>Topic {n} of many</p>",
    'fields': lambda n: f"<p><input id=box{n}></p>",
}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        q = dict(urllib.parse.parse_qsl(urllib.parse.urlparse(s.path).query))
        body = '' if 'kind' not in q else ''.join(map(KINDS[q['kind']], range(int(q['n']))))
        body = ('<!DOCTYPE html><title>x</title>' + body).encode()
        s.send_response(200); s.send_header('content-type', 'text/html')
        s.send_header('content-length', str(len(body))); s.end_headers(); s.wfile.write(body)
    def log_message(*a): pass
srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
threading.Thread(target=srv.serve_forever, daemon=True).start()
folder = tempfile.mkdtemp()
open(folder + '/agent', 'w').write(json.dumps({'asks': False, 'home': True}))
env = dict(os.environ, HEDGEWREN_FOLDER=folder)
log = open('window.log', 'w')
window = subprocess.Popen([BIN], env=env, stderr=log)
while not os.path.exists(folder + '/door'): time.sleep(.1)
bridge = subprocess.Popen([BIN, '--agent'], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf-8', stderr=log)
n = 0
def send(method, params):
    global n
    n += 1
    bridge.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': n, 'method': method, 'params': params}) + '\n'); bridge.stdin.flush()
tab = None
def call(name, **a):
    global tab
    if tab: a['tab'] = tab
    send('tools/call', {'name': name, 'arguments': a})
    r = json.loads(bridge.stdout.readline())['result']; text = r['content'][0]['text']
    if text.startswith('Tab: '): tab = text.split('\n')[0][5:]
    return ('FAILED ' if r['isError'] else '') + text
def processes():
    out = subprocess.run(['powershell', '-NoProfile', '-Command', "Get-CimInstance Win32_Process -Filter \"Name='hedgewren.exe'\" | % { '{0} {1} {2} {3}' -f $_.ProcessId, [math]::Round($_.UserModeTime/1e7,1), [math]::Round($_.KernelModeTime/1e7,1), $_.CommandLine }"], capture_output=True, text=True).stdout
    return [l for l in out.splitlines() if l.strip()]
def look(after, what):
    time.sleep(after)
    ps = processes()
    print(f'--- {after} s into {what}'); [print('   ', p[:130]) for p in ps]
    busy = [p for p in ps if '--content-process' in p]
    for p in sorted(busy, key=lambda p: -float(p.split()[1]))[:1]:
        pid = p.split()[0]
        for i in range(4):
            out = subprocess.run([CDB, '-pv', '-p', pid, '-c', '!runaway;~*k 30;qd'], capture_output=True, text=True, errors='replace', timeout=60).stdout
            open(f'stacks-{what}-{after}-{i}.txt', 'w', encoding='utf-8').write(out)
    sys.stdout.flush()
send('initialize', {'protocolVersion': '2025-11-25', 'capabilities': {}, 'clientInfo': {'name': 'try', 'version': '1'}})
bridge.stdout.readline()
try:
    for case in sys.argv[2:]:
        kind, count = case.split(':')
        watch = None
        if case.endswith(':900') and kind in ('both', 'boxes'):
            watch = threading.Thread(target=look, args=(8, kind)); watch.start()
        t0 = time.time(); r = call('open_page', address=f'http://127.0.0.1:{srv.server_port}/?kind={kind}&n={count}')
        t1 = time.time(); r2 = call('read_page'); t2 = time.time()
        print(case, 'open', round(t1 - t0, 2), 'read', round(t2 - t1, 2), len(r), r[:90] if 'FAILED' in r else '', flush=True)
        if watch: watch.join()
finally:
    bridge.stdin.close(); window.kill()
    subprocess.run(['taskkill', '/F', '/IM', 'hedgewren.exe'], capture_output=True)
