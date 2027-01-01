"""darkfill.py OUT: icons of our own for which light layers take the icon's fill in Dark, and for how a PNG layer larger than the icon is stored and drawn.
OUT/first is to learn from, OUT/second has other numbers and mixes the settings at random. Every icon of the first part has a light circle and a dark ellipse in a group.
S and Y: the icon's fill is a colour (S) or written as system-light (Y); 0 nothing else, 1 a blend mode given for Dark on both layers, 2 an opacity of 1 given for Dark, 3 their fill given as
automatic for Dark, 4 both 1 and 3; n without a blur, b with one. E: one more setting each. G: a PNG layer of other sizes, without glass but for G2g, G3g. K and H: the same two parts at random."""
import json,os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,SRGB,colour,png
import material
SOLID={'solid':colour(.55,.85,.7)}; EVEN={'linear-gradient':[colour(.95,.8,.6),colour(.5,.7,.95)]}
dark=lambda k,a,d: {k+'-specializations':([] if a is None else [{'value':a}])+[{'appearance':'dark','value':d}]}
BLEND=dark('blend-mode','normal','normal'); ONE=dark('opacity',1,1); AUTO=dark('fill',None,'automatic')
def icon(path,groups,fill):
    material.icon(path,groups,{}); p=path+'/Icon.icon/icon.json'; d=json.load(open(p)); del d['fill']
    json.dump({'fill-specializations' if isinstance(fill,list) else 'fill':fill,**d},open(p,'w'),indent=1)
def two(R,light='#FFF4D6',deep='#203060',a={},b={}):
    c=lambda lo,hi: round(R.uniform(lo,hi),2); return [(f'<circle cx="{c(300,380)}" cy="{c(330,420)}" r="{c(150,210)}" fill="{light}"/>',a),(f'<ellipse cx="{c(620,700)}" cy="{c(600,680)}" rx="{c(180,250)}" ry="{c(120,200)}" fill="{deep}"/>',b)]
def picture(w,h,kind,R):
    """colours that run evenly, fields of 1 to 8 pixels and a round hole with a soft edge"""
    n=[R.randrange(256) for _ in range(251)]; cx,cy,r=w*R.uniform(.35,.65),h*R.uniform(.35,.65),min(w,h)*R.uniform(.15,.3)
    def at(x,y):
        c=(x*255//(w-1),y*255//(h-1),(x+y)*255//(w+h-2))
        if 8*y//h==2: z=1<<(8*x//w&3); v=n[(x//z*7+y//z*31)%251]; c=(v,255-v,v//2)
        a=max(0,min(255,int(128+(((x-cx)**2+(y-cy)**2)**.5-r)*12)))
        return (*c,a) if kind==6 else c if kind==2 else (c[2],)
    return png(w,h,at,kind,() if kind==0 else SRGB)
def first(out,R):
    N=[]
    def put(n,groups,fill,pl='ios'): icon(f'{out}/{n}',groups,fill); N.append((pl,n))
    for k,fill in(('S',SOLID),('Y','system-light')):
        for i,s in enumerate(({},BLEND,ONE,AUTO,{**BLEND,**AUTO})):
            for b in('n','b'): put(f'{k}{i}{b}',[({'blur-material':.5} if b=='b' else {},two(R,a=s,b=s))],fill)
    for i,(s,g,fill) in enumerate((
        (dark('blend-mode',None,'multiply'),{},SOLID),({'blend-mode':'multiply'},{},SOLID),({'blend-mode-specializations':[{'value':'normal'},{'appearance':'tinted','value':'normal'}]},{},SOLID),({},dark('blend-mode','normal','normal'),SOLID),
        (dark('hidden',False,False),{},SOLID),(dark('glass',True,True),{},SOLID),({},{},[{'value':'system-light'}]),({},{},[{'value':'system-light'},{'appearance':'dark','value':'automatic'}]),
        ({},{'blur-material':1,'shadow':{'kind':'layer-color','opacity':1},'specular':True,'lighting':'combined'},'system-light'),(BLEND,{},EVEN),({'fill':{'solid':colour(.9,.95,1)},**BLEND},{},SOLID),({'fill':{'solid':colour(.9,.95,1)},**AUTO},{},'system-light'))):
        if 'fill' in s and 'fill-specializations' in s: s={'fill-specializations':[{'value':s['fill']}]+s['fill-specializations']}
        put(f'E{i:x}',[(g,two(R,a=s,b=s))],fill)
    for n,w,h,kind,s in(('0',1025,1025,6,FLAT),('1',1100,1100,6,FLAT),('2',1536,1536,6,FLAT),('2g',1536,1536,6,{}),('3',2048,2048,6,FLAT),('3g',2048,2048,6,{}),('4',2048,1024,6,FLAT),('5',1024,1536,6,FLAT),('6',1200,600,6,FLAT),('7',2400,1600,6,FLAT),
        ('8',2048,2048,6,{**FLAT,'position':{'scale':.5,'translation-in-points':[0,0]}}),('9',1400,1400,2,FLAT),('a',1300,1300,0,FLAT)):
        for pl in('ios','mac'):
            if pl=='ios': put('G'+n,[({},[(picture(w,h,kind,R),s)])],SOLID)
            else: N.append((pl,'G'+n))
    return N
def second(out,R):
    N=[]; u=lambda a,b: round(R.uniform(a,b),3)
    for i in range(18):
        fill=R.choice([SOLID,EVEN,'system-light','system-light','automatic',{'solid':colour(u(.5,1),u(.5,1),u(.5,1))}]); G=[]
        for _ in range(R.choice((1,2))):
            g={}
            if R.random()<.35: g['blur-material']=u(.1,1)
            if R.random()<.25: g.update(dark('opacity',u(.5,1),u(.5,1)))
            if R.random()<.25: g.update(dark('blend-mode','normal','normal'))
            def s():
                l={}
                if R.random()<.35: l.update(dark('blend-mode',R.choice((None,'normal')),R.choice(('normal','normal','multiply'))))
                if R.random()<.2: l.update(dark('opacity',1,u(.5,1)))
                f=R.random(); own={'solid':colour(u(.9,1),u(.9,1),u(.9,1))}
                if f<.3: l.update(AUTO)
                elif f<.45: l['fill']=own
                elif f<.6: l.update(dark('fill',own,'automatic'))
                return l
            G.append((g,two(R,a=s(),b=s())))
        icon(f'{out}/K{i:02}',G,fill); N.append(('ios',f'K{i:02}'))
    for i in range(8):
        w=R.randint(1030,2600); h=w if i%2 else R.randint(700,2600); s=dict(FLAT) if i<5 else {}
        if i%3==2: s['position']={'scale':u(.5,1.2),'translation-in-points':[u(-40,40),u(-40,40)]}
        icon(f'{out}/H{i}',[({},[(picture(w,h,(6,6,6,2)[i%4],R),s)])],SOLID); N+=[('ios',f'H{i}'),('mac',f'H{i}')]
    return N
if __name__=='__main__':
    o=sys.argv[1]; A=[(pl,w,n) for w,make,seed in(('first',first,50321),('second',second,71948)) for pl,n in make(f'{o}/{w}',random.Random(seed))]
    for k in('mac','ios'): open(f'{o}/{k}.txt','w').write(''.join(f'{w} {n}\n' for pl,w,n in A if pl==k))
    print(len(A),len({a[1:] for a in A}))
