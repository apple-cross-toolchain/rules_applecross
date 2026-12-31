"""macedge.py OUT: icons of our own for what macOS draws differently from the iPhone, small sizes above all. OUT/learn and OUT/keep are the same sheets with other numbers, one thing changed from a sheet to the next;
OUT/rlearn and OUT/rkeep are random icons (material.py's). Every one is drawn for macOS; the names in OUT/ios.txt are drawn for the iPhone too."""
import json,os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import A,B,BEHIND,C,CLEAR,FLAT,GROUND,LIT,MODES,ONE,PANE,anything,colour,disc,icon,num,on,rect
P=1024/52          # a pixel of the smallest canvas with tables, in units of the icon's 1,024
BARE={'shadow':{'kind':'none','opacity':.5},'specular':True,'lighting':'individual'}; BOTH={**BARE,'lighting':'combined'}
INK='#404040'; DARK=colour(.05,.05,.05)
f=lambda v:f'{v:.6f}'.rstrip('0').rstrip('.')
def places(R,n=36):
    """n squares of the grid, each with its near sides one n-th of a pixel further on than the last one's, across and down in different orders"""
    step=1.0/n; a=R.random()*step; down=list(range(n)); R.shuffle(down)
    return [((7+7*(i%6))*P+(a+i*step)*P,(7+7*(i//6))*P+(a+down[i]*step)*P) for i in range(n)]
def box(x,y,w,h,rx=0): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}"{f" rx=%s{f(rx)}%s"%(chr(34),chr(34)) if rx else ""} fill="{INK}"/>'
def sheets(out,R):
    names=[]; ios=[]
    def put(n,groups,fill=DARK,phone=False): icon(f'{out}/{n}',groups,fill); names.append(n); ios.extend([n]*phone)
    at=places(R); w=(3.5+R.random()/36)*P; rx=round(R.uniform(10,16),3); full=rect(R.randrange(60,80),R.randrange(60,80),880,880,'#303030')
    plain=[box(x,y,w,w) for x,y in at]; round_=[box(x,y,w,w,rx) for x,y in at]; dots=[f'<circle cx="{f(x+w/2)}" cy="{f(y+w/2)}" r="{f(w/2)}" fill="{INK}"/>' for x,y in at]
    lean=[(lambda t:f'<path d="M{f(x)} {f(y)}L{f(x+w)} {f(y+t*w)}L{f(x+w-t*w)} {f(y+w+t*w)}L{f(x-t*w)} {f(y+w)}Z" fill="{INK}"/>')((i+.5)/40) for i,(x,y) in enumerate(at)]
    # E: light on dark grey shapes: one layer of 36, then each shape a layer of its own, then over a lower layer that shows round them, then beside one that doesn't, then in two layers lit as one
    for k,s in enumerate((plain,round_,dots,lean)):
        put(f'E{k}0',[(BARE,[(''.join(s),{})])]); put(f'E{k}1',[(BARE,[(q,{}) for q in s])]); put(f'E{k}2',[(BARE,[(''.join(s),{}),(full,{})])]); put(f'E{k}3',[(BARE,[(''.join(s),{}),(rect(900,900,60,60,'#303030'),{})])]); put(f'E{k}4',[(BOTH,[(''.join(s[::2]),{}),(''.join(s[1::2]),{})])])
    put('E05',[({**BARE,'specular':False},[(''.join(plain),{})])]); put('E06',[(BARE,[(q,{}) for q in plain[:18]]+[(full,{})])])
    # one rectangle alone, its far side in five places
    for i in range(5): x,y=(230.5+R.random()*P for _ in(0,1)); put(f'H{i}',[(BARE,[(box(x,y,20*P+i*P/5,20*P+i*P/5,rx*3 if i%2 else 0),{})])])
    # N: nothing but the fill and a dot without glass: the icon's own edge, its shadow and its rims at 32 and 16
    dot=(f'<circle cx="512" cy="512" r="6" fill="{INK}"/>',dict(FLAT))
    for i,c in enumerate([(0,0,0),(1,1,1),(.5,.5,.5),(.3,.3,.3),(.8,.1,.1),(.1,.3,.9)]): put(f'N{i}',[({},[dot])],colour(*c))
    put('N6',[({},[dot])],{'automatic-gradient':colour(.2,.5,.9)}); put('N7',[({},[dot])],GROUND)
    # F: without glass: a layer's own gradient fill, thin strokes, a stroke's ends
    G={'fill':{'linear-gradient':[colour(*(R.random() for _ in range(3))) for _ in(0,1)]}}
    put('F0',[({},[(''.join(plain),{**FLAT,**G})])]); put('F1',[({},[(PANE,{**FLAT,**G})])]); put('F2',[(LIT,[(PANE,G)])])
    put('F3',[({},[(''.join(f'<path d="M{f(80+26*i+i/36*P)} 100L{f(80+26*i+i*i/9)} 900" stroke="#FFFFFF" stroke-width="{f(1+i/2)}"/>' for i in range(32)),dict(FLAT))])]); put('F4',[(LIT,[(''.join(f'<path d="M{f(100+100*i)} {f(120+i/9*P)}C{200+90*i} 300 {60+90*i} 700 {f(120+95*i)} 880" stroke="#4080C0" stroke-width="{f(6+3*i)}"/>' for i in range(8)),{})])])
    # S: far sides that end a sliver past a whole pixel, two rectangles to a layer with a fill of its own
    eps=[round(.00005+.0001*(i+R.random()/2),6) for i in range(20)]
    put('S0',[({},[(rect(100+200*(i%4),100+170*(i//4),150,60,'#000')+f'<rect x="{100+200*(i%4)}" y="{170+170*(i//4)}" width="{150+e:.6f}" height="{50+e:.6f}" fill="#000"/>',{**FLAT,'fill':{'solid':colour(.9,.9,.9)}}) for i,e in enumerate(eps)])],phone=True)
    # R: rectangles with round corners in layers with a fill of their own: glass and scale changed in turn
    own={'fill':{'solid':colour(.75,.3,.35)}}; to=lambda q:{'position':{'scale':q,'translation-in-points':[7.3,-11.6]}}; r1=box(300.3,280.7,330.4,260.9,rx*2)
    for i,k in enumerate([own,{**own,**to(.8)},{**own,**to(.8),**FLAT},{**own,**to(1.2)},to(.8),{**own,**FLAT}]): put(f'R{i}',[(LIT,[(r1,k)])],GROUND,True)
    # V: blur and the settings beyond 0 to 1
    below=({},[(BEHIND,dict(FLAT))]); clear=lambda b,v=1:{**LIT,'translucency':{'enabled':v is not None,'value':v or 0},'blur-material':b}; night=colour(.12,.2,.3)
    for i,b in enumerate([0,.05,.15,.3,.5,1]): put(f'V{i}',[(clear(b),[(PANE,{})]),below],night)
    for i,b in enumerate([1.5,2.5,1000,-.5]): put(f'V{6+i}',[(clear(b),[(PANE,{})]),below],night,True)
    for i,(g,l) in enumerate([({'opacity':1.5},{}),({'opacity':-.5},{}),({},{'opacity':1.5}),({},{'opacity':-.5}),({'shadow':{'kind':'neutral','opacity':1.5}},{}),({'shadow':{'kind':'neutral','opacity':-.5}},{}),({'translucency':{'enabled':True,'value':1.5}},{}),({'translucency':{'enabled':True,'value':-.5}},{})]): put(f'W{i}',[({**LIT,**g},[on(B,**l),A,C]),below],night,True)
    # Q: a blurred group's corner on odd and even pixels, across and down, with one layer and with two
    for i in range(4): x,y=300+(i&1),290+(i>>1); put(f'Q{i}',[(clear(.4,.6),[(box(x,y,301,260,30),{})]),below],night,True); put(f'Q{4+i}',[(clear(.4,.6),[(box(x+140,y+120,301,260,30),{}),(box(x,y,280,250,30),{})]),below],night,True)
    # P, B: a picture in glass and without, as large as the icon and not, blend modes over a lower layer and a lower group
    D=disc(1024,380,420,190,(0x34,0x78,0xC8),(0xE0,0x7A,0x2C)); small=disc(512,190,210,95,(0x34,0x78,0xC8))
    for i,l in enumerate([[(D,{})],[(D,dict(FLAT))],[(small,{})],[(D,{'position':{'scale':.8,'translation-in-points':[30,-12]}})],[B,(D,{}),C]]): put(f'P{i}',[(LIT,l)],GROUND)
    for i,m in enumerate(MODES[1:]): put(f'B{i}',[(LIT,[on(B,blend_mode=m),A,C])] if i%2 else [({**LIT,'blend-mode':m},[B]),(LIT,[A,C])],GROUND)
    return names,ios
if __name__=='__main__':
    o=sys.argv[1]; phone=[]
    for where,seed in(('learn',20311),('keep',58427)):
        n,i=sheets(f'{o}/{where}',random.Random(seed)); phone+=[f'{where} {q}' for q in i]
    for where,seed,n in(('rlearn',20311,24),('rkeep',58427,60)):
        R=random.Random(str(seed))
        for i in range(n): anything(f'{o}/{where}/U{seed}x{i:02}',R,['V','B','P','','','VBP'][i%6]); phone.append(f'{where} U{seed}x{i:02}')
    open(o+'/ios.txt','w').write('\n'.join(phone)+'\n')
