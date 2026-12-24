import os
WWW=os.path.dirname(os.path.abspath(__file__))
import threading
EV=threading.Event()
import http.server,sys,urllib.parse,os,time
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def __init__(s,*a,**k): super().__init__(*a,directory=WWW,**k)
    def log_message(s,*a): pass
    def do_GET(s):
        u=urllib.parse.urlparse(s.path)
        if u.path=='/s': s.wfile.write(b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nCache-Control: no-store\r\n\r\nok'); return
        if u.path=='/hold':
            EV.wait(45); EV.clear(); s.send_response(204); s.send_header('Content-Length','0'); s.end_headers(); return
        if u.path=='/c':
            s.send_response(200); s.send_header('Content-Length','10000000'); s.send_header('Content-Type','image/x-test'); s.send_header('Cache-Control','public, max-age=3600'); s.end_headers(); s.wfile.write(bytes(10000000)); return
        if u.path=='/big':
            n=int(urllib.parse.parse_qs(u.query)['n'][0]); s.send_response(200); s.send_header('Content-Length',str(n)); s.send_header('Content-Type','application/octet-stream'); s.send_header('Cache-Control','no-store'); s.end_headers(); c=bytes(262144)
            while n>0: k=min(n,len(c)); s.wfile.write(c[:k]); n-=k
            return
        super().do_GET()
    def do_POST(s):
        d=s.rfile.read(int(s.headers['Content-Length'])).decode(); print(time.strftime('%H:%M:%S'),d,flush=True); s.send_response(200); s.send_header('Content-Length','0'); s.end_headers(); EV.set()
http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
