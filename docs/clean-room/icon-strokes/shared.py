"""shared.py OUT: icons of our own for the sheet the layers' coverage shares and for corners; OUT/first and OUT/second are the same with other numbers.
T: 30 boxes, rounded boxes and circles of all sizes, each a layer, over a large one. W: 20 squares over a lowest layer of another width each time, 380 to 700
pixels of the canvas of 824. K: layers of several shapes, some of which fade, among single ones. P: a picture among them. U: random icons (material.py's)."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import GROUND,LIT,anything,colour,disc,icon
BARE={'shadow':{'kind':'none','opacity':.5},'specular':True,'lighting':'individual'}; DARK=colour(.05,.05,.05); PX=1024/824
f=lambda v:f'{v:.6f}'.rstrip('0').rstrip('.')
def box(x,y,w,h,rx=0,ink='#404040'): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}"'+(f' rx="{f(rx)}"' if rx else '')+f' fill="{ink}"/>'
def ring(x,y,d,ink='#404040'): return f'<circle cx="{f(x+d/2)}" cy="{f(y+d/2)}" r="{f(d/2)}" fill="{ink}"/>'
def sheets(out,R,widths):
    names=[]
    def put(n,layers,fill=DARK): icon(f'{out}/{n}',[(BARE,layers)],fill); names.append(n)
    full=lambda: (box(R.uniform(50,80),R.uniform(50,80),R.uniform(870,900),R.uniform(870,900),0,'#303030'),{})
    cells=lambda n,c:[((90+850/c*(i%c))+R.random()*12,(90+850/c*(i//c))+R.random()*12) for i in range(n)]
    def one(x,y,m):
        w,h=R.uniform(24,m),R.uniform(24,m); return [box(x,y,w,h),box(x,y,w,h),box(x,y,w,h,R.uniform(4,11)),ring(x,y,min(w,h))][R.randrange(4)]
    for i in range(4): put(f'T{i}',[(one(x,y,118 if i%2 else 70),{}) for x,y in cells(30,6)]+[full()])
    for i,w in enumerate(widths):
        w=w*PX; x,y=512-w/2+R.random(),512-w/2+R.random(); s=(R.randrange(24,40)+R.random())*PX; put(f'W{i}',[(box(x+w*(.08+.17*(k%5))+R.random(),y+w*(.08+.21*(k//5))+R.random(),s,s),{}) for k in range(20)]+[(box(x,y,w,w,0,'#303030'),{})])
    for i in range(4):
        c=cells(36,6); R.shuffle(c); L=[(one(*p,100),{}) for p in c[:14]]
        for k,(a,b) in enumerate(((14,17),(17,22),(22,25))): L.insert(R.randrange(len(L)+1),(''.join(one(*p,100) for p in c[a:b]),{'opacity':round(R.uniform(.3,.9),2)} if k!=i%3 else {}))
        L.insert(R.randrange(len(L)+1),(one(*c[25],100),{'opacity':round(R.uniform(.3,.9),2)})); put(f'K{i}',L+([full()] if i<3 else []))
    for i in range(3):
        c=cells(16,4); R.shuffle(c); L=[(one(*p,150),{}) for p in c[:12]]; d=R.randrange(330,620); r=R.randrange(50,90); L.insert(R.randrange(len(L)+1),(disc(d,r+R.random()*(d-2*r),r+R.random()*(d-2*r),r-.4,(0x40,0x90,0x60)),{})); put(f'P{i}',L+[full()])
    return names
if __name__=='__main__':
    o=sys.argv[1]; mac=[]; ios=[]
    for where,seed in(('first',50723),('second',93181)):
        R=random.Random(seed); n=sheets(f'{o}/{where}',R,(400,470,500,507,510,511,520,600) if where=='first' else [R.randrange(380,700) for _ in range(8)]); Q=random.Random(str(seed)); u=[]
        for i in range(14): anything(f'{o}/{where}/U{seed}x{i:02}',Q,['','V','','B','','P','VBP'][i%7]); u.append(f'U{seed}x{i:02}')
        mac+=[f'{where} {a}' for a in n+u]; ios+=[f'{where} {a}' for a in n+u if a[0] in 'TKU']
    open(o+'/mac.txt','w').write('\n'.join(mac)+'\n'); open(o+'/ios.txt','w').write('\n'.join(ios)+'\n'); print(len(mac),len(ios))
