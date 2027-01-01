"""groups.py OUT: icons of our own with several groups, each with 20 rounded rectangles alone in a layer with a fill of its own, picked so that they tell where the rule of apart.py counts from: the first pixel of the rectangle's own group (g), that of everything the icon shows (i), or the icon's corner (0). OUT/first is learned from, OUT/second stays closed until the choice and its answers are pushed. Through Xcode for the iPhone.

In every sheet one group begins at i, about 110 pixels in, by a small plain rectangle, and the one with the rounded rectangles at g, about 310 in, by another. Of the 20, 6 tell g from i, 6 more i from 0, the rest are at random, three decimals each.
L  the rounded rectangles' group is the lower of the two
H  it is the upper
B  two groups with ten each, which begin at different places, above one that begins at i
X  as L, but the group that begins at i is hidden, so that i is g
Every second sheet has layers without glass"""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,LIT,colour,icon
from macround import box
from apart import twice
def sheets(out,half,R):
    told={}
    v=lambda a,b:round(R.uniform(a,b),3); some=lambda flat:{**(FLAT if flat else {}),'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}
    small=lambda o,flat:(f'<rect x="{o[0]+.25}" y="{o[1]+.5}" width="3.5" height="1.25" fill="#404040"/>',some(flat))
    def pick(k,g,i,test):
        for _ in range(12000):
            x,y=345+165*(k%4)+R.randrange(18),285+145*(k//4)+R.randrange(8); r=v(8,40); p=(round(x+R.random(),3),round(y+R.random(),3),v(70,130),v(80,125),r,r)
            if test(*(twice(p,o) for o in(g,i,(0,0)))): return p
    def sheet(n,kind,flat):
        i=(R.randrange(90,140),R.randrange(70,110)); gs=[(R.randrange(290,340),R.randrange(230,280)) for _ in range(2 if kind=='B' else 1)]; shown=gs[0] if kind=='X' else i
        cells=list(range(20)); R.shuffle(cells); L={}
        # where the group at i is hidden the same rectangles tell whether it counts all the same
        for name,test,many in(('gi',lambda a,b,c:a!=b,6),('i0',lambda a,b,c:b!=c,6),('any',lambda a,b,c:True,20)):
            for k in cells:
                if k not in L and many>0 and (p:=pick(k,gs[k%len(gs)],i,test)): L[k]=p; many-=1
        draw=lambda r:box(*r[:5]); groups=[(LIT,[(draw(L[k]),some(flat)) for k in range(20) if k%len(gs)==a]+[small(g,flat)]) for a,g in enumerate(gs)]; first=({**LIT,**({'hidden':True} if kind=='X' else {})},[small(i,flat)])
        icon(f'{out}/{n}',[first]+groups if kind=='L' or kind=='X' else groups+[first],{'solid':colour(.9,.88,.8)})
        order=[k for a in range(len(gs)) for k in range(20) if k%len(gs)==a]; told[n]=[''.join('12'[twice(L[k],o(k))] for k in order) for o in(lambda k:gs[k%len(gs)],lambda k:shown,lambda k:(0,0),*([lambda k:i] if kind=='X' else []))]
    if half=='first': L=[('L0','L',0),('H0','H',1),('B0','B',0),('X0','X',1)]
    else: L=[(f'{a}{k}',a,(k+(a in 'HX'))%2) for a in 'LHBX' for k in(1,2)]
    for n,kind,flat in L: sheet(n,kind,flat)
    return told
if __name__=='__main__':
    o=sys.argv[1]; L=[]; T=['# what each start says of each rounded rectangle, in the order of the groups and their layers: 1 its edge is covered once, 2 twice','# icon\tg: its own group\'s first pixel\ti: that of everything shown\t0: the icon\'s corner\tin X also: that of everything, hidden or not']
    for half,seed in(('first',10151),('second',10152)):
        for n,t in sheets(f'{o}/{half}/icons',half,random.Random(seed)).items(): L.append(f'{half} {n}'); T.append('\t'.join([f'{half}/{n}',*t])); print(half,n,'g/i',sum(a!=b for a,b in zip(t[0],t[1])),'i/0',sum(a!=b for a,b in zip(t[1],t[2])),'g/0',sum(a!=b for a,b in zip(t[0],t[2])),'twice by i',t[1].count('2'))
    open(o+'/ios.txt','w').write('\n'.join(L)+'\n'); open(o+'/answers.tsv','w').write('\n'.join(T)+'\n')
