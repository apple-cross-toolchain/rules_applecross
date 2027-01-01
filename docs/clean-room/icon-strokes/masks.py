"""masks.py OUT: icons of our own whose SVG layers use <mask> and mix-blend-mode, each alone in a layer.

V  flat, 20 cells each: a plain square behind a mask of its own kind: what a mask's greys, colours, opacity, units and bounds come to
E  flat: curved shapes with holes and cuts by black and white shapes in masks, off whole pixels: how edges come out
G  glass: the same as E, one shape to a layer: what the glass takes for the shape's edge
H  glass: a grey shape in the mask, for which there is no guess yet
K  as E, in a layer with a fill of its own
S  glass: dashed lines with a hole, by a white sheet and a black shape in the mask
M  flat, and N, glass: shapes over each other with a blend mode, on a path, on a group and as an attribute"""
import math,os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,LIT,colour,icon
MODES='multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity plus-lighter'.split()
GROUND={'solid':colour(.9,.88,.8)}
def sheets(out,half,R):
    v=lambda a,b:round(R.uniform(a,b),2); hexa=lambda *c:'#'+''.join('%02X'%q for q in c); dark=lambda:hexa(*(R.randrange(20,170) for _ in range(3))); grey=lambda a,b:hexa(*[R.randrange(a,b)]*3)
    def blob(x,y,r,fill,extra=''):
        n=R.randrange(5,9); p=[(x+r*R.uniform(.7,1)*math.cos(2*math.pi*k/n),y+r*R.uniform(.7,1)*math.sin(2*math.pi*k/n)) for k in range(n)]; m=lambda a,b:((a[0]+b[0])/2,(a[1]+b[1])/2); s=m(p[-1],p[0])
        return f'<path d="M{s[0]:.2f} {s[1]:.2f}'+''.join('Q%.2f %.2f %.2f %.2f'%(*p[k],*m(p[k],p[(k+1)%n])) for k in range(n))+f'Z" fill="{fill}"{extra}/>'
    def values():
        o=[]; S=160
        def cell(k,mask,body=None,attrs='maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"',more='',pre=''):
            x,y=52+190*(k%5),142+190*(k//5); w=lambda s:s.replace('@X',str(x)).replace('@Y',str(y)).replace('@M',str(x+80)).replace('@N',str(y+80))
            o.append(w(f'{pre}<mask id="m{k}" {attrs}>{mask}</mask>'+(body or f'<rect x="@X" y="@Y" width="{S}" height="{S}" fill="{dark()}" mask="url(#m{k})"{more}/>')))
        full=lambda c,m='':f'<rect x="@X" y="@Y" width="{S}" height="{S}" fill="{c}"{m}/>'; part=lambda c,m='':f'<rect x="@X" y="@Y" width="80" height="{S}" fill="{c}"{m}/>'; U='maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"'
        cell(0,full(grey(20,90))+part(grey(90,160))); cell(1,full(grey(160,210))+part(grey(210,250)))
        cell(2,full(hexa(R.randrange(120,256),0,0))+part('#FF0000')); cell(3,full(hexa(0,R.randrange(120,256),0))+part('#00FF00')); cell(4,full(hexa(0,0,R.randrange(120,256)))+part('#0000FF')); cell(5,full(dark())+part(dark()))
        a=v(.2,.8); cell(6,full('#FFFFFF',f' fill-opacity="{a}"')+part('#FFFFFF')); cell(7,full('#FFFFFF')+part('#000000',f' fill-opacity="{a}"'))
        cell(8,full(dark())+part('#000000'),attrs=U+' mask-type="alpha"'); cell(9,full(dark())+part('#000000',f' opacity="{a}"'),attrs=U+' style="mask-type:alpha"')
        cell(10,full(grey(60,200))+part(grey(60,200)),attrs=U+' color-interpolation="linearRGB"')
        cell(11,f'<rect x="0" y="0" width="1024" height="1024" fill="#FFFFFF"/>',attrs=f'x="{v(.1,.3)}" y="{v(.1,.3)}" width="{v(.4,.6)}" height="{v(.4,.6)}"')
        cell(12,f'<circle cx=".5" cy=".5" r="{v(.25,.45)}" fill="#FFFFFF"/>',attrs='maskContentUnits="objectBoundingBox"')
        cell(13,full('url(#g)'),pre=f'<linearGradient id="g"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="{grey(0,80)}"/></linearGradient>')
        b=v(.3,.8); cell(14,full('#FFFFFF')+part(grey(60,200)),more=f' opacity="{b}"')
        cell(15,part('#FFFFFF'),f'<g mask="url(#m15)"><rect x="@X" y="@Y" width="100" height="100" fill="{dark()}"/><circle cx="@M" cy="@N" r="70" fill="{dark()}"/></g>')
        cell(16,full('#FFFFFF',' mask="url(#m0b)"'),pre='<mask id="m0b" maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024">'+part(grey(100,250))+'</mask>')
        t=R.randrange(5,40); cell(17,'<rect x="-50" y="-50" width="70" height="100" fill="#FFFFFF"/>',f'<rect x="-50" y="-50" width="100" height="100" fill="{dark()}" mask="url(#m17)" transform="translate(@M @N) rotate({t})"/>',attrs='maskUnits="userSpaceOnUse" x="-100" y="-100" width="200" height="200"')
        cell(18,''); cell(19,full('#FFFFFF'),f'<rect x="@X" y="@Y" width="{S}" height="{S}" fill="{dark()}" mask="url(#none)"/>')
        R_=[c for c in o]; return ''.join(R_)
    U='maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"'; sheet='<rect x="0" y="0" width="1024" height="1024" fill="#FFFFFF"/>'
    def one(k,x,y,r,kind):
        hole=lambda c:blob(x+v(-.3,.3)*r,y+v(-.3,.3)*r,r*.6,c); q=v(0,1)
        m={'hole':sheet+hole('#000000'),'cut':blob(x+r*.5,y+v(-.3,.3)*r,r*.9,'#FFFFFF'),'two':sheet+hole('#000000')+blob(x-r*.6,y,r*.4,'#000000'),'grey':sheet+hole(grey(70,190))}[kind]
        return f'<mask id="k{k}" {U}>{m}</mask>'+blob(x,y,r,dark(),f' mask="url(#k{k})"')
    def edges(): return ''.join(one(k,222+290*(k%3)+v(-5,5),222+290*(k//3)+v(-5,5),v(100,125),('hole','cut','two')[k%3]) for k in range(9))
    def stripes():
        d=R.randrange(50,90); x,y=v(480,540),v(480,540)
        return f'<mask id="s" {U}>{sheet}{blob(x,y,v(260,340),"#000000")}</mask><g mask="url(#s)"><line transform="rotate({R.randrange(-60,-20)})" x1="0" y1="-2048" x2="0" y2="2048" stroke="{dark()}" stroke-width="4096" stroke-dasharray="{d} {d}"/></g>'
    def modes(few):
        o=[]
        for k in range(4 if few else 16):
            n,s=(2,420) if few else (4,210); x,y=100+s*(k%n),100+s*(k//n); r=s*.27; m=R.choice(MODES) if few else MODES[k]; a=[f' style="mix-blend-mode:{m}"',f' mix-blend-mode="{m}"'][k%4==3]
            low=f'<rect x="{x+v(0,1)}" y="{y+v(0,1)}" width="{s*.6:.1f}" height="{s*.6:.1f}" fill="{dark()}"/>'; c=(x+s*.55,y+s*.55)
            o.append(low+(f'<g{a}>{blob(*c,r,dark())}{blob(c[0]-r*.4,c[1],r*.6,dark())}</g>' if k%4==1 else blob(*c,r,'none',f' stroke="{dark()}" stroke-width="{v(8,20)}"{a}') if k%4==2 else blob(*c,r,dark(),a)))
        return ''.join(o)
    K=[0] if half=='first' else [1,2]
    for k in K:
        flat=lambda n,b:icon(f'{out}/{n}{k}',[({},[(b,FLAT)])],GROUND); flat('V',values()); flat('E',edges()); flat('M',modes(False)); icon(f'{out}/K{k}',[({},[(edges(),{**FLAT,'fill':{'solid':colour(*(R.uniform(.2,.8) for _ in range(3)))}})])],GROUND)
        for n,b in(('G',[one(j,300+420*j,330+330*j,v(200,260),('hole','cut')[j]) for j in range(2)]),('S',[stripes()]),('N',[modes(True)])): icon(f'{out}/{n}{k}',[(LIT,[(q,{}) for q in b])],GROUND)
    icon(f'{out}/H{K[0]}',[(LIT,[(one(0,510+v(-9,9),510+v(-9,9),v(300,360),'grey'),{})])],GROUND)
if __name__=='__main__':
    o=sys.argv[1]; L=[]
    for half,seed in(('first',10161),('second',10162)):
        sheets(f'{o}/{half}/icons',half,random.Random(seed)); L+=[f'{half} {n}' for n in sorted(os.listdir(f'{o}/{half}/icons'))]
    open(o+'/ios.txt','w').write('\n'.join(L)+'\n'); print(len(L))
