"""lowest.py OUT: icons of our own for where a small lowest layer's own blocks start, and how large it has to be to be packed on the sheet like the others.
OUT/first and OUT/second are the same with other numbers. No shape is a plain rectangle, and in A to F none touches another. A lowest layer over nothing else but
A: one small circle. B: one larger than itself. C: twelve small ones. D: as A, the lowest moved by whole pixels. E: one of 300 to 303 pixels.
F: as A and as B, the lowest a rectangle with corners of a half, an eighth and a quarter of its height, a wide and a high ellipse
(paths tell nothing: our images of them are the same wherever the blocks start). G: 24 small ones, the lowest a circle of 0.119 to 0.148 of its sheet,
on macOS and on the iPhone alike (the iPhone's canvas and sheet are both a quarter larger). H: random ones."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import icon
from third import BARE,DARK,f
def oval(x,y,w,h,ink='#404040'): return f'<ellipse cx="{f(x+w/2)}" cy="{f(y+h/2)}" rx="{f(w/2)}" ry="{f(h/2)}" fill="{ink}"/>'
def soft(x,y,w,h,r,ink): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}" rx="{f(r)}" fill="{ink}"/>'
LOW='#303030'
def sheets(out,R,first):
    names=[]
    def put(n,layers): icon(f'{out}/{n}',[(BARE,[(l,{}) for l in layers])],DARK); names.append(n)
    u=lambda a,b: round(R.uniform(a,b),3)
    at=lambda d: (u(70,110),u(950-d,970-d)); few=lambda: oval(u(840,860),u(80,100),*[u(60,80)]*2); big=lambda d=None: oval(u(440,450),u(60,70),*[d or u(480,520)]*2)
    many=lambda: [oval(80+70*k+u(0,10),u(80,110),*[u(28,56)]*2) for k in range(12)]
    D=(40,80,130,200,280,340) if first else [u(36,345) for _ in range(6)]
    for i,d in enumerate(D):
        for n,over in(('A',[few()]),('B',[big()]),('C',many())): put(f'{n}{i}',over+[oval(*at(d),d,d,LOW)])
    w=200 if first else 170; o=few(); q=(311.4,602.7) if first else (287.2,633.8)
    for i in range(4): put(f'D{i}',[o,oval(q[0]+i%2,q[1]+i//2,w,w,LOW)])
    for i in range(4): put(f'E{i}',[oval(560.3,70.3,300.1+i-.5,300.1+i-.5),oval(q[0]-150,q[1],w,w,LOW)])
    for i in range(5):
        for n,o in(('S',few()),('L',big())):
            a,b=[(240,170),(230,190),(220,180),(330,120),(120,330)][i] if first else (u(150,300),u(150,300)); x,y=at(b)
            put(f'F{n}{i}',[o,soft(x,y,a,b,b/(2,8,4)[i],LOW) if i<3 else oval(x,y,a,b,LOW)])
    for i in range(8):
        d=(443,449,455,461,467,473,479,486)[i] if first else round(441+6*i+u(0,6),3); x,y=u(200,300),u(200,300)
        put(f'G{i}',[oval(90+145*(k%6)+u(0,12),90+215*(k//6)+u(0,12),*[u(24,110)]*2) for k in range(24)]+[oval(x,y,d,d,LOW)])
    def any_(most,ink='#404040'): a,b=u(40,most),u(40,most); return oval(u(60,960-a),u(60,960-b),a,b,ink)
    for i in range(6): put(f'H{i}',[any_(500) for _ in range(R.randint(1,6))]+[any_(420,LOW)])
    return names
if __name__=='__main__':
    o=sys.argv[1]; A=[]
    for where,seed in(('first',70211),('second',83459)): A+=[f'{where} {n}' for n in sheets(f'{o}/{where}',random.Random(seed),where=='first')]
    for k in('mac','ios'): open(f'{o}/{k}.txt','w').write('\n'.join(A)+'\n')
    print(len(A))
