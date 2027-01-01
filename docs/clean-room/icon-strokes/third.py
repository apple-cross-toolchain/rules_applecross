"""third.py OUT: icons of our own for two questions about a group's lowest layer: when a plain rectangle is covered once more than others, and where the
layers' coverage lies on the iPhone's sheet. OUT/first and OUT/second are the same with other numbers.
Q: four groups of one rectangle each, a quarter of the icon apiece. V: as the first Q, with rounded corners, nothing else changed. O: one large rectangle alone.
M: the rectangle of each of the first O, moved by eighths and whole pixels. P: 24 boxes and circles over a lowest layer, 440 to 660 pixels wide, so 354 to 531 on macOS.
Half the numbers of Q and O are picked so that x + w, each rounded to single precision, isn't the rounded sum on an axis; that is arithmetic on our own numbers."""
import os,random,struct,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import colour,icon
BARE={'shadow':{'kind':'none','opacity':.5},'specular':True,'lighting':'individual'}; DARK=colour(.05,.05,.05)
f=lambda v:f'{v:.6f}'.rstrip('0').rstrip('.'); S=lambda v:struct.unpack('f',struct.pack('f',v))[0]
def box(x,y,w,h,rx=0,ink='#404040'): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}"'+(f' rx="{f(rx)}"' if rx else '')+f' fill="{ink}"/>'
def ring(x,y,d): return f'<circle cx="{f(x+d/2)}" cy="{f(y+d/2)}" r="{f(d/2)}" fill="#404040"/>'
apart=lambda a,w: S(S(a)+S(w))!=S(a+w)
def numbers(R,at,size,odd):
    while 1:
        q=[round(v,6) for v in(R.uniform(*at[0]),R.uniform(*at[1]),R.uniform(*size),R.uniform(*size))]
        if not odd or apart(q[0],q[2]) or apart(q[1],q[3]): return q
def sheets(out,R,widths):
    names=[]
    def put(n,groups): icon(f'{out}/{n}',[(BARE,g) for g in groups],DARK); names.append(n)
    Q=[[numbers(R,[(70+440*(k%2),110+440*(k%2)),(70+440*(k//2),110+440*(k//2))],(300,400),(i+k)%2) for k in range(4)] for i in range(32)]
    for i,q in enumerate(Q): put(f'Q{i:02}',[[(box(*b),{})] for b in q])
    for i,q in enumerate(Q[:10]): put(f'V{i}',[[(box(*b,R.randrange(12,70)),{})] for b in q])
    O=[numbers(R,[(40,110)]*2 if i%3 else [(150,300)]*2,(780,900) if i%3 else (440,660),i%2) for i in range(18)]
    for i,q in enumerate(O): put(f'O{i:02}',[[(box(*q),{})]])
    for i,(x,y,w,h) in enumerate(O[:6]): put(f'M{i}',[[(box(x+(.125,1,0,2,.5,4)[i],y+(0,1,.25,0,.5,-4)[i],w,h),{})]])
    for i,w in enumerate(widths):
        x,y,h=R.uniform(150,220),R.uniform(150,220),R.uniform(500,700); c=[(90+145*(k%6)+R.random()*12,90+215*(k//6)+R.random()*12) for k in range(24)]; L=[]
        for p in c: a,b=R.uniform(24,110),R.uniform(24,110); L.append([box(*p,a,b),ring(*p,min(a,b))][R.randrange(3)//2])
        put(f'P{i:02}',[[(l,{}) for l in L]+[(box(x,y,w,h,0,'#303030'),{})]])
    return names
if __name__=='__main__':
    o=sys.argv[1]; A=[]
    for where,seed in(('first',61403),('second',27919)):
        R=random.Random(seed); A+=[f'{where} {n}' for n in sheets(f'{o}/{where}',R,(445,456,462,468,474,479,481,486,495,520,560,600,636,640,645) if where=='first' else [round(R.uniform(440,660),3) for _ in range(15)])]
    for k in('mac','ios'): open(f'{o}/{k}.txt','w').write('\n'.join(A)+'\n')
    print(len(A))
