import os,subprocess,json,time,threading,queue,sys
class MCP:
    def __init__(s,exe,env=None):
        s.p=subprocess.Popen([exe,'--agent','--allow-local'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,env={**os.environ,**(env or {})}); s.q=queue.Queue(); s.i=0
        threading.Thread(target=lambda:[s.q.put(l) for l in s.p.stdout],daemon=True).start()
        s.rpc('initialize',{'protocolVersion':'2025-06-18','capabilities':{},'clientInfo':{'name':'bench','version':'1'}}); s.send({'jsonrpc':'2.0','method':'notifications/initialized'})
    def send(s,o): s.p.stdin.write((json.dumps(o)+'\n').encode()); s.p.stdin.flush()
    def rpc(s,m,p,to=90):
        s.i+=1; n=s.i; s.send({'jsonrpc':'2.0','id':n,'method':m,'params':p}); e=time.time()+to
        while True:
            o=json.loads(s.q.get(timeout=max(.1,e-time.time())))
            if o.get('id')==n: return o
    def call(s,t,**a):
        b=time.perf_counter(); r=s.rpc('tools/call',{'name':t,'arguments':a}); d=time.perf_counter()-b
        return d,''.join(c.get('text','') for c in r.get('result',{}).get('content',[])) or json.dumps(r)[:300]
    def close(s):
        s.p.stdin.close()
        try: s.p.wait(10)
        except Exception: s.p.kill()
