"""filled.py OUT SEED...: icons whose layers have a plain fill of their own, for whether Xcode draws such a layer through the rectangle of its bounds too.
Our own drawings alone. Six icons a seed, each with four groups of one layer (F0 to F3) or two of two (F4, F5): glass or flat, translucent or not. The outermost sides
of most shapes lie between pixels."""
import sys,os,json,random
out=sys.argv[1]
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def shape(R,x,y,s):
    """one or two shapes in the square of side s at x, y"""
    p=lambda v:v+R.choice([0,.5,.25,.75,R.randrange(1000)/1000,R.randrange(1000)/1000]); a,b,c,d=p(x+R.randrange(8,60)),p(y+R.randrange(8,60)),p(x+s-R.randrange(9,60)),p(y+s-R.randrange(9,60)); k=R.randrange(6); f=' fill="#FFFFFF"/>'
    mx,my=p((a+c)/2),p((b+d)/2)
    if k==0: return [f'<path d="M{num(a)} {num(b)}H{num(c)}V{num(my)}H{num(mx)}V{num(d)}H{num(a)}Z"'+f]
    if k==1: return [f'<path d="M{num(mx)} {num(b)}L{num(c)} {num(my)}V{num(d)}H{num(a)}V{num(my)}Z"'+f]
    if k==2: r=R.randrange(12,50); return [f'<rect x="{num(a)}" y="{num(b)}" width="{num(c-a)}" height="{num(d-b)}" rx="{r}"'+f]
    if k==3: return [f'<rect x="{num(a)}" y="{num(b)}" width="{num(mx-a-9)}" height="{num(d-b)}"'+f,f'<rect x="{num(mx+9)}" y="{num(my)}" width="{num(c-mx-9)}" height="{num(d-my)}"'+f]
    if k==4: return [f'<path d="M{num(a)} {num(b+40)}C{num(a)} {num(b)} {num(a+20)} {num(b)} {num(a+60)} {num(b)}H{num(c)}V{num(d-40)}C{num(c)} {num(d)} {num(c-20)} {num(d)} {num(c-60)} {num(d)}H{num(a)}Z"'+f]
    return [f'<path d="M{num(a)} {num(b)}H{num(c)}V{num(d)}H{num(a)}Z M{num(a+50)} {num(b+50)}V{num(d-50)}H{num(c-50)}V{num(b+50)}Z"'+f]
for s in sys.argv[2:]:
    R=random.Random(int(s))
    for n in range(6):
        d=f'{out}/M{s}F{n}/Icon.icon'; os.makedirs(d+'/Assets'); G=[]; cells=[(x,y) for x in(120,520) for y in(120,520)]
        for g in range(4 if n<4 else 2):
            L=[]; glass=R.random()<.7
            for l in range(1 if n<4 else 2):
                i=g if n<4 else 2*g+l; open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shape(R,*cells[i],384))+'</svg>\n')
                L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':glass,'fill':{'solid':'srgb:'+','.join(f'{R.randrange(20,100)/100:.5f}' for _ in range(3))+',1.00000'}})
            G.append({'layers':L,'name':f'G{g}','lighting':'individual','shadow':R.choice([{'kind':'none','opacity':0.5},{'kind':'neutral','opacity':0.5}]),'translucency':{'enabled':glass and R.random()<.5,'value':0.5},'specular':R.random()<.5})
        json.dump({'fill':{'solid':'srgb:0.10000,0.10000,0.10000,1.00000'},'groups':G,'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
