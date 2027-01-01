"""outgrown.py OUT: icons of our own, each with 20 rounded rectangles alone in a layer with a fill of its own, for what is left of which are covered twice. OUT/first is learned from, OUT/second stays closed until the rules, our hashes and the
rules' answers are pushed. Through Xcode for the iPhone; those of mac.txt for macOS too.

P  numbers with three decimals: PR at random, PT of 4,000 at random those that the rule to be tested says are covered twice, by their far side across (PT0), down (PT1) or by either (PT2, PT3). All of them closed
L  two radii, not the same: LG given, LW one radius larger than half the width, LH than half the height; in the second half LR, each kind at random
Z  the layers scaled, ZS, or moved, ZM, and ZG their group; in the second half ZR, at random
M  the rectangles of KW0 of rounding.py with one of them replaced, so that something else begins the group: MC a circle, MP a plain rectangle, MO one without a fill of its own, MN one without glass, MB one that begins outside of the canvas,
   MH one that is hidden, MT two shapes in one layer; in the second half MR, at random rectangles"""
import math,os,random,struct,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import LIT,colour,icon
from macround import box
B=(123.75,189.75,24); ROWS=(6.75,208.75,410.75,612.75,814.75); X=(44.25,284.25,524.25,779.25)
one=lambda v: struct.unpack('f',struct.pack('f',v))[0]
cell=lambda f:[f(i,j) for j in range(5) for i in range(4)]
def twice(x,y,w,h,r,ox,oy):
    "the rule to be tested, all in single precision: (by its far side across, down)"
    a,b=one(one(r/w)*w),one(one(r/h)*h); q=one(a/b); i=one(1/q); back=lambda v: one(one(v*q)*i); far=lambda p,l,o: one(one(p+l-o)-one(p-o))
    return one(one(back(one(x))-ox)+back(far(x,w,ox)))>one(one(one(x)-ox)+one(w)), one(one(one(y)-oy)+far(y,h,oy))>one(one(one(y)-oy)+one(h))
