"""rows.py OUT SEED...: sheets of small shapes for the questions pens.py left open, white on black, one icon a sheet. Our own drawings alone.
With no seed the learning sheets, else for each seed three to keep unopened: random lines, filled rectangles, bevelled corners.
Lines are 3 (or 5) high in rows 5 (or 7) apart, on whole pixels: whatever column an end is in, one of its two corners has a 2x2 block that shows a soft edge."""
import sys,os,json,random
out=sys.argv[1]
def num(v): return f'{v:.3f}'.rstrip('0').rstrip('.')
def sheet(name,shapes,corner=(0,0)):
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets')
    frame=[f'<rect x="{corner[0]}" y="{corner[1]}" width="2" height="2" fill="#FFFFFF"/>','<rect x="1020" y="1020" width="2" height="2" fill="#FFFFFF"/>']
    open(d+'/Assets/l0.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(frame+shapes)+'</svg>\n')
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':[{'image-name':'l0.svg','name':'l0','glass':False}],'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
def lines(L,pen=3,turn=False,back=False,top=66):
    e=[]
    for i,(a,l) in enumerate(L):
        c=top+i*(pen+2)+pen/2; a,b=(a+l,a) if back else (a,a+l)
        e.append(f'<path d="M{num(c)} {a}V{b}"' if turn else f'<path d="M{a} {num(c)}H{b}"'); e[-1]+=f' stroke="#FFFFFF" stroke-width="{pen}"/>'
    return e
N=185
def some(R,lo,hi,most): return [(a,R.randrange(3,min(most,1000-a))) for a in (R.randrange(lo,hi) for _ in range(N))]
def cells(R,f): return [f(66+63*c,66+63*r) for r in range(15) for c in range(15)]
def part(R,v): return v+R.choice([0,0,.5,.25,R.randrange(1000)/1000])
def fills(R):
    def one(x,y):
        whole=R.random()<.4; q=(lambda v:v) if whole else (lambda v:part(R,v)); w=q(R.randrange(4,48)); h=w if R.random()<.35 else q(R.randrange(4,48)); a,b=q(x+R.randrange(6)),q(y+R.randrange(6))
        return f'<rect x="{num(a)}" y="{num(b)}" width="{num(w)}" height="{num(h)}" fill="#FFFFFF"/>' if R.random()<.75 else f'<path d="M{num(a)} {num(b)}H{num(a+w)}V{num(b+h)}H{num(a)}Z" fill="#FFFFFF"/>'
    return cells(R,one)
def bevels(R):
    def one(x,y):
        p=lambda v:part(R,v); w=p(R.randrange(3,14)); a,b,c,d=p(x+10),p(y+10),p(x+R.randrange(26,46)),p(y+R.randrange(26,46))
        if R.random()<.5: a,c=c,a
        if R.random()<.5: b,d=d,b
        return f'<path d="M{num(a)} {num(b)}H{num(c)}V{num(d)}" stroke="#FFFFFF" stroke-width="{num(w)}" stroke-linejoin="{R.choice(["bevel","bevel","bevel","miter"])}"/>'
    return cells(R,one)
if len(sys.argv)<3:
    R=random.Random(4711); near=some(R,2,128,300)
    sheet('R0',lines([(72,l+3) for l in range(N)])); sheet('R1',lines([(95,l+3) for l in range(N)])); sheet('R2',lines([(2+i%126,67) for i in range(N)]))
    sheet('R3',lines(near)); sheet('R4',lines(near),(57,43)); sheet('R5',lines(near,turn=True)); sheet('R6',lines(near,back=True)); sheet('R7',lines(near[:130],pen=5)); sheet('R8',lines(some(R,64,128,300)))
    sheet('R9',lines(some(R,128,900,900))); sheet('RF0',fills(R)); sheet('RF1',fills(R)); sheet('RB0',bevels(R))
for s in sys.argv[2:]:
    R=random.Random(int(s)); sheet(f'R{s}L',lines(some(R,2,128,300)),(R.randrange(60),R.randrange(60))); sheet(f'R{s}F',fills(R),(R.randrange(60),R.randrange(60))); sheet(f'R{s}B',bevels(R),(R.randrange(60),R.randrange(60)))
