"""material.py OUT: icons of our own for blend modes (B), blurred groups (V) and PNG layers (P): OUT/learn, with one thing changed at a time, and random ones to compare once (OUT/check). Also for four cases left open by
opacity.py: light layers in Dark in a group with a setting of its own for Dark (O), faded layers with a gradient or see-through paint in their SVG (G), clip paths (K) and rectangles in scaled layers (S)."""
import json,os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from opacity import SVG,FLAT,cell,colour,hexa,num,rect
MODES=['normal','multiply','screen','overlay','darken','lighten','soft-light','hard-light','plus-darker','plus-lighter']
def png(w,h,at,kind=6,chunks=()):
    """a PNG of its own, 8 bits a channel: at(x, y) gives r, g, b, a"""
    n={0:1,2:3,6:4}[kind]; b=b''.join(b'\0'+b''.join(bytes(at(x,y)[:n]) for x in range(w)) for y in range(h)); c=lambda t,d:struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,kind,0,0,0))+b''.join(c(t,d) for t,d in chunks)+c(b'IDAT',zlib.compress(b,6))+c(b'IEND',b'')
SRGB=[(b'sRGB',b'\0')]
def disc(size,cx,cy,r,rgb,inner=None,scale=1):
    """a filled circle, its edge one pixel soft; `inner` another colour in its right half"""
    def at(x,y):
        d=r-(((x+.5)/scale-cx)**2+((y+.5)/scale-cy)**2)**.5; a=max(0,min(255,round(255*(d*scale+.5)))); return (*(inner if inner and x/scale>cx else rgb),a) if a else (0,0,0,0)
    return png(size,size,at,6,SRGB)
