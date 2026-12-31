"""onechange.py OUT: icons of our own for two open cases, OUT/first and OUT/second the same sheets with other numbers.
G: two colours behind an icon, one or both of them dark (lightness 0.2 in Display P3): which have the light line along the edge. G12-G15 have them in Dark only.
R: rounded rectangles alone in a layer with a fill of its own, 12 to an icon, one thing changed from a sheet to the next, to find which are covered twice."""
import json,os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import LIT,colour,icon
from macround import box
XYZ=((.4123907993,.3575843394,.1804807884),(.2126390059,.7151686788,.0721923154),(.0193308187,.1191947798,.9505321522)); P3=((2.4934969119,-.9313836179,-.4027107845),(-.8294889696,1.7626640603,.0236246858),(.0358458302,-.0761723893,.9568845240))
def lightness(c):
    by=lambda m,v:[sum(a*b for a,b in zip(r,v)) for r in m]
    p=[12.92*v if v<=.0031308 else 1.055*v**(1/2.4)-.055 for v in by(P3,by(XYZ,[v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4 for v in c]))]; return (max(p)+min(p))/2
PAIRS=[(.24,.08),(.08,.24),(.21,.02),(.02,.21),(.205,.19),(.19,.205),(.195,.194),(.19,.02),(.02,.19),(.35,.03),(.03,.35),(.12,.16),(.24,.08),(.03,.35),(.19,.02),(.12,.16)]
def sheets(out,R):
    names=[]
    def put(n,groups,fill): icon(f'{out}/{n}',groups,fill); names.append(n)
    def dark(l):
        c=[R.random() for _ in range(3)]; lo,hi=0,1
        for _ in range(60): m=(lo+hi)/2; lo,hi=(m,hi) if lightness([v*m for v in c])<l else (lo,m)
        return colour(*(v*lo for v in c))
    for i,(a,b) in enumerate(PAIRS):
        g={'linear-gradient':[dark(a),dark(b)]}; circle=f'<circle cx="{R.randrange(300,700)}" cy="{R.randrange(300,700)}" r="{R.randrange(90,200)}" fill="#808080"/>'
        put(f'G{i}',[(LIT,[(circle,{})])],g if i<12 else {'solid':colour(.9,.88,.8)})
        if i>11: p=f'{out}/G{i}/Icon.icon/icon.json'; d=json.load(open(p)); d['fill-specializations']=[{'value':d.pop('fill')},{'appearance':'dark','value':g}]; json.dump(d,open(p,'w'),indent=1)
    q=lambda a,b:R.randrange(a*4,b*4)/4
    base=[(774.25,69.5,134.75,182,28),(779.25,693.75,123.75,189.75,24)] if out.endswith('first') else [(q(770,800),q(60,110),q(120,165),q(150,200),R.randrange(8,50)) for _ in range(2)]
    twelve=[(q(40+240*(i%4),70+240*(i%4)),q(60+310*(i//4),110+310*(i//4)),q(120,165),q(150,200),R.randrange(8,50)) for i in range(12)]; twelve[3],twelve[11]=base
    def put12(n,L): put(n,[(LIT,[(box(*b),{'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}) for b in L])],{'solid':colour(.9,.88,.8)})
    put12('R0',twelve); put12('R1',twelve)
    for i,r in enumerate((10,20,24,28,40)): put12(f'R{2+i}',[(*b[:4],r) for b in twelve])
    for i,(dx,dy,dw,dh) in enumerate(((0,0,4,0),(0,0,0,4),(1,0,0,0),(0,1,0,0),(-16,0,0,0),(0,8,0,0))): put12(f'R{7+i}',[(x+dx,y+dy,w+dw,h+dh,r) for x,y,w,h,r in twelve])
    for i,(x,y,w,h,r) in enumerate(base):
        x0,y0=x-720,y-620 if y>600 else y
        put12(f'R{13+i}',[(x0+240*(k%4),y0+310*(k//4),w,h,r) for k in range(12)]); put12(f'R{15+i}',[(*b[:2],w,h,r) for b in twelve])
        for j in range(3): put12(f'R{17+3*i+j}',[(x0+240*(k%4),y0+310*(k//4),w,h,8+12*j+k) for k in range(12)])
    return names
if __name__=='__main__':
    o=sys.argv[1]; mac=[]; ios=[]
    for where,seed in(('first',58113),('second',90467)):
        n=sheets(f'{o}/{where}',random.Random(seed)); ios+=[f'{where} {a}' for a in n]; mac+=[f'{where} {a}' for a in n if a[0]=='G' and int(a[1:])<12]
    open(o+'/ios.txt','w').write('\n'.join(ios)+'\n'); open(o+'/mac.txt','w').write('\n'.join(mac)+'\n')
