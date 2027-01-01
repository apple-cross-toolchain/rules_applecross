"""read.py OUT: how a scaled picture is read, where the sheets known leave questions. OUT/first is learned from, OUT/second stays closed until the rule, our hashes and the way of reading are pushed. Through Xcode for the iPhone.

S  one picture whose every column and row lies just between two 256ths, or a little past it and further to the right and below, so that each tells how far its place is off (TIES: width, height, scale, place)
C  thirty pictures of one colour each, whose last column and last row cover parts of a pixel: the share at a side and at the corner
A  see-through pictures, every pixel with an opacity of its own
B  pictures made much smaller: to 0.3, 0.5 and 0.12
E  see-through pictures with glass: discs in a band whose opacities are all near a half, so that the glass's edge in it hangs on how the opacity is read
F  see-through pictures painted with a fill, one colour or a gradient, without glass: only the opacity is read from them
In the second half the pictures (G) have random sizes, scales and places, up to three in one group; C is another, and T are four more ties (KEPT), counted by themselves; so are its three E and two F, of random sizes, scales and places."""
import os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
from pictures import png
def raw(w,h,of,kind):
    c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,kind,0,0,0))+c(b'sRGB',b'\0')+c(b'IDAT',zlib.compress(b''.join(b'\0'+of(y) for y in range(h)),1))+c(b'IEND',b'')
at=lambda s=1,x=0,y=0:{'position':{'scale':s,'translation-in-points':[x,y]}}
TIES=((1028,1028,256/257,0,0),(771,771,256/257,0,0),(1028,771,256/257,37,-90),(1450,1079,.690027,0,0),(1322,1158,.773414,0,0),(1078,1025,.944649,0,0),(1435,1283,.679045,0,0),(926,903,1.053498,0,0),(537,390,1.741496,0,0),(1139,977,.898245,0,0),(1300,706,.755162,0,0),(926,591,1.053498,18,77))
GLASS={'shadow':{'kind':'none','opacity':.5},'translucency':{'enabled':False,'value':0},'specular':True,'lighting':'individual'}
FILLS=({'solid':colour(.9,.2,.35)},{'linear-gradient':[colour(.9,.8,.1),colour(.1,.3,.7)]},{'solid':colour(.15,.6,.95)},{'linear-gradient':[colour(.2,.9,.5),colour(.7,.1,.6)]})
KEPT=((1028,514,256/257,-20,13),(1450,1416,.690027,0,0),(830,782,1.137778,0,0),(1435,906,.679045,11,-150))
def build(out,half,R):
    N=[]; flat=dict(FLAT); one=half=='first'; ground=colour(.55,.85,.7) if one else colour(.8,.5,.3); plain=colour(.1,.15,.2)
    pic=lambda w,h:png(w,h,2,R,(),(40,120,200)); veil=lambda w,h:raw(w,h,lambda y:bytes(R.randrange(256) for _ in range(4*w)),6)
    def put(n,G,g=ground): icon(f'{out}/{n}',G,g); N.append(n)
    def corners(n):
        L=[]
        for k in range(30):
            s=round(R.uniform(.09,.16),4); w,h=(round(R.uniform(60,110)/s) for _ in range(2)); c=bytes(R.randrange(120,256) for _ in range(3)); L.append((raw(w,h,lambda y:c*w,2),{**flat,**at(s,-400+160*(k%6)+R.randrange(-8,9),-330+165*(k//6)+R.randrange(-8,9))}))
        put(n,[({},L)],plain)
    def edges(n,w,h,s,x=0,y=0):
        # discs of 60 to 90 pixels across, 130 apart, as drawn; in the band of 6 to 10 pixels about each the opacities are 124 to 131
        c=bytes(R.randrange(60,256) for _ in range(3)); a=round(130/s); D={}; wide=lambda i,j:D.setdefault((i,j),(R.uniform(30,45)/s,R.uniform(6,10)/s))
        def of(x,y):
            r,b=wide(x//a,y//a); d=((x%a-a/2)**2+(y%a-a/2)**2)**.5; return 255 if d<r else R.randrange(124,132) if d<r+b else 0
        put(n,[(GLASS,[(raw(w,h,lambda y:b''.join(c+bytes((of(x,y),)) for x in range(w)),6),at(s,x,y))])])
    if one:
        for k,(w,h,s,x,y) in enumerate(TIES): put(f'S{k}',[({},[(pic(w,h),{**flat,**at(s,x,y)})])])
        for k,(n,s) in enumerate(((2000,.3),(1500,.5),(1900,.12))): put(f'B{k}',[({},[(pic(n,n),{**flat,**at(s)})])])
        for k,(n,s) in enumerate(((900,.9),(600,1.3))): put(f'A{k}',[({},[(veil(n,n),{**flat,**at(s)})])])
        for k in range(2): corners(f'C{k}')
        for k,(w,h,s) in enumerate(((1000,1000,.9),(700,700,1.35),(1200,1100,.7137))): edges(f'E{k}',w,h,s)
        for k,(n,s,f) in enumerate(((900,.9,FILLS[0]),(600,1.3,FILLS[1]))): put(f'F{k}',[({},[(veil(n,n),{**flat,'fill':f,**at(s)})])])
    else:
        for k in range(16):
            L=[]
            for _ in range(1 if k<10 else R.choice((2,3))):
                s=round(R.uniform(.3,2),R.choice((2,3,5))); w,h=(min(1900,max(300,round(R.uniform(250,1150)/s))) for _ in range(2)); L.append(((veil if k in(3,8,12) else pic)(w,h),{**flat,**at(s,*(R.choice((0,R.randrange(-200,200),round(R.uniform(-200,200),2))) for _ in range(2)))}))
            put(f'G{k}',[({},L)])
        corners('C2')
        for k,(w,h,s,x,y) in enumerate(KEPT): put(f'T{k}',[({},[(pic(w,h),{**flat,**at(s,x,y)})])])
        for k in range(3): s=round(R.uniform(.5,1.8),3); edges(f'E{k+3}',*(round(R.uniform(700,950)/s) for _ in range(2)),s,*(R.randrange(-40,40) for _ in range(2)))
        for k in range(2): s=round(R.uniform(.5,1.8),3); put(f'F{k+2}',[({},[(veil(*(round(R.uniform(600,950)/s) for _ in range(2))),{**flat,'fill':FILLS[k+2],**at(s,*(R.randrange(-40,40) for _ in range(2)))})])])
    return N
if __name__=='__main__':
    o=sys.argv[1]; I=[]
    for half,seed in(('first',90301),('second',90302)): I+=[f'{half} {n}' for n in build(f'{o}/{half}/icons',half,random.Random(seed))]
    open(o+'/ios.txt','w').write('\n'.join(I)+'\n'); print(len(I),'icons',[sum(i.startswith(h) for i in I) for h in('first','second')])
