"""more.py OUT SEED...: sheets of small shapes for what rows.py left open, white on black, one icon a sheet. Our own drawings alone.
Each seed gives one sheet of each kind: S slanted lines, J slanted lines with corners, C circles, ellipses and rounded rectangles, K shapes that a scaled
layer's canvas cuts, N rectangles next to whole pixels, W whole-pixel lines in a scaled layer (W0), a group of two layers (W1) and with other ends or corners (W2)."""
import sys,os,json,random
out=sys.argv[1]
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def sheet(name,*layers):
    """each layer: (shapes, scale, (x, y))"""
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]
    for i,(shapes,scale,by) in enumerate(layers):
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(shapes)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False}|({} if scale==1 and by==(0,0) else {'position':{'scale':scale,'translation-in-points':list(by)}}))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
def part(R,v): return v+R.choice([0,0,.5,.25,R.randrange(1000)/1000])
def cells(f,n=15,step=63): return [f(66+step*c,66+step*r) for r in range(n) for c in range(n)]
def ends(R): return R.choice(['',' stroke-linecap="square"'])
def stroke(d,w,more=''): return f'<path d="{d}" stroke="#FFFFFF" stroke-width="{num(w)}"{more}/>'
def slanted(R):
    def one(big):
        def f(x,y):
            p=lambda v:part(R,v) if R.random()<.5 else v; s=110 if big else 50; w=p(R.randrange(3,30 if big else 12)); m=int(w)//2+4
            a,b,c,d=(p(R.randrange(m,s-m)) for _ in range(4))
            while abs(a-c)<4 or abs(b-d)<4: c,d=p(R.randrange(m,s-m)),p(R.randrange(m,s-m))
            return stroke(f'M{num(x+a)} {num(y+b)}L{num(x+c)} {num(y+d)}',w,ends(R))
        return f
    return cells(one(False))[:120]+cells(one(True),7,126)[28:]
def joined(R):
    def f(x,y):
        p=lambda v:part(R,v) if R.random()<.5 else v; w=p(R.randrange(3,10)); q=[(p(x+R.randrange(10,48)),p(y+R.randrange(10,48)))]
        most=R.choice([3,3,4])
        while len(q)<most:
            n=(p(x+R.randrange(10,48)),p(y+R.randrange(10,48)))
            if abs(n[0]-q[-1][0])+abs(n[1]-q[-1][1])>10: q.append(n)
        return stroke('M'+'L'.join(f'{num(a)} {num(b)}' for a,b in q),w,ends(R)+f' stroke-linejoin="{R.choice(["miter","bevel","round"])}"')
    return cells(f)
def curved(R):
    def f(x,y):
        p=lambda v:part(R,v); pen=R.random()<.4; paint=f'stroke="#FFFFFF" stroke-width="{num(p(R.randrange(2,9)))}"' if pen else 'fill="#FFFFFF"'; k=R.randrange(3)
        if k==0: return f'<circle cx="{num(p(x+26))}" cy="{num(p(y+26))}" r="{num(p(R.randrange(4,20)))}" {paint}/>'
        if k==1: return f'<ellipse cx="{num(p(x+26))}" cy="{num(p(y+26))}" rx="{num(p(R.randrange(4,20)))}" ry="{num(p(R.randrange(4,20)))}" {paint}/>'
        w,h=p(R.randrange(12,40)),p(R.randrange(12,40)); return f'<rect x="{num(p(x+6))}" y="{num(p(y+6))}" width="{num(w)}" height="{num(h)}" rx="{num(min(p(R.randrange(2,14)),w/2,h/2))}" {paint}/>'
    return cells(f)
def cut(R):
    """along the four sides of the layer's canvas, half in and half out"""
    e=[]
    for side in range(4):
        for i in range(14):
            at=70+64*i; w,l=part(R,R.randrange(20,44)),part(R,R.randrange(20,60)); a=part(R,at); b=-part(R,R.randrange(4,16)) if side<2 else 1024-l+part(R,R.randrange(4,16))
            x,y,W,H=(a,b,w,l) if side%2 else (b,a,l,w); k=R.randrange(4)
            if k==0: e.append(f'<rect x="{num(x)}" y="{num(y)}" width="{num(W)}" height="{num(H)}" fill="#FFFFFF"/>')
            elif k==1: e.append(f'<rect x="{num(x)}" y="{num(y)}" width="{num(W)}" height="{num(H)}" stroke="#FFFFFF" stroke-width="{num(part(R,R.randrange(4,12)))}"/>')
            elif k==2: e.append(stroke(f'M{num(x)} {num(y+H/2)}H{num(x+W)}' if side%2==0 else f'M{num(x+W/2)} {num(y)}V{num(y+H)}',part(R,R.randrange(4,20))))
            else: e.append(f'<ellipse cx="{num(x+W/2)}" cy="{num(y+H/2)}" rx="{num(W/2)}" ry="{num(H/2)}" fill="#FFFFFF"/>')
    return e
def near(R):
    def f(x,y):
        o=lambda:R.choice([0,0,1,-1])*R.choice([.001,.002,.003,.004,.005,.006,.008,.01,.015,.02]); a,b=x+R.randrange(4,8)+o(),y+R.randrange(4,8)+o(); w,h=R.randrange(8,44)+o(),R.randrange(8,44)+o()
        return f'<rect x="{num(a)}" y="{num(b)}" width="{num(w)}" height="{num(h)}" fill="#FFFFFF"/>'
    return cells(f)
def whole(R,lo,hi,most,rows,first=66,times=1,more=lambda:''):
    e=[]
    for i in range(rows):
        a=R.randrange(lo,hi); l=R.randrange(3,min(most,1000-a)); e.append(stroke(f'M{num(times*a)} {num(times*(first+5*i+1.5))}H{num(times*(a+l))}',3*times,more()))
    return e
def bent(R):
    def f(x,y):
        w=2*R.randrange(2,8); a,b,c,d=x+R.randrange(8,16),y+R.randrange(8,16),x+R.randrange(28,48),y+R.randrange(28,48)
        if R.random()<.5: a,c=c,a
        return stroke(f'M{a} {b}H{c}V{d}',w,f' stroke-linejoin="{R.choice(["bevel","miter"])}"')
    return cells(f)
for s in sys.argv[2:]:
    R=random.Random(int(s)); one=lambda e:(e,1,(0,0)); n=f'M{s}'
    sheet(n+'S',one(slanted(R))); sheet(n+'J',one(joined(R))); sheet(n+'C',one(curved(R)))
    k=R.choice([.5,.75,.6123,.8437]); sheet(n+'K',(cut(R),k,(R.randrange(-40,40)+R.choice([0,.5,.3]),R.randrange(-40,40))))
    sheet(n+'N',one(near(R)))
    k=R.choice([.5,.25,.75]); sheet(n+'W0',(whole(R,2,80,170,45,5,4) if k==.75 else whole(R,2,60,round(1000*k)-60,round(190*k),4,round(1/k)),k,(0,0)))
    sheet(n+'W1',one(whole(R,2,64,300,90)),one(whole(R,400,520,300,90,first=68)))
    sheet(n+'W2',one([e for i,e in enumerate(bent(R)) if i%15<7]+whole(R,520,600,300,170,more=lambda:' stroke-linecap="square"')))