def icon(path,groups,fill):
    """groups: (settings, [(svg body or PNG bytes, settings)]), the uppermost first"""
    d=path+'/Icon.icon'; os.makedirs(d+'/Assets'); G=[]
    for i,(gs,layers) in enumerate(groups):
        L=[]
        for k,(body,ls) in enumerate(layers):
            f=f'g{i}l{k}.'+('svg' if isinstance(body,str) else 'png'); open(f'{d}/Assets/{f}','wb').write((SVG+body+'</svg>\n').encode() if isinstance(body,str) else body); L.append({'image-name':f,'name':f[:-4],**ls})
        G.append({'layers':L,'name':f'G{i}','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False,**gs})
    json.dump({'fill':fill if isinstance(fill,dict) else {'solid':fill},'groups':G,'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)

LIT={'shadow':{'kind':'neutral','opacity':0.5},'specular':True,'lighting':'individual'}; ONE={**LIT,'lighting':'combined'}; CLEAR={**LIT,'translucency':{'enabled':True,'value':0.5}}; TINT={**LIT,'shadow':{'kind':'layer-color','opacity':0.5}}
A=('<circle cx="380.5" cy="420.25" r="190" fill="#3478C8"/>',{}); B=('<rect x="430.25" y="380.5" width="260" height="250" rx="60" fill="#E07A2C"/>',{}); C=('<path d="M640 180L860.5 210L800 400.25Z" fill="#5AB45A"/>',{})
GROUND={'linear-gradient':[colour(.9,.85,.6),colour(.35,.5,.75)]}
on=lambda l,**k:(l[0],{**l[1],**{q.replace('_','-'):v for q,v in k.items()}})
by=lambda k,a,d,t:{k+'-specializations':[{'value':a},{'appearance':'dark','value':d},{'appearance':'tinted','value':t}]}
# stripes, blocks and a point, for what a blur makes of them
BEHIND=''.join(rect(100+64*i,120,32,300,c) for i,c in enumerate(('#FFFFFF','#E03020','#20A040','#2040E0')*3))+rect(100,500,300,400,'#FFFFFF')+rect(500,560,4,300,'#FFFFFF')+rect(600,600,4,4,'#FFFFFF')+rect(700,520,200,360,'#101010')
PANE='<rect x="160" y="200" width="700" height="620" rx="80" fill="#C8D0DC"/>'

def learn(out):
    R=random.Random(311232)
    # colours below, the same 60 places in each: every mode six times, on whole pixels without glass; the lower box is in the same group, in another one, or it is only the icon's fill
    patch=[(hexa(R),hexa(R)) for _ in range(60)]; low=''.join(rect(cell(i)[0]+16,cell(i)[1]+16,64,64,patch[i][0]) for i in range(60))
    tops=lambda **k:[(rect(cell(i)[0]+48,cell(i)[1]+48,64,64,patch[i][1]),{**FLAT,'blend-mode':MODES[i%10],**k}) for i in range(60)]
    back=colour(.31,.62,.18)
    icon(out+'/B00',[({},tops()+[(low,dict(FLAT))])],back); icon(out+'/B01',[({},tops()),({},[(low,dict(FLAT))])],back); icon(out+'/B02',[({},tops(opacity=.5)+[(low,dict(FLAT))])],back)
    icon(out+'/B03',[({},tops(fill={'solid':colour(.7,.3,.5)})+[(low,dict(FLAT))])],back); icon(out+'/B04',[({'opacity':.6},tops()+[(low,dict(FLAT))])],back)
    # a group's mode, three at a time: eight colours each over a lower group's
    for s in range(3): icon(f'{out}/B{10+s}',[({'blend-mode':m},[(''.join(rect(cell(8*q+i)[0]+48,cell(8*q+i)[1]+48,64,64,patch[8*q+i][1]) for i in range(8)),dict(FLAT))]) for q,m in enumerate(MODES[3*s+1:3*s+4])]+[({},[(low,dict(FLAT))])],back)
    # glass
    for i,m in enumerate(['screen','lighten','multiply','plus-darker','overlay','darken']): icon(f'{out}/B{20+i}',[(LIT,[on(B,blend_mode=m),A,C])],GROUND)
    for i,m in enumerate(['darken','screen','multiply']): icon(f'{out}/B{26+i}',[({**LIT,'blend-mode':m},[B]),(LIT,[A,C])],GROUND)
    icon(out+'/B29',[(ONE,[on(B,blend_mode='screen'),A,C])],GROUND); icon(out+'/B30',[(CLEAR,[on(B,blend_mode='screen'),A,C])],GROUND); icon(out+'/B31',[(TINT,[on(B,blend_mode='screen',opacity=.5),A,C])],GROUND)
    icon(out+'/B32',[(LIT,[B,on(A,blend_mode='multiply'),C])],GROUND); icon(out+'/B33',[(LIT,[on(B,**by('blend-mode','screen','lighten','plus-darker')),A,C])],GROUND)
    # blur: a pane over stripes, one value after another, then one setting changed
    below=({},[(BEHIND,dict(FLAT))]); pane=lambda g,*l:[(g,list(l) or [(PANE,{})]),below]; clear=lambda v,b:{**LIT,'translucency':{'enabled':v is not None,'value':v or 0},'blur-material':b}; dark=colour(.12,.2,.3)
    for i,(v,b) in enumerate([(1,1),(1,.5),(1,.3),(1,.15),(1,.05),(1,0),(1,None),(.5,1),(.5,.5),(.5,.3),(.2,.5),(None,1),(None,.5),(None,0)]): icon(f'{out}/V{i:02}',pane(clear(v,b)),dark)
    bare={'shadow':{'kind':'none','opacity':.5},'specular':False}
    for i,(g,l) in enumerate([({**clear(1,.5),**bare},[]),({**clear(None,.5),**bare},[]),({**clear(.5,.5),'opacity':.5},[]),(clear(.5,.5),[(PANE,{'opacity':.5})]),(clear(.5,.5),[(PANE,dict(FLAT))]),({**clear(.5,.5),'lighting':'combined'},[B,A,C]),(clear(.5,.5),[B,A,C]),
        (clear(.5,.5),[on(B,**FLAT),A,C]),(clear(.5,.5),[(PANE,{'fill':{'solid':colour(.8,.25,.35)}})]),({**clear(.5,.5),'shadow':{'kind':'layer-color','opacity':.5}},[]),({**clear(.5,None),**by('blur-material',.2,.6,1)},[]),({**clear(1,.5),'refractivity':1},[])]):
        g={k:v for k,v in g.items() if not(k=='blur-material' and 'blur-material-specializations' in g)}; icon(f'{out}/V{20+i}',pane(g,*l),dark)
    icon(out+'/V32',[(clear(.5,.5),[(PANE,{})])],GROUND); icon(out+'/V33',[(clear(.5,.4),[B]),(clear(.5,.8),[(PANE,{})]),below],dark)
    # PNG layers: the circle as a picture, once as large as the icon, with its own size, its own colours, soft, and beside SVG layers
    D=disc(1024,380,420,190,(0x34,0x78,0xC8)); D2=disc(1024,380,420,190,(0x34,0x78,0xC8),(0xE0,0x7A,0x2C)); own={'fill':{'solid':colour(.8,.25,.35)}}
    soft=png(1024,1024,lambda x,y:(0x5A,0xB4,0x5A,max(0,min(255,int(255-abs(((x-512)**2+(y-512)**2)**.5-200)*2)))),6,SRGB); full=png(1024,1024,lambda x,y:(x//4,y//4,128),2); grey=png(1024,1024,lambda x,y:(255 if (x//64+y//64)%2 else 90,),0)
    small=disc(512,190,210,95,(0x34,0x78,0xC8)); odd=disc(757,380,420,190,(0x34,0x78,0xC8)); big=disc(2048,380,420,190,(0x34,0x78,0xC8),scale=2)
    for i,(g,l) in enumerate([(LIT,[(D,{})]),(LIT,[('<circle cx="380" cy="420" r="190" fill="#3478C8"/>',{})]),(LIT,[(D,dict(FLAT))]),(LIT,[(D2,{})]),(LIT,[(D2,own)]),(LIT,[(D2,{'opacity':.5})]),(LIT,[(soft,{})]),(LIT,[(soft,dict(FLAT))]),(LIT,[(full,{})]),(LIT,[(grey,{})]),(LIT,[(small,{})]),
        (LIT,[(odd,{})]),(LIT,[(big,{})]),(LIT,[(D,{'position':{'scale':.8,'translation-in-points':[30,-12]}})]),(LIT,[(odd,{'position':{'scale':1.35,'translation-in-points':[7.5,12]}})]),(LIT,[(small,{**FLAT,'position':{'scale':1.7,'translation-in-points':[3.3,-8]}})]),
        (LIT,[B,(D,{}),C]),(LIT,[(D,{}),B,C]),(ONE,[B,(D,{}),C]),(CLEAR,[B,(D,{}),C]),(TINT,[(D2,{}),B]),(LIT,[(D,dict(FLAT)),B]),({**LIT,'opacity':.5},[(D2,{}),B]),(LIT,[(D2,{'blend-mode':'screen'}),B])]): icon(f'{out}/P{i:02}',[(g,l)],GROUND)

def left(out):
    """the four open cases, one thing changed at a time"""
    blue=colour(.08,.27,.88); light={'fill':{'solid':colour(.75,.75,.97)}}; red={'fill':{'solid':colour(.52,.12,.28)}}; H={'opacity':.5}
    dark=lambda k,v,d,t=None:{k+'-specializations':[{'value':v},{'appearance':'dark','value':d}]+([{'appearance':'tinted','value':t}] if t is not None else [])}
    at=[on(B,**light),on(A,**red)]; bare={k:v for k,v in LIT.items() if k!='shadow'}
    for i,(g,l) in enumerate([(LIT,at),({**LIT,**dark('opacity',1,.42)},at),({**LIT,**dark('opacity',1,1)},at),({**LIT,'opacity-specializations':[{'value':1},{'appearance':'tinted','value':.42}]},at),({**LIT,**H},at),({**bare,**dark('shadow',LIT['shadow'],{'kind':'neutral','opacity':.9})},at),
        ({**LIT,**dark('specular',True,False)},at),({**LIT,**dark('translucency',{'enabled':False,'value':0},{'enabled':True,'value':.5})},at),({**LIT,**dark('hidden',False,False)},at),({**LIT,**dark('opacity',1,.42)},[on(B,**light,**dark('opacity',1,.42)),on(A,**red)]),({**LIT,**dark('opacity',1,.42)},[('<rect x="430.25" y="380.5" width="260" height="250" rx="60" fill="#F0F0FF"/>',{}),on(A,**red)])]):
        g={k:v for k,v in g.items() if not(k in('specular','translucency') and k+'-specializations' in g)}; icon(f'{out}/O{i:02}',[(g,l)],blue)
    icon(out+'/O11',[({**LIT,**dark('opacity',1,.42)},[on(B,**light)]),(LIT,[on(C,**light),on(A,**red)])],blue)
    two='<linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#E07A2C"/><stop offset="1" stop-color="#3478C8"/></linearGradient>'; see=two.replace('"#3478C8"','"#3478C8" stop-opacity=".2"'); b=lambda f,d='':(d+f'<rect x="430.25" y="380.5" width="260" height="250" rx="60" {f}/>',{}); dot='<circle cx="640" cy="640" r="90.5" fill="#8844BB"/>'
    for i,l in enumerate([b('fill="url(#g)"',two),b('fill="url(#g)"',see),b('fill="#E07A2C" fill-opacity=".6"')]):
        icon(f'{out}/G{i}0',[(LIT,[on(l,**H),A,C])],GROUND); icon(f'{out}/G{i}1',[(LIT,[on((l[0]+dot,{}),**H),A,C])],GROUND)
    clip=lambda body,c:f'<clipPath id="c">{c}</clipPath><g clip-path="url(#c)">{body}</g>'; half=clip(B[0],rect(430.25,380.5,170.5,180.25,'#000')); round_=clip(B[0],'<circle cx="560" cy="505" r="140.5"/>'); apart=clip(B[0],rect(460.5,410.25,170.5,180.25,'#000')); W={'fill':{'solid':colour(.8,.25,.35)}}
    for i,l in enumerate([[(half,dict(FLAT))],[(half+dot,{**FLAT,**W})],[(apart+dot,{**FLAT,**W})],[(round_+dot,{**FLAT,**W})],[(half+dot,{**FLAT,**W}),(C[0]+dot.replace('640','300'),{**FLAT,**W})],[(half+dot,{**FLAT,**H})],[(half,dict(FLAT)),A,C],[(half,{}),A,C],[(round_,dict(H)),A,C]]): icon(f'{out}/K{i:02}',[(LIT,l)],GROUND)
    box=lambda x,y,w,h,rx,**k:[(f'<rect x="{num(x)}" y="{num(y)}" width="{num(w)}" height="{num(h)}"'+(f' rx="{num(rx)}"' if rx else '')+' fill="#E07A2C"/>',k)]; to=lambda q,x=0,y=0:{'position':{'scale':q,'translation-in-points':[x,y]}}
    for i,l in enumerate([box(312.125,400.625,350,273.625,17.125),box(312.125,400.625,350,273.625,17.125,**to(.8)),box(312.125,400.625,350,273.625,17.125,**to(.8,35.31,6.28)),box(312,402,350,270,20,**to(.8)),box(312.125,400.625,350,273.625,0,**to(.8)),box(312.125,400.625,350,273.625,17.125,**to(.8),**FLAT),box(312.125,400.625,350,273.625,17.125,**to(.93,.6,-14.4)),box(312.125,400.625,350,273.625,17.125,**to(1,.3,.7)),box(312.125,400.625,350,273.625,17.125,**to(1.25))]): icon(f'{out}/S{i:02}',[(LIT,l)],GROUND)

def kept(path,R,kind):
    """one of the four open cases with random numbers; D is O with an opacity for Dark"""
    u=lambda a,b:R.randrange(int(a*8),int(b*8))/8; q=lambda f,d='':d+R.choice([f'<rect x="{num(u(150,400))}" y="{num(u(150,400))}" width="{num(u(150,420))}" height="{num(u(150,420))}" rx="{num(u(0,60))}" {f}/>',f'<circle cx="{num(u(350,650))}" cy="{num(u(350,650))}" r="{num(u(80,230))}" {f}/>'])
    g=dict(R.choice([LIT,ONE,CLEAR,TINT])); fill=GROUND; pale=lambda:{'fill':{'solid':colour(*(R.uniform(.72,1) for _ in range(3)))}}; deep=lambda:{'fill':{'solid':colour(*(R.uniform(0,.6) for _ in range(3)))}}
    if kind in 'OD':
        fill=colour(R.uniform(0,.3),R.uniform(0,.4),R.uniform(.7,1)); k='opacity' if kind=='D' else R.choice(['opacity','opacity','specular','shadow']); v={'opacity':[round(R.uniform(.3,1),2) for _ in(0,1)],'specular':[True,False],'shadow':[LIT['shadow'],{'kind':'neutral','opacity':.9}]}[k]; g.pop(k,0); g[k+'-specializations']=[{'value':v[0]},{'appearance':'dark','value':v[1]}]
        L=[(q('fill="#808080"'),pale()),(q('fill="#808080"'),R.choice([pale,deep])())]
    if kind=='G':
        d=f'<linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="{hexa(R)}"/><stop offset="1" stop-color="{hexa(R)}" stop-opacity="{num(R.choice([1,u(.25,.9)]))}"/></linearGradient>'
        L=[(q('fill="url(#g)"',d)+(q(f'fill="{hexa(R)}"') if R.random()<.5 else ''),{'opacity':round(R.uniform(.2,.9),2)}),(q(f'fill="{hexa(R)}"'),{})]
    if kind=='K':
        L=[('<clipPath id="c">'+q('fill="#000"')+'</clipPath><g clip-path="url(#c)">'+q(f'fill="{hexa(R)}"')+'</g>'+q(f'fill="{hexa(R)}"'),{**FLAT,**deep()}),(q(f'fill="{hexa(R)}"')+q(f'fill="{hexa(R)}"'),{**FLAT,**pale()})]
    if kind=='S':
        L=[(q(f'fill="{hexa(R)}"'),{'position':{'scale':round(R.uniform(.7,1.2),2),'translation-in-points':[round(R.uniform(-30,30),2) for _ in(0,1)]}}) for _ in range(2)]
    icon(path,[(g,L)],fill)

def anything(path,R,has="VBP"):
    """a random icon of one to three groups with blurs (V), blend modes (B) and PNG layers (P)"""
    p=lambda q:R.random()<q; u=lambda a,b:R.randrange(int(a*8),int(b*8))/8; paint=lambda:{'solid':colour(*(R.random() for _ in range(3)))} if p(.7) else {'linear-gradient':[colour(*(R.random() for _ in range(3))) for _ in range(2)]}
    def shape():
        x,y,w,h=u(130,600),u(130,600),u(80,360),u(80,360); f=f'fill="{hexa(R)}"' if p(.75) else f'stroke="{hexa(R)}" stroke-width="{num(u(4,40))}"'
        return R.choice([f'<rect x="{num(x)}" y="{num(y)}" width="{num(w)}" height="{num(h)}" rx="{num(u(0,40))}" {f}/>',f'<circle cx="{num(x+w/2)}" cy="{num(y+w/2)}" r="{num(w/2)}" {f}/>',f'<path d="M{num(x)} {num(y)}L{num(x+w)} {num(y+u(0,80))}L{num(x+u(0,80))} {num(y+h)}Z" {f}/>'])
    def picture():
        s=R.choice([1024,1024,757,512]); r=R.randrange(s//10,s//4); rgb=lambda:tuple(R.randrange(256) for _ in range(3)); return disc(s,R.randrange(r,s-r),R.randrange(r,s-r),r,rgb(),rgb() if p(.4) else None)
    G=[]
    for g in range(R.choice([1,2,2,3])):
        L=[]
        for l in range(R.choice([1,2,3])):
            s={}
            if p(.2): s['glass']=False
            if p(.2): s['opacity']=round(R.uniform(.05,.95),2)
            if 'B' in has and p(.35 if len(has)>1 else .7): s['blend-mode']=R.choice(MODES)
            if p(.3): s['fill']=paint()
            if p(.25): s['position']={'scale':round(R.uniform(.7,1.05),2),'translation-in-points':[round(R.uniform(-40,40),2) for _ in(0,1)]}
            L.append((picture() if 'P' in has and p(.3 if len(has)>1 else .7) else ''.join(shape() for _ in range(R.choice([1,1,2,3]))),s))
        s={'shadow':{'kind':R.choice(['neutral','neutral','layer-color','none']),'opacity':round(R.uniform(.1,1),2)},'lighting':R.choice(['individual','combined']),'specular':p(.8),'translucency':{'enabled':p(.6),'value':round(R.random(),2)}}
        if 'V' in has and p(.6 if len(has)>1 else .9): s['blur-material']=R.choice([.05,.15,.3,.5,.5,1,round(R.random(),2)])
        if 'B' in has and p(.15): s['blend-mode']=R.choice(MODES)
        if p(.15): s['opacity']=round(R.uniform(.1,.95),2)
        G.append((s,L))
    icon(path,G,paint())

if __name__=='__main__':
    o=sys.argv[1]; learn(o+'/learn'); left(o+'/learn')
    for where,seed,n in(('learn',61507,2),('check',94723,6)):
        # some with one of the three only, and as many again with any of them
        R=random.Random(str(seed)); kinds=['V']*n+['B']*n+['P']*n+['VBP']*(3*n)
        for i,has in enumerate(kinds): anything(f'{o}/{where}/U{seed}x{i:02}',R,has)
    for kind in 'OGKSD':
        R=random.Random(f'94723{kind}')
        for i in range(4 if kind=='D' else 3): kept(f'{o}/check/{kind}94723x{i:02}',R,kind)
