import ctypes, glob, http.server, json, os, subprocess, sys, tempfile, threading, time
from ctypes import wintypes
user = ctypes.windll.user32
user.SetProcessDPIAware()
heard = []
PAGE = """<title>%s</title><style>body{height:5000px}button,input{position:fixed;left:0;width:100%%;height:50%%;border:0}button{top:0}input{top:50%%}</style>
<button>Press</button><input><script>const say = what => fetch('/%s/' + what);
onscroll = () => say('scrolled' + scrollY); addEventListener('wheel', e => say('wheel' + e.deltaY));
addEventListener('mousemove', e => say('move' + e.clientX + ',' + e.clientY));
addEventListener('click', e => say('click')); addEventListener('input', e => say('input' + e.target.value))</script>"""
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path[1:]
        body = (PAGE % (name, name) if name in ('mine', 'theirs') else '').encode()
        if '/' in name: heard.append(name)
        self.send_response(200); self.send_header('Content-Type', 'text/html'); self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
site = f'http://127.0.0.1:{server.server_port}/'
exe = [f for f in glob.glob('program/**/hedgewren.exe', recursive=True)][0]
print(exe)
folder = tempfile.mkdtemp()
env = dict(os.environ, HEDGEWREN_FOLDER=folder, TMP=folder, TEMP=folder)
open(os.path.join(folder, 'agent'), 'w').write(json.dumps({'asks': False, 'home': True}))
window = subprocess.Popen([exe, site + 'mine'], env=env)
while not os.path.exists(os.path.join(folder, 'door')): time.sleep(.1)
time.sleep(4)
handle = None
def each(h, _):
    global handle
    pid = wintypes.DWORD(); user.GetWindowThreadProcessId(h, ctypes.byref(pid))
    if pid.value == window.pid and user.IsWindowVisible(h) and user.GetWindowTextLengthW(h): handle = h
    return True
user.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)(each), 0)
def title():
    text = ctypes.create_unicode_buffer(200); user.GetWindowTextW(wintypes.HWND(handle), text, 200); return text.value
def post(message, what, place):
    if not user.PostMessageW(wintypes.HWND(handle), message, wintypes.WPARAM(what), wintypes.LPARAM(place)): print('refused')
    time.sleep(.15)
def click(x, y):
    for m, w in (0x200, 0), (0x201, 1), (0x202, 0): post(m, w, y << 16 | x)
def tell(what):
    time.sleep(1); seen = list(heard); heard.clear(); print(what, '|', title(), '|', seen[:3], '...', [s for s in seen if 'move' not in s][-6:], flush=True)
def real(x, y, what):
    p = wintypes.POINT(x, y); user.ClientToScreen(wintypes.HWND(handle), ctypes.byref(p)); user.SetCursorPos(p.x, p.y); time.sleep(.3)
    under = user.WindowFromPoint(p); print('under the pointer:', under == handle)
    if what == 'click': user.mouse_event(2, 0, 0, 0, 0); time.sleep(.05); user.mouse_event(4, 0, 0, 0, 0)
    else: user.mouse_event(0x800, 0, 0, -120 & 0xffffffff, 0)
WHEEL = (-120 << 16) & 0xffffffffffffffff
def powershell(name):
    script = """Add-Type -Namespace Native -Name Input -MemberDefinition '
                 [DllImport("user32.dll")] public static extern bool PostMessageW(
                     IntPtr window, uint message, IntPtr what, IntPtr place);'
             $window = (Get-Process -Id %d).MainWindowHandle
             foreach ($message in @(@(522, -7864320, 0),$null)) {
                 if ($null -eq $message) { continue }
                 $sent = [Native.Input]::PostMessageW($window, $message[0], $message[1], $message[2])
                 "$window $($message.Count) $message $sent"
                 if (-not $sent) { throw 'Windows refused' }
                 [Threading.Thread]::Sleep(150)
             }""" % window.pid
    done = subprocess.run(['powershell', '-NoProfile', '-Command', script.replace('"', '\\"') if False else script], capture_output=True, text=True)
    print('PS', done.returncode, done.stdout.strip(), done.stderr.strip()[:400], handle); tell(name + ' powershell wheel')
def rest(x, y):
    p = wintypes.POINT(x, y); user.ClientToScreen(wintypes.HWND(handle), ctypes.byref(p)); user.SetCursorPos(p.x, p.y); time.sleep(.5); heard.clear()
def trial(name):
    for where, x, y in ('page', 600, 300), ('sidebar', 100, 500), ('outside', -30, 300):
        rest(x, y); click(700, 600); post(0x20A, WHEEL, 0); tell(f'{name} pointer rests on {where}: click, wheel')
        rest(x, y); click(700, 600); post(0x200, 0, 600 << 16 | 700); post(0x20A, WHEEL, 0); tell(f'{name} pointer rests on {where}: click, move, wheel')
print(title()); tell('start')
trial('mine')
bridge = subprocess.Popen([exe, '--agent'], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
bridge.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': 'tools/call', 'params': {'name': 'open_page', 'arguments': {'address': site + 'theirs', 'clean': True, 'tab': None}}}) + '\n'); bridge.stdin.flush()
print(bridge.stdout.readline()[:300])
for _ in range(8):
    click(120, 259); time.sleep(1)
    if title() == 'theirs': break
tell('watching')
trial('theirs')
subprocess.run(['taskkill', '/F', '/T', '/PID', str(window.pid)], capture_output=True); bridge.kill()