def sheets(out,half,R):
    N=[]; some=lambda:{'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}; q=lambda a,b:R.randrange(a*4,b*4)/4; v=lambda a,b:round(R.uniform(a,b),3)
    def put(n,L,group={},mac=False): assert len(L)==20; icon(f'{out}/{n}',[({**LIT,**group},[(l if len(l)==2 else (box(*l),some())) for l in L])],{'solid':colour(.9,.88,.8)}); N.append((n,mac))
    place=lambda i,j,v=q:(v(6,64)+240*i+(18 if i==3 else 0),v(4,12)+203*j)
    def two(x,y,w,h,rx,ry): return (box(x,y,w,h,rx).replace(' fill=',f' ry="{ry:g}" fill='),some())
    at=lambda s,t:{'position':{'scale':s,'translation-in-points':list(t)}}
    wide=lambda k=0:cell(lambda i,j:(X[i],ROWS[j],90.25+5*(4*j+(i+k)%4),*B[1:]))
    with_=lambda L,how:[(box(*b),{**some(),**how}) for b in L]
    def begun(n,L,kind):
        # the last of the twenty gives way to what begins the group across
        b=box(*L[0]); one_={'C':('<circle cx="40.5" cy="960.25" r="30.25" fill="#404040"/>',some()),'P':('<rect x="12.25" y="930.5" width="40.5" height="60.25" fill="#404040"/>',some()),'O':('<rect x="12.25" y="930.5" width="40.5" height="60.25" rx="9" fill="#3478C8"/>',{}),
            'N':('<rect x="12.25" y="930.5" width="40.5" height="60.25" rx="9" fill="#404040"/>',{**some(),'glass':False}),'B':('<rect x="-20.25" y="930.5" width="60.5" height="60.25" rx="9" fill="#404040"/>',some()),
            'H':('<rect x="12.25" y="930.5" width="40.5" height="60.25" rx="9" fill="#404040"/>',{**some(),'hidden':True}),'T':('<rect x="12.25" y="930.5" width="20.5" height="60.25" rx="9" fill="#404040"/><rect x="36.5" y="930.5" width="20.5" height="60.25" rx="9" fill="#404040"/>',some())}[kind]
        L=[l for k,l in enumerate(L) if k!=16]; put(n,L+[one_])
    if half=='first':
        for k,(a,b) in enumerate(((1,.5),(1,2),(1,1.25))): put(f'LG{k}',cell(lambda i,j:two(X[i],ROWS[j],90.25+5*(4*j+i),B[1],*((24,24*b) if j%2 else (24*b,24)))))
        put('LW0',cell(lambda i,j:(X[i],ROWS[j],90.25+2.5*(4*j+i),B[1],[46.5,52.25,60,70.75][i]+.25*j))); put('LH0',cell(lambda i,j:(X[i],ROWS[j],B[0]+5*i,90.25+2.5*(4*j+i),[46.5,52.25,60,70.75][i]+.25*j)))
        for k,s in enumerate((.5,.8,1.05)): put(f'ZS{k}',with_(wide(),at(s,(0,0))))
        for k,t in enumerate(((16,8),(3.5,-2.25),(7.3,-11.6))): put(f'ZM{k}',with_(wide(),at(1,t)))
        put('ZG0',wide(),at(1,(16,8))); put('ZG1',wide(),at(.8,(0,0)))
        for kind in 'CPONBHT': begun(f'M{kind}0',wide(),kind)
        put('KW0',wide(),mac=True); put('KX0',cell(lambda i,j:(2.25+240*i+22*j,ROWS[j],*B)),mac=True)
    else:
        for n in range(6): put(f'PR{n}',cell(lambda i,j:(*place(i,j,v),v(90,170),v(150,190),v(8,45))))
        for n in range(4):
            # chosen with the sheet's own first pixel in mind, which its first column sets: it is at random, and the others keep away from it
            for _ in range(200):
                first=[(*place(0,j,v),v(90,170),v(150,190),v(8,45)) for j in range(5)]; ox,oy=math.floor(min(b[0] for b in first)),math.floor(first[0][1])
                if first[0][1]==min(b[1] for b in first) and oy==4: break
            def some_(i,j):
                for _ in range(4000):
                    b=first[j] if i==0 else (*place(i,j,v),v(90,170),v(150,190),v(8,45))
                    if i==0: return b
                    a=twice(*b,ox,oy)
                    if b[1]>=5 and ((a==(True,False)) if n==0 else (a==(False,True)) if n==1 else any(a)): return b
                raise SystemExit('none')
            put(f'PT{n}',cell(some_))
        for n in range(4):
            def l(i,j):
                x,y=place(i,j); w,h=q(90,170),q(120,190); k=(i+j+n)%4
                return two(x,y,w,h,q(8,40),q(8,40)) if k<2 else (x,y,w,h,w/2+q(0,10)) if k==2 else (x,y,w,min(h,w-.25),min(h,w-.25)/2+q(0,10))
            put(f'LR{n}',cell(l))
        for n in range(6):
            L=cell(lambda i,j:(*place(i,j),q(90,170),q(150,190),q(8,45))); s=round(R.uniform(.5,1.05),2) if n%2 else 1; t=(round(R.uniform(-9,9),1),round(R.uniform(-9,9),1)) if n!=1 else (0,0)
            put(f'ZR{n}',with_(L,at(s,t)) if n<4 else L,at(s,t) if n>=4 else {})
        for n,kind in enumerate('CPONBHT'): begun(f'MR{n}',cell(lambda i,j:(*place(i,j),q(90,170),q(150,190),q(8,45))),kind)
    return N
if __name__=='__main__':
    o=sys.argv[1]; L=[]; M=[]
    for half,seed in(('first',10131),('second',10132)):
        for n,mac in sheets(f'{o}/{half}/icons',half,random.Random(seed)): L.append(f'{half} {n}'); M+=[f'{half} {n}'] if mac else []
    open(o+'/ios.txt','w').write('\n'.join(L)+'\n'); open(o+'/mac.txt','w').write('\n'.join(M)+'\n'); print(len(L),'icons',len(M),'for macOS')
