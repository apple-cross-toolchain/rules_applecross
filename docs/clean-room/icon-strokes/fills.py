"""fills.py OUT SEED: icons of our own of filled paths, white on black without glass, for how the edges' coverage is rounded.

T  small paths of three to five straight sides, three decimals
R  such paths with a corner within 1/128 of a pixel of a row's start, above it and below, as their lowest and as their highest point: which rows an edge counts in
D  large paths (their coverage is taken only at pixels their edges select) with corners on the four sides of a pixel's diamond, in 256ths
C  cubics, Q quadratics, A arcs
L  three layers of one group that share a sheet, and a group of its own below them: which corner the points are counted from
X  paths under a scale, a turn and a move of their SVG's
P  paths through clip paths of slanted sides and curves
O  outlines: dashed and plain strokes along curves, which are filled paths too
H  as D, the corners in odd 512ths, halfway between two 256ths on both axes: which way a half goes
G  T on glass: which corner the coverage is counted from that the glass's light and edge are made of
first/ has one of each to learn from, second/ two of T, C and L and one of the others, to be opened once"""
import math,os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,LIT,colour,icon
W='#FFFFFF'; BLACK=colour(0,0,0)
def sheets(out,half,R,kinds):
    num=lambda v:f'{v:.4f}'.rstrip('0').rstrip('.'); v=lambda a,b:round(R.uniform(a,b),3)
    path=lambda d,more='':f'<path d="{d}" fill="{W}"{more}/>'
    poly=lambda p:'M'+'L'.join(f'{num(x)} {num(y)}' for x,y in p)+'Z'
    def round_about(x,y,s,n): a=R.uniform(0,7); return [(round(x+s*R.uniform(.6,1)*math.cos(a+2*math.pi*k/n),3),round(y+s*R.uniform(.6,1)*math.sin(a+2*math.pi*k/n),3)) for k in range(n)]
    places=lambda n,a=66,b=958:[(a+(b-a)*(c+.5)/n,a+(b-a)*(r+.5)/n) for r in range(n) for c in range(n)]
    def straight(n,f=1): return [path(poly(round_about(x,y,f*400/n,R.randrange(3,6)))) for x,y in places(n)]
    def rows(n):
        o=[]
        for i,(x,y) in enumerate(places(n)):
            p=round_about(x,y,400/n,3); k=(max if i%2 else min)(range(3),key=lambda k:p[k][1]); p[k]=(p[k][0],round(p[k][1])+R.choice([-1,1])*round(R.uniform(0,1/128),5)); o.append('<path d="M'+'L'.join(f'{x:.5f} {y:.5f}' for x,y in p)+f'Z" fill="{W}"/>')
        return o
    def diamond(n,to=256):
        o=[]
        for i,(x,y) in enumerate(places(n)):
            p=round_about(x,y,430/n,4)
            for k in range(4):
                a=R.randrange(1,to//2,to//256); sx,sy=[(-1,-1),(1,-1),(1,1),(-1,1)][(i+k)%4]; p[k]=(math.floor(p[k][0])+.5+sx*a/to,math.floor(p[k][1])+.5+sy*(to//2-a)/to)
            o.append('<path d="M'+'L'.join(f'{x:.9f} {y:.9f}' if to>256 else f'{x:.8f} {y:.8f}' for x,y in p)+f'Z" fill="{W}"/>')
        return o
    def curves(n,c):
        o=[]
        for x,y in places(n):
            s=400/n; q=lambda:f'{num(round(x+s*R.uniform(-1,1),3))} {num(round(y+s*R.uniform(-1,1),3))}'
            if c=='A':
                a,b=round_about(x,y,s,2); r=v(.7,1.6)*s; o.append(path(f'M{num(a[0])} {num(a[1])}A{num(r)} {num(v(.7,1.6)*s)} {R.randrange(0,90)} {R.randrange(2)} {R.randrange(2)} {num(b[0])} {num(b[1])}L{q()}Z'))
            else: o.append(path(f'M{q()}{c}{q()} {q()}'+(f' {q()}' if c=='C' else '')+f'L{q()}Z'))
        return o
    def moved(n):
        o=[]
        for i,(x,y) in enumerate(places(n)):
            p=poly(round_about(0,0,400/n,R.randrange(3,6))) if i%2 else f'M{v(-30,0)} {v(-30,0)}C{v(-30,30)} {v(-30,30)} {v(-30,30)} {v(-30,30)} {v(0,30)} {v(0,30)}L{v(-30,30)} {v(-30,30)}Z'
            o.append(f'<g transform="translate({num(x)} {num(y)}) '+[f'scale({num(v(.4,1.7))})',f'rotate({num(v(0,360))})','',f'matrix({num(v(.6,1.4))} {num(v(-.5,.5))} {num(v(-.5,.5))} {num(v(.6,1.4))} 0 0)'][i%4]+f'">{path(p)}</g>')
        return o
    def clipped(n):
        o=[]
        for i,(x,y) in enumerate(places(n)):
            s=400/n; q=lambda:f'{num(round(x+s*R.uniform(-1,1),3))} {num(round(y+s*R.uniform(-1,1),3))}'
            o.append(f'<clipPath id="c{i}"><path d="'+(poly(round_about(x,y,s,4)) if i%2 else f'M{q()}C{q()} {q()} {q()}L{q()}Z')+f'"/></clipPath>'+path(poly(round_about(x,y,s*1.2,4)),f' clip-path="url(#c{i})"'))
        return o
    def outlines(n):
        o=[]
        for i,(x,y) in enumerate(places(n)):
            s=400/n; q=lambda:f'{num(round(x+s*R.uniform(-.8,.8),3))} {num(round(y+s*R.uniform(-.8,.8),3))}'
            o.append(f'<path d="M{q()}C{q()} {q()} {q()}" fill="none" stroke="{W}" stroke-width="{num(v(2,.12*s+6))}"'+(f' stroke-dasharray="{num(v(6,20))} {num(v(4,12))}"' if i%2 else '')+'/>')
        return o
    for name in kinds:
        t=name[0]; f=dict(FLAT); one=lambda b:[({},[(''.join(b),f)])]
        if t=='L':
            own=lambda a,b,n:[path(poly(round_about(x,y,R.uniform(.2,.5)*(b-a)/n,R.randrange(3,6)))) for x,y in places(n,a,b)]
            g=[({},[(''.join(own(R.randrange(40,200)+.5*i,R.randrange(500,980),5)),f) for i in range(3)]),({},[(''.join(own(R.randrange(300,500),R.randrange(700,980),5)),f)])]
        elif t=='G': g=[(LIT,[(''.join(straight(16)),{})])]
        else: g=one({'T':lambda:straight(12),'R':lambda:rows(11),'D':lambda:diamond(3),'H':lambda:diamond(3,512),'C':lambda:curves(9,'C'),'Q':lambda:curves(9,'Q'),'A':lambda:curves(8,'A'),'X':lambda:moved(10),'P':lambda:clipped(9),'O':lambda:outlines(8)}[t]())
        icon(f'{out}/{half}/icons/{name}',g,BLACK)
if __name__=='__main__':
    out,seed=sys.argv[1],int(sys.argv[2])
    sheets(out,'first',random.Random(seed),[t+'0' for t in 'TRDCQALXPOHG']); sheets(out,'second',random.Random(seed+1),['T1','T2','C1','C2','L1','L2']+[t+'1' for t in 'RDQAXPOHG'])
