"""apart.py OUT: icons of our own, each with 20 rounded rectangles alone in a layer with a fill of its own, picked so that they tell two rules apart which everything drawn so far lets stand. OUT/first is learned from, OUT/second stays closed
until the rule, our hashes and the rule's answers are pushed. Through Xcode for the iPhone.

D  numbers with three decimals: 8 of the 20 are ones on which the rule with the near side rounded before the group's first pixel is taken off and the one that rounds the difference once don't agree, 6 more are covered twice by both, 6 are at random.
   All of them closed. DL likewise with two different radii
C  the group begins off the icon, by a circle that hangs over its left and upper side: up to 8 of 20 tell a start at the icon's corner from one at the circle's own first pixel
U  ones that hang over a side of their own SVG's canvas, by 1 to 60: five over each side, in the closed half at random among others
V  each layer with a move of its own: up to 5 of 20, in the first column, tell a count from the group's first pixel on the icon from one in each layer's own numbers
E  two different radii, or one of more than half a side, in quarters: up to 8 of 20 tell the rule from the one before it (the scale's factors the other way round, the far sides alone)
W  ones with all four sides on whole pixels, where once and twice are nearly the same and one of 80 was like neither
C and V have numbers with three decimals too, as quarters hardly ever tell those apart"""
import math,os,random,struct,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import LIT,colour,icon
from macround import box
one=lambda v: struct.unpack('f',struct.pack('f',v))[0]
def before(v,o):
    "the rule before this one"
    x,y,w,h,rx,ry=v; rx,ry=min(rx,w/2),min(ry,h/2); q=one(one(one(rx/w)*w)/one(one(ry/h)*h)); i=one(1/q); back=lambda v: one(one(v*q)*i)
    past=lambda p,l,o,b: one(one(b(one(p))-o)+b(one(one(p+l-o)-one(one(p)-o))))>one(one(one(p)-o)+one(l))
    return past(x,w,o[0],back) or past(y,h,o[1],lambda v:v)
def twice(v,o,near='first'):
    "the rule: v as written, o the group's first pixel counted from the layer's corner. near 'once' rounds the difference only once"
    x,y,w,h,rx,ry=v; rx,ry=min(rx,w/2),min(ry,h/2); q=one(one(one(rx/w)*w)/one(one(ry/h)*h)); i=one(1/q); back=lambda v: one(one(v*i)*q)
    def past(p,l,o,b):
        n=one(one(p)-o) if near=='first' else one(p-o); start=one(b(one(p))-o); return start<n or one(start+b(one(one(p+l-o)-n)))>one(n+one(l))
    return past(x,w,o[0],back) or past(y,h,o[1],lambda v:v)
