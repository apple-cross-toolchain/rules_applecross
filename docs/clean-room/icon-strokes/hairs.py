"""hairs.py OUT SEED...: icons whose shapes pass whole pixels by a hair, for the bounds Xcode counts a layer's image from: the noise in its gradient starts at that image's corner.
Our own drawings alone. Six icons a seed, each with four groups of one layer in a gradient of its own; a blob through four points on whole pixels, its curves (SVG arcs or
cubics, absolute or relative) passing them by 1e-7 to 3e-2 of a pixel, or by none."""
import sys,os,json,random,math
out=sys.argv[1]
def num(v,n=7): return f'{v:.{n}f}'.rstrip('0').rstrip('.')
def past_arc(a,r):
    """how far a quarter between two points a apart on each axis passes them at radius r: its centre lies on the diagonal"""
    k=math.sqrt(r*r-a*a/2); c=(a/2+k/math.sqrt(2)); return c*0+r-c
def past_cubic(a,k,d):
    """how far the cubic from (0, a) by (-d, a-k), (a-k, -d) to (a, 0) passes 0"""
    return -min((3*(1-t)**2*t*-d+3*(1-t)*t*t*(a-k)+t**3*a) for t in (i/20000 for i in range(4000)))
def solve(f,lo,hi,e):
    for _ in range(60):
        m=(lo+hi)/2
        if (f(m)>e)==(f(hi)>e): hi=m
        else: lo=m
    return (lo+hi)/2
def blob(R,x,y,s):
    a=R.randrange(60,150); X,Y=x+R.randrange(20,384-2*a-19),y+R.randrange(20,384-2*a-19); mx,my,X2,Y2=X+a,Y+a,X+2*a,Y+2*a; e=0 if R.random()<.15 else 10**R.uniform(-7,-1.5); rel=R.random()<.5
    P=[(mx,Y),(X2,my),(mx,Y2),(X,my)]; q=lambda p,b:(p[0]-b[0],p[1]-b[1]) if rel else p; w=lambda p,b:' '.join(num(v) for v in q(p,b)); t=f'M{mx} {Y}'
    if R.random()<.5:
        r=a if e==0 else solve(lambda r:past_arc(a,r),a*.8,a,e)
        for i in range(4): t+=f'{"a" if rel else "A"}{num(r)} {num(r)} 0 0 1 {w(P[(i+1)%4],P[i])}'
    else:
        k=a*.5522847; d=0 if e==0 else solve(lambda d:past_cubic(a,k,d),0,8,e); o=[(1,0),(0,1),(-1,0),(0,-1)]
        for i in range(4):
            p,n,u,v=P[i],P[(i+1)%4],o[i],o[(i+1)%4]; c1=(p[0]+u[0]*k-v[0]*d,p[1]+u[1]*k-v[1]*d); c2=(n[0]-v[0]*k+u[0]*d,n[1]-v[1]*k+u[1]*d); t+=f'{"c" if rel else "C"}{w(c1,p)} {w(c2,p)} {w(n,p)}'
    return f'<path d="{t}Z" fill="#FFFFFF"/>'
if __name__=='__main__':
    for s in sys.argv[2:]:
        R=random.Random(int(s))
        for n in range(6):
            d=f'{out}/M{s}H{n}/Icon.icon'; os.makedirs(d+'/Assets'); G=[]
            for g,(x,y) in enumerate((x,y) for x in(120,520) for y in(120,520)):
                open(f'{d}/Assets/l{g}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+blob(R,x,y,384)+'</svg>\n')
                c=lambda:'srgb:'+','.join(f'{R.randrange(20,100)/100:.5f}' for _ in range(3))+',1.00000'
                G.append({'layers':[{'image-name':f'l{g}.svg','name':f'l{g}','glass':R.random()<.7,'fill':{'linear-gradient':[c(),c()]}}],'name':f'G{g}','lighting':'individual','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0.5},'specular':False})
            json.dump({'fill':{'solid':'srgb:0.10000,0.10000,0.10000,1.00000'},'groups':G,'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
