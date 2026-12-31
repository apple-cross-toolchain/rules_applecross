"""macround.py OUT: icons of our own for two open cases. L: the line along the edge of a dark icon, in all macOS sizes (light icons, which have none, too).
Q: rounded rectangles alone in a layer with a fill of its own, 12 to an icon, each in a layer, drawn for macOS and the iPhone: which of them cover their edges twice.
OUT/learn and OUT/keep are the same sheets with other numbers."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,LIT,colour,icon
f=lambda v:f'{v:.6f}'.rstrip('0').rstrip('.')
def box(x,y,w,h,rx): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}" rx="{f(rx)}" fill="#404040"/>'
def sheets(out,R):
    names=[]
    def put(n,groups,fill): icon(f'{out}/{n}',groups,fill); names.append(n)
    some=lambda a,b:colour(*(R.uniform(a,b) for _ in range(3)))
    # L0-L6 dark, L7-L9 light; one colour, two, and Icon Composer's automatic gradient, which has no line
    fills=[{'solid':some(0,.35)} for _ in range(3)]+[{'linear-gradient':[some(0,.3),some(0,.3)]} for _ in range(2)]+[{'automatic-gradient':some(0,.3)}]+[{'linear-gradient':[some(0,.2),some(.2,.5)]}]+[{'solid':some(.7,1)},{'linear-gradient':[some(.7,1),some(.6,1)]},{'solid':some(.45,.6)}]
    for i,c in enumerate(fills): put(f'L{i}',[(LIT,[(f'<circle cx="{R.randrange(300,700)}" cy="{R.randrange(300,700)}" r="{R.randrange(90,200)}" fill="#808080"/>',{})])],c)
    # Q: one thing changed from a sheet to the next: the numbers' digits, the layer's scale, then the corner's radius, then no glass
    def twelve(digits,layer={},rx=None,quarter=False):
        L=[]
        for i in range(12):
            n=(lambda a,b:R.randrange(a*4,b*4)/4) if quarter else (lambda a,b:round(R.uniform(a,b),digits))
            x,y,w,h=n(40+240*(i%4),70+240*(i%4)),n(60+310*(i//4),110+310*(i//4)),n(120,165),n(150,200)
            L.append((box(x,y,w,h,rx if rx else R.randrange(8,50)),{**layer,'fill':{'solid':some(.2,.9)}}))
        return L
    ground={'solid':colour(.9,.88,.8)}; to=lambda q,t=(7.3,-11.6):{'position':{'scale':q,'translation-in-points':list(t)}}
    for i,L in enumerate([twelve(1),twelve(1,to(.8)),twelve(1,to(1.2,(0,0))),twelve(1,to(.93)),twelve(0,quarter=True),twelve(0,to(.8),quarter=True),twelve(5),twelve(1,rx=20),twelve(1,FLAT)]): put(f'Q{i}',[(LIT,L)],ground)
    return names
if __name__=='__main__':
    o=sys.argv[1]; phone=[]
    for where,seed in(('learn',71264),('keep',39508)): phone+=[f'{where} {n}' for n in sheets(f'{o}/{where}',random.Random(seed)) if n[0]=='Q']
    open(o+'/ios.txt','w').write('\n'.join(phone)+'\n')
