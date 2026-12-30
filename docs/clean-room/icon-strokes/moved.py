"""moved.py OUT SEED...: sheets of small shapes in layers and groups that are moved or scaled, white on black, one icon a sheet. Our own drawings alone.
Each seed gives: M0 a layer moved by whole pixels, M1 by parts of one, M2 so far that its canvas cuts it, M3 a layer scaled, M4 a group moved, M5 a group scaled,
M6 a group and its layer scaled so that they cancel out, M7 two layers of which one is scaled, M8 a layer scaled up."""
import sys,os,json,random
out=sys.argv[1]
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def sheet(name,group,*layers):
    """each layer: (shapes, (scale, x, y))"""
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]; at=lambda p:{} if p==(1,0,0) else {'position':{'scale':p[0],'translation-in-points':[p[1],p[2]]}}
    for i,(shapes,p) in enumerate(layers):
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shapes)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False}|at(p))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}|at(group)],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
def shapes(R,rows,first=66):
    e=[]; p=lambda v:v+R.choice([0,0,.5,.25,R.randrange(1000)/1000]); q=lambda v:num(p(v))
    for r in range(rows):
        for c in range(15):
            x,y=first+63*c,first+63*r; k=R.randrange(6)
            if k==0: e.append(f'<ellipse cx="{q(x+26)}" cy="{q(y+26)}" rx="{q(R.randrange(4,20))}" ry="{q(R.randrange(4,20))}" fill="#FFFFFF"/>')
            elif k==1: e.append(f'<rect x="{q(x+6)}" y="{q(y+6)}" width="{q(R.randrange(12,40))}" height="{q(R.randrange(12,40))}" fill="#FFFFFF"/>')
            elif k==2: w,h=p(R.randrange(12,40)),p(R.randrange(12,40)); e.append(f'<rect x="{q(x+6)}" y="{q(y+6)}" width="{num(w)}" height="{num(h)}" rx="{num(min(w,h)/R.choice([3,4,5]))}" fill="#FFFFFF"/>')
            elif k==3: a,b=x+R.randrange(4,20),y+R.randrange(8,44); e.append(f'<path d="M{a} {b}H{a+R.randrange(8,36)}" stroke="#FFFFFF" stroke-width="{2*R.randrange(1,5)}"/>')
            elif k==4: e.append(f'<path d="M{q(x+R.randrange(8,44))} {q(y+R.randrange(8,20))}L{q(x+R.randrange(8,44))} {q(y+R.randrange(26,44))}" stroke="#FFFFFF" stroke-width="{q(R.randrange(3,10))}"/>')
            else: e.append(f'<path d="M{q(x+R.randrange(6,46))} {q(y+R.randrange(6,46))}L{q(x+R.randrange(6,46))} {q(y+R.randrange(6,46))}L{q(x+R.randrange(6,46))} {q(y+R.randrange(6,46))}Z" fill="#FFFFFF"/>')
    return e
for s in sys.argv[2:]:
    R=random.Random(int(s)); n=f'M{s}'; one=(1,0,0); by=lambda:R.randrange(-30,31); part=lambda:R.randrange(-30,31)+R.choice([.5,.25,.3,.72]); k=lambda:R.choice([.9,.8,.75,.5,.6123,.25])
    sheet(n+'M0',one,(shapes(R,15),(1,by(),by()))); sheet(n+'M1',one,(shapes(R,15),(1,part(),part()))); sheet(n+'M2',one,(shapes(R,15),(1,R.choice([-1,1])*(R.randrange(80,200)+R.choice([0,.5,.3])),R.choice([-1,1])*(R.randrange(80,200)+R.choice([0,.25,.7])))))
    sheet(n+'M3',one,(shapes(R,15),(k(),part(),by()))); sheet(n+'M4',(1,by(),part()),(shapes(R,15),one)); sheet(n+'M5',(k(),by(),part()),(shapes(R,15),one))
    sheet(n+'M6',(.5,0,0),(shapes(R,15),(2,0,0))); sheet(n+'M7',one,(shapes(R,6),(k(),0,-150)),(shapes(R,5,680),one)); sheet(n+'M8',one,(shapes(R,8,300),(R.choice([1.25,1.1,1.4]),by(),part())))
