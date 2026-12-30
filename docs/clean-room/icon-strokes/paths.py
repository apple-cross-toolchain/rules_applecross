"""paths.py OUT SEED...: sheets of filled paths and of layers their canvas cuts, white on black, one icon a sheet. Our own drawings alone.
Each seed gives: X paths whose rings cross (small ones, and ones large enough to be measured at some of their edges' pixels only), V large paths of straight
and curved edges, U0 to U3 layers cut by their canvas: at one side, by less than a pixel, in a fill of their own, and with curved paths beside a second layer."""
import sys,os,json,random,math
out=sys.argv[1]
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def sheet(name,*layers):
    """each layer: (shapes, scale, (x, y), whether it has a fill of its own)"""
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]
    for i,(shapes,scale,by,own) in enumerate(layers):
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shapes)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False}|({} if scale==1 and by==(0,0) else {'position':{'scale':scale,'translation-in-points':list(by)}})|({'fill':{'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}} if own else {}))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
def ring(R,x,y,s,kind):
    """a closed ring in the square of side s at (x, y)"""
    p=lambda:R.randrange(1000)/1000*s; q=lambda:f'{num(x+p())} {num(y+p())}'
    if kind==0:
        a,b=sorted((p(),p())); c,d=sorted((p(),p())); b,d=max(b,a+s/4),max(d,c+s/4); o=[(a,c),(b,c),(b,d),(a,d)]
        if R.random()<.5: o.reverse()
        return 'M'+'L'.join(f'{num(x+u)} {num(y+v)}' for u,v in o)+'Z'
    if kind==1: return 'M'+'L'.join(q() for _ in range(R.randrange(3,6)))+'Z'
    if kind==2: return f'M{q()}C{q()} {q()} {q()}L{q()}Z'
    r=s*(.3+R.random()*.18); t=R.random()*7; turn=R.choice([2,3]); return 'M'+'L'.join(f'{num(x+s/2+r*math.cos(t+turn*i*2*math.pi/5))} {num(y+s/2+r*math.sin(t+turn*i*2*math.pi/5))}' for i in range(5))+'Z'
def path(R,x,y,s,rings,kinds): return f'<path d="{"".join(ring(R,x,y,s,R.choice(kinds)) for _ in range(rings))}"{R.choice([""," fill-rule=%sevenodd%s"%(chr(34),chr(34))])} fill="#FFFFFF"/>'
def grid(f,n,step): return [f(66+step*c,66+step*r) for r in range(n) for c in range(n)]
def edge(R,sides,over,k):
    """shapes over the given sides (0 top, 1 left, 2 bottom, 3 right) of the layer's canvas by over() pixels of it; k chooses among the kinds"""
    e=[]
    for i in range(14*4):
        side=i//14
        if side not in sides: continue
        at=70+64*(i%14)+R.randrange(1000)/1000; w,l=R.randrange(20,44)+R.choice([0,.5,.25]),R.randrange(20,60)+R.choice([0,.5,.125]); o=over()
        b=-o if side<2 else 1024-l+o; x,y,W,H=(at,b,w,l) if side%2==0 else (b,at,l,w); c=R.choice(k)
        if c=='r': e.append(f'<rect x="{num(x)}" y="{num(y)}" width="{num(W)}" height="{num(H)}" fill="#FFFFFF"/>')
        elif c=='o': e.append(f'<ellipse cx="{num(x+W/2)}" cy="{num(y+H/2)}" rx="{num(W/2)}" ry="{num(H/2)}" fill="#FFFFFF"/>')
        elif c=='c': e.append(f'<rect x="{num(x)}" y="{num(y)}" width="{num(W)}" height="{num(H)}" rx="{num(min(W,H)/R.choice([3,4,6]))}" fill="#FFFFFF"/>')
        elif c=='l': e.append(f'<path d="M{num(x)} {num(y+H/2)}H{num(x+W)}" stroke="#FFFFFF" stroke-width="{num(R.randrange(4,20)/2)}"/>' if side%2 else f'<path d="M{num(x+W/2)} {num(y)}V{num(y+H)}" stroke="#FFFFFF" stroke-width="{num(R.randrange(4,20)/2)}"/>')
        else: e.append(f'<path d="M{num(x)} {num(y+H/3)}C{num(x+W/3)} {num(y)} {num(x+W/2)} {num(y)} {num(x+W)} {num(y+H/2)}L{num(x+W/2)} {num(y+H)}Z" fill="#FFFFFF"/>')
    return e
def inner(R): return [path(R,200+R.randrange(0,500),200+R.randrange(0,500),40,1,[0,1,2]) for _ in range(12)]
for s in sys.argv[2:]:
    R=random.Random(int(s)); n=f'M{s}'; at=lambda:(R.randrange(-40,40)+R.choice([0,.5,.3]),R.randrange(-40,40)+R.choice([0,.25])); size=lambda:R.choice([.5,.75,.6123,.8437,.9])
    sheet(n+'X0',(grid(lambda x,y:path(R,x,y,54,R.choice([1,2,2,3]),[0,0,1,2,3]),15,63),1,(0,0),False)); sheet(n+'X1',(grid(lambda x,y:path(R,x,y,166,R.choice([1,2,2,3]),[0,0,1,2,3]),5,178),1,(0,0),False))
    sheet(n+'V',(grid(lambda x,y:path(R,x,y,168,1,[1,2]),5,178),1,(0,0),False))
    sheet(n+'U0',(edge(R,[R.randrange(4)],lambda:4+R.randrange(12000)/1000,'rocpl')+inner(R),size(),at(),False))
    sheet(n+'U1',(edge(R,[0,1,2,3],lambda:R.randrange(-300,1000)/1000,'rocpl')+inner(R),size(),at(),False))
    sheet(n+'U2',(edge(R,R.sample(range(4),2),lambda:R.choice([4+R.randrange(12000)/1000,R.randrange(1000)/1000]),'rocp')+inner(R),size(),at(),True))
    sheet(n+'U3',(edge(R,[0,1,2,3],lambda:4+R.randrange(12000)/1000,'cp')+inner(R),size(),at(),False),([path(R,420,420,180,1,[1,2])],1,(0,0),False))
