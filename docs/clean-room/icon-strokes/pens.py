"""pens.py SEED OUT N [any]: icons of strokes in a 6 by 6 grid, white on black (or in random colours): lines both ways and both directions, with butt and square ends,
two-piece lines, rectangles as <rect>, as paths and as polygons, places, lengths and pens odd and even, whole and not. Our own drawings alone."""
import sys,os,json,random
seed,out,n=int(sys.argv[1]),sys.argv[2],int(sys.argv[3]); colours=len(sys.argv)>4; R=random.Random(seed)
def num(v): return f'{v:.3f}'.rstrip('0').rstrip('.')
def shape(cx,cy,whole):
    q=(lambda v:v) if whole else (lambda v:v+R.choice([0,.5,.25,.125,R.randrange(1000)/1000]))
    x,y=q(cx+R.randrange(20,36)),q(cy+R.randrange(20,36)); l,m=q(R.randrange(40,76)),q(R.randrange(40,76)); w=q(R.randrange(4,34)); cap=R.choice(['','',' stroke-linecap="square"'])
    k=R.choice(['h','h','h','v','v','v','two','two','rect','rect','path','poly','turn'])
    s=f' stroke-width="{num(w)}"'; x2,y2=x+l,y+m
    if k=='h': a,b=R.sample([x,x2],2); g=R.choice([f'<path d="M{num(a)} {num(y+30)}H{num(b)}"',f'<line x1="{num(a)}" y1="{num(y+30)}" x2="{num(b)}" y2="{num(y+30)}"']); s+=cap
    elif k=='v': a,b=R.sample([y,y2],2); g=R.choice([f'<path d="M{num(x+30)} {num(a)}V{num(b)}"',f'<line x1="{num(x+30)}" y1="{num(a)}" x2="{num(x+30)}" y2="{num(b)}"']); s+=cap
    elif k=='two': g=f'<path d="M{num(x)} {num(y)}H{num(x2)}V{num(y2)}"'; s+=cap+R.choice(['',' stroke-linejoin="bevel"'])
    elif k=='rect': g=f'<rect x="{num(x)}" y="{num(y)}" width="{num(l)}" height="{num(m)}"'
    elif k=='path': g=f'<path d="M{num(x)} {num(y)}H{num(x2)}V{num(y2)}H{num(x)}Z"'
    elif k=='poly': g=f'<polygon points="{num(x)},{num(y)} {num(x2)},{num(y)} {num(x2)},{num(y2)} {num(x)},{num(y2)}"'
    else: g=f'<path d="M{num(x)} {num(y)}L{num(x2)} {num(y2)}"'; s+=cap
    c='#FFFFFF' if not colours else '#%02X%02X%02X'%tuple(R.randrange(256) for _ in 'rgb')
    return f'{g} stroke="{c}"{s}/>'
for i in range(n):
    d=f'{out}/P{seed}x{i}/Icon.icon'; os.makedirs(d+'/Assets'); whole=i%4!=3; e=[]; ox,oy=(R.randrange(60,76),R.randrange(60,76))
    # the layer's bounds: set by two filled squares, or in every third icon by the strokes themselves
    frame=i%3!=2
    for r in range(6):
        for c in range(6):
            if frame and (r,c)==(0,0): e.append(f'<rect x="{ox}" y="{oy}" width="40" height="40" fill="#FFFFFF"/>'); continue
            if frame and (r,c)==(5,5): e.append(f'<rect x="{ox+840+R.randrange(20)}" y="{oy+840+R.randrange(20)}" width="30" height="30" fill="#FFFFFF"/>'); continue
            e.append(shape(ox+146*c,oy+146*r,whole))
    open(d+'/Assets/l0.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(e)+'</svg>\n')
    bg='srgb:0.00000,0.00000,0.00000,1.00000' if not colours else 'srgb:%.5f,%.5f,%.5f,1.00000'%tuple(R.random() for _ in 'rgb')
    json.dump({'fill':{'solid':bg},'groups':[{'layers':[{'image-name':'l0.svg','name':'l0','glass':False}],'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
