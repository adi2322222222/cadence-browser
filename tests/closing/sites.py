"""Twelve websites on this computer, each with big pictures, fonts, text and scripts."""
import http.server, io, random, sys, threading
from PIL import Image
PORT = 8790
FONTS = [open(path, 'rb').read() for path in sys.argv[1:]]
def picture(seed):
    rng = random.Random(seed)
    small = Image.new('RGB', (60, 40))
    small.putdata([tuple(rng.randrange(256) for _ in range(3)) for _ in range(2400)])
    out = io.BytesIO()
    small.resize((1200, 800), Image.BICUBIC).save(out, 'JPEG', quality=85)
    return out.getvalue()
PICTURES = {}
WORDS = 'wren hedge garden winter river stone letter quiet morning travel market paper window light'.split()
def page(site):
    rng = random.Random(site)
    faces = ''.join(f'@font-face{{font-family:F{n};src:url(/font/{n})}}' for n in range(len(FONTS)))
    parts = []
    for n in range(25):
        text = ' '.join(rng.choice(WORDS) for _ in range(300))
        parts.append(f'<h2 style="font-family:F{n % max(1, len(FONTS))}">Part {n}</h2><img src="/picture/{n}" width=600 height=400><p>{text}</p>')
    script = "let all=[];for(let i=0;i<200000;i++)all.push({i,name:'n'+i});let y=0;const go=()=>{scrollTo(0,y+=700);if(y<16000)setTimeout(go,60);else fetch('/ready')};onload=go"
    return f'<!DOCTYPE html><meta charset=utf-8><title>site {site}</title><style>{faces}body{{font:16px/1.5 sans-serif;width:700px;margin:auto}}</style>{"".join(parts)}<script>{script}</script>'.encode()
class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *_): pass
    def do_GET(self):
        site = int(self.server.server_address[0].split('.')[-1])
        kind, body = 'text/html', b''
        if self.path.startswith('/picture/'):
            key = site * 1000 + int(self.path.split('/')[-1])
            if key not in PICTURES: PICTURES[key] = picture(key)
            kind, body = 'image/jpeg', PICTURES[key]
        elif self.path.startswith('/font/'): kind, body = 'font/ttf', FONTS[int(self.path.split('/')[-1])]
        elif self.path == '/ready': print('ready', site, flush=True)
        elif self.path == '/': body = page(site)
        elif self.path == '/small': body = b'<!DOCTYPE html><title>small</title><p>A small page.'
        self.send_response(200)
        for name, value in (('Content-Type', kind), ('Cache-Control', 'max-age=3600'), ('Content-Length', str(len(body)))): self.send_header(name, value)
        self.end_headers(); self.wfile.write(body)
for site in range(1, 13):
    for n in range(25): PICTURES[site * 1000 + n] = picture(site * 1000 + n)
    threading.Thread(target=http.server.ThreadingHTTPServer((f'127.0.0.{site}', PORT), Site).serve_forever, daemon=True).start()
print('up', flush=True)
threading.Event().wait()
