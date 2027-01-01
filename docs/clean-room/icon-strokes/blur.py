"""blur.py OUT: icons of our own for how the image below a blurred group is copied smaller, and for what is still open of the coverage sheets.
OUT/first and OUT/second are the same with other numbers; first is to learn from. In P to T a pane of glass that lets everything through lies over black and white
bars that cross, so that each place of the copies shows both ways. P: where the pane starts, a blur of 0.68 to 1. Q: the pane an ellipse, two shapes of a layer, two layers.
R: panes at the icon's edges and over all of it. S: blurs about the two at which the copy is made in two steps, 0.656 on the iPhone and 0.816 on macOS. T: blurs of 0.008 to 0.14.
B: 24 small layers over a lowest one about as large as the bound of the iPhone's sheet (BP) or macOS' (BM): circles, and wide and high ellipses of the same area.
C: twelve small layers over a small lowest one."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
from third import BARE,DARK,f
from lowest import LOW,oval,soft
def sheets(out,R,first):
    names=[]; u=lambda a,b: round(R.uniform(a,b),3); night=colour(.12,.2,.3)
    def put(n,groups,fill=DARK): icon(f'{out}/{n}',groups,fill); names.append(n)
    def bars():
        def cuts():
            v=[0.]
            while v[-1]<1024: v.append(round(v[-1]+R.uniform(30,110),3))
            return v
        X,Y=cuts(),cuts(); return ''.join(f'<path d="M{f(a)} {f(c)}H{f(b)}V{f(d)}H{f(a)}Z" fill="{"#FFFFFF" if (i+j)%2 else "#101010"}"/>' for i,(a,b) in enumerate(zip(X,X[1:])) for j,(c,d) in enumerate(zip(Y,Y[1:])))
    clear=lambda b: {**BARE,'translucency':{'enabled':True,'value':1},'blur-material':b}
    pane=lambda n,b,layers: put(n,[(clear(b),[(l,{}) for l in layers]),({},[(bars(),dict(FLAT))])],night)
    def one(x=None,y=None):
        w,h=u(260,440),u(260,440); return soft(u(20,990-w) if x is None else x,u(20,990-h) if y is None else y,w,h,40,'#909090')
    for i in range(12): pane(f'P{i:02}',1 if i<5 else u(.84,.99) if i<9 else u(.68,.8),[one()])
    w,h=u(300,420),u(300,420); pane('Q0',1,[oval(u(60,500),u(60,500),w,h,'#909090')]); pane('Q1',1,[soft(u(60,200),u(300,500),200,300,40,'#909090')+soft(u(500,600),u(80,200),260,280,40,'#909090')])
    pane('Q2',1,[soft(u(60,200),u(300,500),200,300,40,'#909090'),soft(u(500,600),u(80,200),260,280,40,'#909090')])
    pane('R0',1,[one(u(-60,-5),u(-60,-5))]); pane('R1',1,[one(u(640,700),u(640,700))]); pane('R2',1,[soft(-20,-20,1064,1064,40,'#909090')])
    for i,b in enumerate((.6,.62,.64,.653,.66,.67,.69,.72,.8,.81,.82,.83) if first else [u(.59,.74) for _ in range(8)]+[u(.79,.84) for _ in range(4)]): pane(f'S{i:02}',b,[one()])
    for i,b in enumerate((.01,.02,.03,.04,.06,.08,.1,.12) if first else [u(.008,.14) for _ in range(8)]): pane(f'T{i}',b,[one()])
    def bound(n,w,h): x,y=u(150,980-w-150 if w<600 else 200),u(150,980-h-150 if h<600 else 200); put(n,[(BARE,[(l,{}) for l in [oval(90+145*(k%6)+u(0,12),90+215*(k//6)+u(0,12),*[u(24,110)]*2) for k in range(24)]+[oval(x,y,w,h,LOW)]])])
    if first: BP=[(380,557),(380,569),(560,378),(560,386)]; BM=[(471.6,471.6),(473.5,473.5),(475.3,475.3),(400,553),(400,566)]
    else:
        # 213,907 texels on the iPhone, where its bound is, and 144,981 at 824 pixels, each side of it by up to a hundredth
        near=lambda area,w,by: (w,round(area*(1+by)/w,3)); a,b=213907,144981*(1024/824)**2
        BP=[(d,d) for d in (u(460.1,460.9),u(461.05,461.6),u(462.2,462.9),u(463.1,463.9))]+[near(a,u(360,420),by) for by in(-.008,.008)]+[near(a,u(510,590),by) for by in(-.008,.008)]
        BM=[(d,d) for d in (u(469.9,471),u(472,473),u(474,475),u(476,477))]+[near(b,w,by) for w,by in((u(380,430),-.02),(u(520,590),.02))]
    for i,(w,h) in enumerate(BP): bound(f'BP{i}',w,h)
    for i,(w,h) in enumerate(BM): bound(f'BM{i}',w,h)
    for i in range(4): d=u(40,320); put(f'C{i}',[(BARE,[(l,{}) for l in [oval(80+70*k+u(0,10),u(80,110),*[u(28,56)]*2) for k in range(12)]+[oval(u(70,110),u(950-d,970-d),d,d,LOW)]])])
    return names
if __name__=='__main__':
    o=sys.argv[1]; A=[]
    for where,seed in(('first',90173),('second',26407)): A+=[f'{where} {n}' for n in sheets(f'{o}/{where}',random.Random(seed),where=='first')]
    for k in('mac','ios'): open(f'{o}/{k}.txt','w').write('\n'.join(A)+'\n')
    print(len(A))
