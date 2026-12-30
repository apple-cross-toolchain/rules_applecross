"""blocks.py OUT SEED...: sheets that show where the 2x2 blocks of texels start in a layer of several shapes with a fill of its own. White on black, one icon a sheet, our own
drawings alone. A sheet has 64 layers in cells of 128 pixels. A layer has three thin rings and a rounded rectangle well inside its cell, whose soft edges show the start on both axes, and nearer the upper
left corner one shape (one layer in four: two or three), which reaches furthest. Pens are given on the canvas. Each seed gives: B0 layers that aren't scaled, B1 scaled ones, B2 layers whose own canvas
cuts the shapes on the left or above, B3 those cut on the right or below."""
import sys,os,json,random,math
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
KINDS=['level','upright','slanted','curve','dashed','bent','closed','circle','ellipse','square','rect','rounded','fill rect','fill circle','fill path','fill curve']
SCALES=[.25,.3,.4,.5,.6123,.7,.75,.8,.9,.95,1.1,1.25,1.4,1.7,2,.35]
def layer(R,cell,kinds,scaled,cut):
    X,Y=128*(cell%8),128*(cell//8); k=R.choice(SCALES) if scaled or (cut and R.random()<.8) else 1; half=512*k; part=R.choice([0,0,.5,.25,.3,.72])
    if cut:  # the canvas ends in the cell, on the left, above or both; or on the right, below or both
        at=[c+(R.randrange(14,30) if cut==1 else R.randrange(96,112)) for c in(X,Y)]; w=R.choice([(1,1),(1,0),(0,1)])
        tx,ty=[(a+half-512 if cut==1 else a-half-512)+part if on else (c+64-512 if half<500 else R.randrange(-9,10))+part for a,c,on in zip(at,(X,Y),w)]
    elif k==1: tx=ty=0
    else: tx,ty=[max(c+124-512-half,min(c+4-512+half,R.randrange(-9,10)))+part for c in(X,Y)]
    own=lambda x,y:((x-512-tx)/k+512,(y-512-ty)/k+512); e=[]
    snap=lambda v:R.choice([v,v,v,round(v),round(v*2)/2]); pt=lambda x,y:' '.join(num(snap(v)) for v in own(x,y))
    def shape(kind,x,y,edge):
        w=R.choice([R.randrange(20,100),R.randrange(100,200),R.randrange(200,300),R.randrange(300,800),R.choice([50,100,150,200,250,300,400])])/100
        u=lambda a,b:R.randrange(a*8,b*8+1)/8; join=R.choice(['',' stroke-linejoin="round"',' stroke-linejoin="bevel"']); cap=R.choice(['','',' stroke-linecap="round"',' stroke-linecap="square"'])
        s=f'stroke="#FFFFFF" stroke-width="{num(w/k)}"'; f='fill="#FFFFFF"'; a,b=own(x+u(0,4),y+u(0,4)); a,b=snap(a),snap(b); q,z=[R.randrange(80,260)/10/k for _ in'ab']
        if kind=='level': return f'<path d="M{num(a)} {num(b)}H{num(a+q)}" {s}{cap}/>'
        if kind=='upright': return f'<path d="M{num(a)} {num(b)}V{num(b+q)}" {s}{cap}/>'
        if kind=='slanted': return f'<path d="M{pt(x+u(0,6),y+u(0,6))}L{pt(x+u(8,30),y+u(8,30))}" {s}{cap}/>' if R.random()<.5 else f'<path d="M{pt(x+u(0,6),y+u(8,30))}L{pt(x+u(8,30),y+u(0,6))}" {s}{cap}/>'
        if kind=='curve': return f'<path d="M{pt(x+u(6,20),y+u(6,20))}C{pt(x+u(0,20),y+u(0,20))} {pt(x+u(0,34),y+u(0,8))} {pt(x+u(10,34),y+u(10,34))}" {s}{cap}/>'
        if kind=='dashed': return f'<path d="M{pt(x+u(0,6),y+u(0,20))}L{pt(x+u(16,30),y+u(0,20))}" {s}{cap} stroke-dasharray="{num(R.choice([3,4,5])/k)} {num(R.choice([2,3])/k)}"/>'
        if kind=='bent': return f'<path d="M{pt(x+u(0,20),y+u(12,30))}L{pt(x+u(0,20),y+u(0,8))}L{pt(x+u(12,30),y+u(0,30))}" {s}{cap}{join}/>'
        if kind=='closed': return f'<path d="M{pt(x+u(0,10),y+u(0,10))}L{pt(x+u(14,30),y+u(0,12))}L{pt(x+u(0,30),y+u(16,30))}Z" {s}{join}/>'
        if kind in('circle','ellipse'): z=q if kind=='circle' else z; q,z=q/2,z/2; return f'<ellipse cx="{num(a+q)}" cy="{num(b+z)}" rx="{num(q)}" ry="{num(z)}" {s}/>'
        if kind in('square','rect','rounded'): z=q if kind=='square' else z; r=f' rx="{num(min(q,z)/4)}"' if kind=='rounded' else ''; return f'<rect x="{num(a)}" y="{num(b)}" width="{num(q)}" height="{num(z)}"{r} {s}{join if not r else ""}/>'
        if kind=='fill rect': return f'<rect x="{num(a)}" y="{num(b)}" width="{num(q)}" height="{num(z)}" {f}/>'
        if kind=='fill circle': return f'<circle cx="{num(a+q/2)}" cy="{num(b+q/2)}" r="{num(q/2)}" {f}/>'
        if kind=='fill path': return f'<path d="M{pt(x+u(0,10),y+u(0,10))}L{pt(x+u(14,30),y+u(0,12))}L{pt(x+u(0,30),y+u(16,30))}Z" {f}/>'
        return f'<path d="M{pt(x+u(6,20),y+u(6,20))}C{pt(x+u(0,20),y+u(0,20))} {pt(x+u(0,34),y+u(0,8))} {pt(x+u(10,34),y+u(10,34))}Z" {f}/>'
    kinds=[kinds[cell%16]]+(R.choices(KINDS,k=R.choice([1,2])) if R.random()<.25 else []); e=[shape(q,X+16,Y+16,cut) for q in kinds]
    for x,y in((66,66),(92,68),(68,92)):
        a,b=own(X+x+R.randrange(8)/8,Y+y+R.randrange(8)/8); e.append(f'<circle cx="{num(a)}" cy="{num(b)}" r="{num(R.randrange(50,75)/10/k)}" stroke="#FFFFFF" stroke-width="{num(1/k)}"/>')
    a,b=own(X+86+R.randrange(8)/8,Y+86+R.randrange(8)/8); e.append(f'<rect x="{num(a)}" y="{num(b)}" width="{num(14.4/k)}" height="{num(12.7/k)}" rx="{num(5/k)}" fill="#FFFFFF"/>')
    R.shuffle(e); return e,((k,round(tx,4),round(ty,4)) if (k,tx,ty)!=(1,0,0) else None)
def sheet(out,name,layers):
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]
    for i,(shapes,p) in enumerate(layers):
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shapes)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False,'fill':{'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}}|({'position':{'scale':p[0],'translation-in-points':[p[1],p[2]]}} if p else {}))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
if __name__=='__main__':
    for s in sys.argv[2:]:
        R=random.Random(int(s))
        for i,(scaled,cut) in enumerate([(False,0),(True,0),(False,1),(False,2)]):
            kinds=[k for k in KINDS]; sheet(sys.argv[1],f'B{s}B{i}',[layer(R,c,kinds if c%16 else (R.shuffle(kinds) or kinds),scaled,cut) for c in range(64)])