def sheets(out,half,R):
    N=[]; v=lambda a,b:round(R.uniform(a,b),3); q=lambda a,b:R.randrange(a*4,b*4)/4; some=lambda:{'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}; told={}
    def put(n,L,extra=(),moves=None):
        assert len(L)==20
        draw=lambda r: box(*r[:5]).replace(' fill=',f' ry="{r[5]:g}" fill=')
        M=moves or [(0,0)]*20; layers=[(draw(r),{**some(),**({'position':{'scale':1,'translation-in-points':list(m)}} if m!=(0,0) else {})}) for r,m in zip(L,M)]
        icon(f'{out}/{n}',[(LIT,layers+list(extra))],{'solid':colour(.9,.88,.8)}); N.append(n)
    def at(i,j,num): return (num(8,64)+240*i+(18 if i==3 else 0),num(6,12)+203*j)
    def rect(i,j,num,two=False):
        r=num(8,45); return (*at(i,j,num),num(90,170),num(150,190),r,num(8,45) if two else r)
    def apart(num,o,differ,both,two=False,moved=False):
        # 8 cells by lot where the rules can differ (fewer where fewer can), 6 twice by both, the rest at random
        L=[None]*20; M=[(0,0)]*20; want={'differ':8,'both':6}; cells=list(range(20)); R.shuffle(cells)
        def find(k,test,tries):
            for _ in range(tries):
                r=rect(k%4,k//4,num,two); m=(round(R.uniform(-5.9,5.9),1),round(R.uniform(-3.9,3.9),1)) if moved else (0,0)
                if r[0]+m[0]>=o[0]+1 and r[1]+m[1]>=o[1]+1 and (test is None or test(r,m)): return r,m
        for name,test in(('differ',differ),('both',both),('any',None)):
            for k in cells:
                if L[k] is None and want.get(name,20)>0 and (g:=find(k,test,12000 if name=='differ' else 800)): L[k],M[k]=g; want[name]=want.get(name,20)-1
        return L,M
    def decimals(n,two):
        # a plain rectangle of the same kind of layer, small, begins the group
        o=(R.randrange(2,8),R.randrange(2,5)); first=(f'<rect x="{o[0]+.25}" y="{o[1]+.5}" width="3.5" height="1.25" fill="#404040"/>',some())
        L,_=apart(v,o,lambda r,m:twice(r,o)!=twice(r,o,'once'),lambda r,m:twice(r,o) and twice(r,o,'once'),two); put(n,L,[first]); told[n]=sum(twice(r,o)!=twice(r,o,'once') for r in L)
    def begin(n,o,L): put(n,L,[(f'<rect x="{o[0]+.25}" y="{o[1]+.5}" width="3.5" height="1.25" fill="#404040"/>',some())])
    def radii(n):
        nonlocal rect; o=(R.randrange(2,8),R.randrange(2,5)); was=rect
        def any_(i,j,num,two):
            x,y=at(i,j,q); w,h=q(90,170),q(120,190); k=R.randrange(4); r=w/2+q(0,10) if k==2 else h/2+q(0,6) if k==3 else q(8,45); return (x,y,w,h,r,q(8,45) if k<2 else r)
        rect=any_; L,_=apart(q,o,lambda r,m:twice(r,o)!=before(r,o),lambda r,m:twice(r,o) and before(r,o)); rect=was; begin(n,o,L); told[n]=sum(twice(r,o)!=before(r,o) for r in L)
    def whole(n):
        z=lambda a,b:R.randrange(a,b); o=(R.randrange(2,8),R.randrange(2,5)); L=[]
        for k in range(20): x,y=at(k%4,k//4,z); a=z(8,45); L.append((x,y,z(90,170),z(150,190),a,a if k%2 else z(8,45)))
        begin(n,o,L); told[n]=sum(twice(r,o) for r in L)
    def corner(n):
        cx,cy,cr=q(10,30),q(8,20),q(60,90); first=(f'<circle cx="{cx:g}" cy="{cy:g}" r="{cr:g}" fill="#404040"/>',some()); a=(0,0); b=(math.floor(cx-cr),math.floor(cy-cr))
        L,_=apart(v,a,lambda r,m:twice(r,a)!=twice(r,b),lambda r,m:twice(r,a) and twice(r,b)); put(n,L,[first]); told[n]=sum(twice(r,a)!=twice(r,b) for r in L)
    def over(n,rand):
        L=[]
        for k in range(20):
            i,j=k%4,k//4; r=list(rect(i,j,q))
            side=('l' if i==0 else 'r' if i==3 else 't' if j==0 else 'b' if j==4 else '')
            if side and not(rand and R.random()<.4):
                by=q(1,60)
                if side=='l': r[0]=-by
                elif side=='r': r[0]=1024-r[2]+by
                elif side=='t': r[1]=-by
                else: r[1]=1024-r[3]+by
            L.append(tuple(r))
        put(n,L); told[n]=sum(r[0]<0 or r[1]<0 or r[0]+r[2]>1024 or r[1]+r[3]>1024 for r in L)
    def moved(n):
        o=(R.randrange(8,14),R.randrange(8,12)); first=(f'<rect x="{o[0]+.25}" y="{o[1]+.5}" width="3.5" height="1.25" fill="#404040"/>',some()); own=lambda m:(o[0]-math.floor(m[0]),o[1]-math.floor(m[1]))
        L,M=apart(v,o,lambda r,m:twice(r,own(m))!=twice(r,o),lambda r,m:twice(r,own(m)) and twice(r,o),moved=True)
        put(n,L,[first],M); told[n]=sum(twice(r,own(m))!=twice(r,o) for r,m in zip(L,M))
    if half=='first': corner('C0'); over('U0',0); moved('V0'); radii('E0'); whole('W0')
    else:
        for k in range(6): decimals(f'D{k}',False)
        for k in range(2): decimals(f'DL{k}',True)
        for k in(1,2,3): radii(f'E{k}')
        for k in(1,2): whole(f'W{k}')
        for k in(1,2): corner(f'C{k}')
        for k in(1,2): over(f'U{k}',1)
        for k in(1,2): moved(f'V{k}')
    return N,told
if __name__=='__main__':
    o=sys.argv[1]; L=[]
    for half,seed in(('first',10141),('second',10142)):
        n,told=sheets(f'{o}/{half}/icons',half,random.Random(seed)); L+=[f'{half} {k}' for k in n]; print(half,len(n),'icons; told apart:',told)
    open(o+'/ios.txt','w').write('\n'.join(L)+'\n')
