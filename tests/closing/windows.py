import os, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
program, what = sys.argv[1:]
fonts = [f'C:/Windows/Fonts/{name}.ttf' for name in ('arial', 'times', 'cour', 'verdana')]
server = subprocess.Popen([sys.executable, here + '/sites.py', *fonts], stdout=subprocess.PIPE)
server.stdout.readline()
five = 'open:local1:8790/,open:local2:8790/,open:local3:8790/,open:local4:8790/,open:local5:8790/'
real = ','.join('open:' + site for site in ('https://en.wikipedia.org/wiki/Bucharest', 'https://github.com/servo/servo', 'https://www.bbc.com/news', 'https://www.digi24.ro/', 'https://www.bing.com/search?q=garden+chairs'))
plans = {
    'local': [f'open:local9:8790/small,{five},close*5,wait:20,cache,pressure,trim,close,trim', f'{five},close*5,wait:20,trim,cache,trim'],
    'parts': [f'open:local9:8790/small,{five},close*5,trim,pressure,trim,cache,trim', f'open:local9:8790/small,{five},close*5,pressure,trim'],
    'rounds': [f'open:local9:8790/small,{five},close*5,{five},close*5,{five},close*5,trim'],
    'real': [f'open:local9:8790/small,{real},close*5,wait:20,trim,cache,pressure,trim,close,trim', f'{real},close*5,wait:20,trim,cache,trim'],
}
for plan in plans[what]:
    print('\n##', plan, flush=True)
    env = {**os.environ, 'SETTLE': '10' if what == 'real' else '7'}
    subprocess.run([sys.executable, here + '/measure.py', program, plan], env=env, timeout=600)
server.kill()
