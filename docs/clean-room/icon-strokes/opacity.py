"""opacity.py OUT: icons of our own for what a layer's and a group's opacity do and what a layer without glass does in a group with it, one thing changed at a time (OUT/learn), and random ones to
compare once (OUT/check). Also sheets for three things left open before: shapes the icon's edge or a clip path cuts in layers with a fill of their own (E), where the image of layers without one
starts (C), and <line>s of just 2.5 pixels (N)."""
import json,os,random,sys
num=lambda v:f'{v:.4f}'.rstrip('0').rstrip('.')
BLACK='srgb:0.00000,0.00000,0.00000,1.00000'; WHITE={'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}
colour=lambda *c:'srgb:'+','.join('%.5f'%v for v in(*c,1))
hexa=lambda R:'#%06X'%R.randrange(1<<24)
SVG='<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'
def icon(path,groups,fill=BLACK):
    """groups: (settings, [(svg body, settings)]), the uppermost first"""
    d=path+'/Icon.icon'; os.makedirs(d+'/Assets'); G=[]
    for i,(gs,layers) in enumerate(groups):
        L=[]
        for k,(body,ls) in enumerate(layers):
            f=f'g{i}l{k}.svg'; open(f'{d}/Assets/{f}','w').write(SVG+body+'</svg>\n'); L.append({'image-name':f,'name':f[:-4],**ls})
        G.append({'layers':L,'name':f'G{i}','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False,**gs})
    json.dump({'fill':fill if isinstance(fill,dict) else {'solid':fill},'groups':G,'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
FLAT={'glass':False}
rect=lambda x,y,w,h,c,more='':f'<rect x="{num(x)}" y="{num(y)}" width="{num(w)}" height="{num(h)}" fill="{c}"{more}/>'
cell=lambda i:(128*(i%8),128*(i//8))

def learn(out):
    R=random.Random(311231)
    # each cell a layer of two shapes that overlap, on whole pixels, 64 opacities
    pair=lambda i,a,b:rect(cell(i)[0]+16,cell(i)[1]+16,64,64,a)+rect(cell(i)[0]+48,cell(i)[1]+48,64,64,b)
    some=[round((i+1)/65,5) for i in range(64)]; R.shuffle(some); back=colour(.31,.62,.18)
    icon(out+'/L00',[({},[(pair(i,hexa(R),hexa(R)),{**FLAT,'opacity':some[i]}) for i in range(64)])],back)
    icon(out+'/L01',[({},[(pair(i,'#FFFFFF','#FFFFFF'),{**FLAT,'opacity':some[i],'fill':{'solid':colour(*(R.random() for _ in range(3)))}}) for i in range(64)])],back)
    icon(out+'/L02',[({'opacity':o},[(pair(16*g+i,hexa(R),hexa(R)),{**FLAT,**({'opacity':round(R.random(),3)} if i%2 else {})}) for i in range(16)]) for g,o in enumerate((.15,.4,.65,.9))],back)
    icon(out+'/L03',[({'shadow':{'kind':'neutral','opacity':0.8},'opacity':o},[(pair(32*g+4*i+R.randrange(4),hexa(R),hexa(R)),{**FLAT,'opacity':p}) for i,p in enumerate((.2,.5,.8,1,.35,.65,.95,.1))]) for g,o in enumerate((1,.6))],back)
    # three layers of glass: a circle, a rounded square over it and a triangle apart
    A=('<circle cx="380.5" cy="420.25" r="190" fill="#3478C8"/>',{}); B=('<rect x="430.25" y="380.5" width="260" height="250" rx="60" fill="#E07A2C"/>',{}); C=('<path d="M640 180L860.5 210L800 400.25Z" fill="#5AB45A"/>',{})
    B2=(B[0]+'<circle cx="640" cy="640" r="90.5" fill="#8844BB"/>',{})
    on=lambda l,**k:(l[0],{**l[1],**k}); own=lambda l,**k:on(l,fill={'solid':colour(.8,.25,.35)},**k); half=dict(opacity=.5); lit={'shadow':{'kind':'neutral','opacity':0.5},'specular':True,'lighting':'individual'}
    tint={**lit,'shadow':{'kind':'layer-color','opacity':0.5}}; one={**lit,'lighting':'combined'}; clear={**lit,'translucency':{'enabled':True,'value':0.5}}
    cases=[(lit,[B,A,C]),(lit,[on(B,**half),A,C]),(one,[on(B,**half),A,C]),(lit,[own(B,**half),A,C]),(tint,[on(B,**half),A,C]),(lit,[on(B2,**half),A,C]),(clear,[on(B,**half),A,C]),(lit,[on(B,opacity=0),A,C]),(lit,[on(B,opacity=.85),on(A,opacity=.3),C]),
        ({**lit,**half},[B,A,C]),({**tint,**half},[B,A,C]),({**one,**half},[B,A,C]),({**clear,**half},[B,A,C]),({**lit,**half},[on(B,**half),A,C]),
        (lit,[on(B,**FLAT),A,C]),(lit,[B,on(A,**FLAT),C]),(lit,[B,A,on(C,**FLAT)]),(one,[on(B,**FLAT),A,C]),(one,[B,on(A,**FLAT),C]),(tint,[on(B,**FLAT),A,C]),(clear,[B,on(A,**FLAT),C]),(lit,[own(B,**FLAT),A,C]),(lit,[on(B,**FLAT,**half),A,C]),({**lit,**half},[on(B,**FLAT),A,C]),
        ({**lit,**half},[on(l,**FLAT) for l in(B,A,C)]),({**tint},[on(l,**FLAT,**half) for l in(B,A,C)])]
    ground={'linear-gradient':[colour(.9,.85,.6),colour(.35,.5,.75)]}
    for i,(g,l) in enumerate(cases): icon(f'{out}/L{10+i}',[(g,l)],ground)
    # another opacity, or glass, for the dark and the tinted appearance
    by=lambda k,a,d,t:{k+'-specializations':[{'value':a},{'appearance':'dark','value':d},{'appearance':'tinted','value':t}]}
    icon(out+'/L36',[(lit,[on(B,**by('opacity',.6,.3,.9)),on(A,**by('opacity',1,0,.5)),C])],ground); icon(out+'/L37',[({**lit,**by('opacity',.67,1,.4)},[B,A,C])],ground); icon(out+'/L38',[(lit,[on(B,**by('glass',True,False,True)),on(A,**by('glass',False,True,False)),C])],ground)
    icon(out+'/L40',[({**lit,**half},[B]),(lit,[A,C])],ground); icon(out+'/L41',[({**lit,'opacity':.7},[on(B,**FLAT)]),({**lit,**half},[A,C])],ground)

def edges(path,R,clipped=False):
    """layers with a fill of their own whose boxes the icon's edge cuts, or a clip path"""
    L=[]
    for c in R.sample([i for i in range(64) if i%8 in(0,7) or i//8 in(0,7)],24):
        X,Y=cell(c); e=[f'<circle cx="{num(X+x+R.randrange(8)/8)}" cy="{num(Y+y+R.randrange(8)/8)}" r="{num(R.randrange(50,75)/10)}" stroke="#FFFFFF" stroke-width="1"/>' for x,y in((66,66),(92,68),(68,92))]
        if clipped:
            x,y,w,h=X+30.5,Y+30.5,R.randrange(40,90)+.5,R.randrange(20,30)+.5; e.append(f'<clipPath id="c"><rect x="{num(x)}" y="{num(y)}" width="{num(w-R.randrange(5,30))}" height="{num(h-R.randrange(3,12))}"/></clipPath><g clip-path="url(#c)">{rect(x,y,w,h,"#FFFFFF")}</g>')
        else:
            # it leaves the icon by a random length on the cell's outer side
            by=R.randrange(3,90)+.5; long,thick=R.randrange(20,60)+.5,R.randrange(6,14)
            if c%8==0: e.append(rect(-by,Y+R.randrange(30,50)+.5,by+long,thick,'#FFFFFF'))
            elif c%8==7: e.append(rect(1024-long,Y+R.randrange(30,50)+.5,by+long,thick,'#FFFFFF'))
            elif c<8: e.append(rect(X+R.randrange(30,50)+.5,-by,thick,by+long,'#FFFFFF'))
            else: e.append(rect(X+R.randrange(30,50)+.5,1024-long,thick,by+long,'#FFFFFF'))
        R.shuffle(e); L.append((''.join(e),{**FLAT,'fill':WHITE}))
    # and some that nothing cuts
    for c in R.sample([i for i in range(64) if i%8 not in(0,7) and i//8 not in(0,7)],20):
        X,Y=cell(c); L.append((f'<circle cx="{num(X+66+R.randrange(8)/8)}" cy="{num(Y+66+R.randrange(8)/8)}" r="{num(R.randrange(50,75)/10)}" stroke="#FFFFFF" stroke-width="1"/>'+rect(X+R.randrange(20,40)+.5,Y+R.randrange(20,40)+.5,14.5,12.5,'#FFFFFF',' rx="5"'),{**FLAT,'fill':WHITE}))
    R.shuffle(L); icon(path,[({},L)])

def corners(path,R):
    """four groups of a quarter each, whose uppermost and leftmost stroke has a box that begins on another pixel than what is drawn of it"""
    G=[]
    for q in range(4):
        X,Y=512*(q%2),512*(q//2); e=[]
        for i in range(24):
            x,y=X+110+64*(i%6)+R.randrange(8)/8,Y+110+80*(i//6)+R.randrange(8)/8; r=R.randrange(60,200)/10
            e.append(f'<circle cx="{num(x+16)}" cy="{num(y+16)}" r="{num(r)}" stroke="#FFFFFF" stroke-width="{num(R.randrange(8,40)/10)}"/>')
        w=R.randrange(3,24)+R.randrange(8)/8; a,b=X+40+R.randrange(16)+R.randrange(8)/8,Y+40+R.randrange(16)+R.randrange(8)/8; k=R.choice(['curve','curve','dash','mitre','round'])
        d=f'M{num(a+90)} {num(b)}C{num(a+60)} {num(b+R.randrange(4,20))} {num(a+R.randrange(4,20))} {num(b+60)} {num(a)} {num(b+90)}'
        if k=='mitre': d=f'M{num(a+80)} {num(b+14)}L{num(a)} {num(b)}L{num(a+14)} {num(b+80)}'
        e.append(f'<path d="{d}" stroke="#FFFFFF" stroke-width="{num(w)}"'+{'dash':f' stroke-dasharray="{R.randrange(6,20)} {R.randrange(6,20)}" stroke-dashoffset="{R.randrange(1,9)}"','round':' stroke-linecap="round"'}.get(k,'')+'/>')
        s=R.choice([1,1,1,.8,.9,1.1]); at={} if s==1 else {'position':{'scale':s,'translation-in-points':[R.randrange(-4,5),R.randrange(-4,5)]}}
        R.shuffle(e); G.append((at,[(''.join(e),dict(FLAT))]))
    icon(path,G)

def lines(path,R):
    e=[]
    for i in range(196):
        x,y=20+72*(i%14)+R.randrange(80)/10,20+72*(i//14)+R.randrange(80)/10; u,v=R.randrange(80,480)/10,R.choice([0,1,1])*R.randrange(20,480)/10
        if R.random()<.5: u,v=v,u
        if u==v==0: u=13
        e.append(f'<line x1="{num(x)}" y1="{num(y)}" x2="{num(x+u)}" y2="{num(y+v)}" stroke="#FFFFFF" stroke-width="2.5"/>')
    icon(path,[({},[(''.join(e),dict(FLAT))])])

def anything(path,R):
    """a random icon of one to three groups, about half its layers with an opacity and a third without glass"""
    p=lambda q:R.random()<q; u=lambda a,b:R.randrange(int(a*8),int(b*8))/8; paint=lambda:{'solid':colour(*(R.random() for _ in range(3)))} if p(.7) else {'linear-gradient':[colour(*(R.random() for _ in range(3))) for _ in range(2)]}
    def shape():
        x,y,w,h=u(130,600),u(130,600),u(80,360),u(80,360); f=f'fill="{hexa(R)}"' if p(.75) else f'stroke="{hexa(R)}" stroke-width="{num(u(4,40))}"'
        return R.choice([lambda:f'<rect x="{num(x)}" y="{num(y)}" width="{num(w)}" height="{num(h)}" rx="{num(u(0,40))}" {f}/>',lambda:f'<circle cx="{num(x+w/2)}" cy="{num(y+w/2)}" r="{num(w/2)}" {f}/>',lambda:f'<path d="M{num(x)} {num(y)}L{num(x+w)} {num(y+u(0,80))}L{num(x+u(0,80))} {num(y+h)}Z" {f}/>',
            lambda:f'<path d="M{num(x)} {num(y)}C{num(x+w)} {num(y)} {num(x+w)} {num(y+h)} {num(x)} {num(y+h)}Z" {f}/>'])()
    G=[]
    for g in range(R.choice([1,1,2,2,3])):
        L=[]
        for l in range(R.choice([1,2,3,3,4])):
            s={}
            if p(.35): s['glass']=False
            if p(.45): s['opacity']=round(R.uniform(.05,.95),2)
            if p(.15): s['opacity']=R.choice([0,1,1])
            if p(.12): s['opacity-specializations']=[{'value':s.pop('opacity',1)},{'appearance':R.choice(['dark','tinted']),'value':round(R.uniform(0,1),2)}]
            if p(.08): s['glass-specializations']=[{'value':s.pop('glass',True)},{'appearance':R.choice(['dark','tinted']),'value':p(.5)}]
            if p(.4): s['fill']=paint()
            if p(.25): s['position']={'scale':round(R.uniform(.7,1.05),2),'translation-in-points':[round(R.uniform(-40,40),2) for _ in(0,1)]}
            L.append((''.join(shape() for _ in range(R.choice([1,1,2,3]))),s))
        s={'shadow':{'kind':R.choice(['neutral','neutral','layer-color','none']),'opacity':round(R.uniform(.1,1),2)},'lighting':R.choice(['individual','combined']),'specular':p(.8),'translucency':{'enabled':p(.4),'value':round(R.random(),2)}}
        if p(.35): s['opacity']=round(R.uniform(.1,.95),2)
        if p(.12): s['opacity-specializations']=[{'value':s.pop('opacity',1)},{'appearance':R.choice(['dark','tinted']),'value':round(R.uniform(.1,1),2)}]
        G.append((s,L))
    icon(path,G,paint())

if __name__=='__main__':
    o=sys.argv[1]; learn(o+'/learn')
    for where,seed,n in(('learn',50112,(2,1,3,1,10)),('check',86311,(3,1,6,1,24))):
        for kind,make,k in zip('EKCNU',(edges,lambda p,R:edges(p,R,True),corners,lines,anything),n):
            R=random.Random(f'{seed}{kind}')
            for i in range(k): make(f'{o}/{where}/{kind}{seed}x{i:02}',R)
