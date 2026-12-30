"""thin.py OUT SEED...: sheets of strokes and shapes up to 3 pixels thin, white on black, one icon a sheet. Our own drawings alone. A sheet has sixteen layers, each with
a scale and a place of its own, in cells of 240 pixels; pens are given on the canvas. Each seed gives: T0 single lines in layers that aren't scaled, T1 single lines in scaled
layers, T2 other strokes (round shapes, rectangles, lines of several segments, curves, dashes, round and square ends) in scaled layers, T3 those in layers that aren't,
T4 thin filled shapes in scaled layers, T5 thin strokes in scaled layers with a fill of their own, half of them cut by the layer's canvas."""
import sys,os,json,random
out=sys.argv[1]
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def sheet(name,layers):
    """each layer: (shapes, (scale, x, y), its fill)"""
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]
    for i,(shapes,p,fill) in enumerate(layers):
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shapes)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False}|({'fill':{'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}} if fill else {})|({} if p==(1,0,0) else {'position':{'scale':p[0],'translation-in-points':[p[1],p[2]]}}))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
SCALES=[.25,.3,.4,.5,.6123,.7,.75,.8,.9,.95,1.1,1.25,1.4,1.7,2,.5]
def cell(R,i,scaled,kinds,fill=False,cut=False):
    """a layer whose shapes fill cell i of the canvas: 8 rows of 8, 28 pixels apart. A small one is moved there, so that its canvas has the cell within it or, cut, ends in it"""
    k=SCALES[i] if scaled else 1; X,Y=36+240*(i%4),36+240*(i//4); half=512*k
    part=R.choice([0,0,.5,.25,.3,.72])
    if k==1: tx,ty=0,0
    elif cut: tx,ty=[(c+R.choice([20,120])+half-512 if R.random()<.5 else c+R.choice([200,120])-half-512)+part for c in(X,Y)]
    else: tx,ty=[(c+112-512 if half<450 else R.randrange(-9,10))+part for c in(X,Y)]
    own=lambda x,y:(512+(x-512-tx)/k,512+(y-512-ty)/k); e=[]
    def pen(): return R.choice([R.randrange(250,1000)/1000,R.randrange(1000,2000)/1000,R.randrange(2000,3000)/1000,R.randrange(2300,2900)/1000,R.choice([.5,1,1.5,2,2.25,2.5,2.75,3])])/k
    snap=lambda v:R.choice([v,v,round(v),round(v*2)/2]); pt=lambda x,y:' '.join(num(snap(v)) for v in own(x,y)); s=lambda w,more='':f'stroke="#FFFFFF" stroke-width="{num(w)}"{more}/>'
    for r in range(8):
        for c in range(8):
            x,y=X+28*c+3,Y+28*r+3; u=lambda a=0,b=22:R.randrange(a*8,b*8+1)/8; kind=R.choice(kinds); w=pen()
            if kind=='upright':
                (a,b)=own(x+u(0,6),y+u(2,20)); l=R.randrange(6,15)/k; a,b,l=snap(a),snap(b),snap(l); e.append(f'<path d="M{num(a)} {num(b)}H{num(a+l)}" '+s(w) if R.random()<.5 else f'<path d="M{num(own(x+u(2,20),0)[0])} {num(own(0,y+u(0,6))[1])}v{num(l)}" '+s(w))
            elif kind=='slanted': e.append(f'<path d="M{pt(x+u(0,8),y+u(0,8))}L{pt(x+u(12,22),y+u(0,22))}" '+s(w,R.choice(['','',' stroke-linecap="round"',' stroke-linecap="square"']) if len(kinds)>2 else ''))
            elif kind=='ellipse': a,b=own(x+11,y+11); q=R.randrange(30,80)/10/k; z=R.choice([q,R.randrange(30,80)/10/k]); e.append(f'<ellipse cx="{num(snap(a))}" cy="{num(snap(b))}" rx="{num(q)}" ry="{num(z)}" '+s(w))
            elif kind=='rect': a,b=own(x+u(2,5),y+u(2,5)); q,z=[R.randrange(50,150)/10/k for _ in'ab']; e.append(f'<rect x="{num(snap(a))}" y="{num(snap(b))}" width="{num(q)}" height="{num(z)}"'+(f' rx="{num(min(q,z)/4)}" ' if R.random()<.5 else ' ')+s(w))
            elif kind=='bent': e.append(f'<path d="M{pt(x+u(0,8),y+u(0,8))}L{pt(x+u(12,20),y+u(0,8))}L{pt(x+u(0,20),y+u(13,20))}{R.choice(["","","Z"])}" '+s(w,R.choice(['',' stroke-linejoin="round" stroke-linecap="round"',' stroke-linejoin="bevel"',' stroke-linecap="square"'])))
            elif kind=='curve': e.append(f'<path d="M{pt(x+u(0,8),y+u(0,8))}C{pt(x+u(),y+u())} {pt(x+u(),y+u())} {pt(x+u(12,22),y+u(12,22))}" '+s(w,R.choice(['',' stroke-linecap="round"']) ))
            elif kind=='dashed': e.append(f'<path d="M{pt(x+u(0,4),y+u(0,20))}L{pt(x+u(16,22),y+u(0,20))}" '+s(w,f' stroke-dasharray="{num(R.choice([3,4,5])/k)} {num(R.choice([2,3])/k)}"'))
            elif kind=='bar': a,b=own(x+u(1,6),y+u(1,6)); q,z=w,R.randrange(40,140)/10/k; q,z=R.choice([(q,z),(z,q)]); e.append(f'<rect x="{num(snap(a))}" y="{num(snap(b))}" width="{num(q)}" height="{num(z)}"'+(f' rx="{num(min(q,z)/R.choice([2,3,4]))}" ' if R.random()<.4 else ' ')+'fill="#FFFFFF"/>')
            elif kind=='sliver': a,b=own(x+11,y+11); q,z=w/2,R.randrange(20,80)/10/k; q,z=R.choice([(q,z),(z,q),(q,q)]); e.append(f'<ellipse cx="{num(snap(a))}" cy="{num(snap(b))}" rx="{num(q)}" ry="{num(z)}" fill="#FFFFFF"/>')
    return e,((k,round(tx,4),round(ty,4)) if k!=1 else (1,0,0)),fill
if __name__=='__main__':
    lines,rest,fills=['upright','slanted'],['slanted','ellipse','rect','bent','curve','dashed'],['bar','sliver']
    for s in sys.argv[2:]:
        R=random.Random(int(s)); n=f'T{s}T'
        for i,(scaled,kinds) in enumerate([(False,lines),(True,lines),(True,rest),(False,rest),(True,fills)]): sheet(n+str(i),[cell(R,j,scaled,kinds) for j in range(16)])
        sheet(n+'5',[cell(R,j,True,lines+rest,True,j%2==1) for j in range(16)])
