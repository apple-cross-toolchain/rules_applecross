"""line.py OUT: when a PNG layer without transparency hides the light line along a dark icon's edge, and what the last place of a weight hangs on. OUT/first is learned from, OUT/second stays closed until the rule and our hashes are pushed.

Known: one of exactly 1,024 by 1,024 leaves the line visible with any glass, highlight, shadow and lighting (26 icons); each of 65 longer than 1,024 on one side hides it, none of them with both glass and a highlight.
Each icon is one picture without glass in a group without highlight and shadow, over a light green, and differs from the one of 1,024 by 1,024 in one thing:

P  moved by some points, so that it leaves one or two sides of the icon free
Q  scaled, by less and by more than one
S  its own size, below and above 1,024, on one side only or on both
U  smaller than the icon and scaled past it; larger and scaled to the icon's size or below it
G  larger, with glass, highlight or both
K  the kind of file at 1,024 and at 1,025: grey, a palette, RGBA without a clear pixel, RGBA with one pixel of opacity 254
N  two layers: one of each size, in either order, in one group and in two
H  grey with opacity, larger than the icon: each kind of file that can hold it (grey with opacity, grey with a transparent colour, RGBA, a palette), and RGBA smaller than the icon

W  odd widths. 27 where the 294 orders of steps that miss at most 6 of the 1,683 known sets of weights disagree the most, every third to learn from; 10 more at random, closed. Through CGImageSourceCreateThumbnailAtIndex (thumb-files.swift)
OUT/args.f32: the numbers whose sine the weights of the known sets (line-sets.txt: width, its smaller one, place in 1/32) and of these widths take in those orders; OUT/turns.f32 the same before they are multiplied by pi (sines2.swift)"""
import os,random,sys,zlib,struct
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
from pictures import png,wanted
try: import numpy as np
except ImportError: np=None
W={'first':(2471,2593,3063,3103,3639,6205,6225,7783,7787),'second':(2319,2559,2713,2983,3477,3693,3819,4237,4627,4873,6221,6229,7051,7661,7779,7985,7989,8001, 2477,3729,3897,5107,6011,6325,6619,6973,7149,7669)}
def between(w,h):
    "whether a row's middle lies exactly between two of the source's"
    to=round(h*1024/w); return any((2*i+1)*h%(2*to)==0 for i in range(to))
at=lambda s=1,x=0,y=0:{'position':{'scale':s,'translation-in-points':[x,y]}}
def rgba(w,h,R,last):
    rows=[bytearray(b'\0'+bytes(v for _ in range(w) for v in (R.randrange(256),R.randrange(256),R.randrange(256),255))) for _ in range(h)]
    rows[h//2][1+4*(w//2)+3]=last; c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,6,0,0,0))+c(b'sRGB',b'\0')+c(b'IDAT',zlib.compress(b''.join(rows),1))+c(b'IEND',b'')
def faded(w,h,kind,R):
    "grey noise with opacity as kind 4, 6, 3 (a palette) or 0 (a transparent colour)"
    c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d)); before=b''
    if kind==4: rows=[R.randbytes(2*w) for _ in range(h)]
    elif kind==6: rows=[b''.join(bytes((g,g,g,a)) for g,a in zip(R.randbytes(w),R.randbytes(w))) for _ in range(h)]
    elif kind==3: rows=[R.randbytes(w) for _ in range(h)]; before=c(b'PLTE',b''.join(bytes((g,)*3) for g in R.randbytes(256)))+c(b'tRNS',R.randbytes(256))
    else: rows=[bytes(R.choices((10,70,130,190,250),k=w)) for _ in range(h)]; before=c(b'tRNS',struct.pack('>H',190))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,kind,0,0,0))+before+c(b'IDAT',zlib.compress(b''.join(b'\0'+q for q in rows),1))+c(b'IEND',b'')
GREY={'first':{'H1':(1500,900,6),'H2':(1450,600,3),'H3':(900,700,6)},'second':{'H4':(1700,1200,4),'H5':(1350,500,0),'H6':(1600,1100,6),'H7':(1300,700,3)}}
# name: width, height, position, glass, highlight
ONE={'first':{'P1':(1024,1024,at(1,40,0),0,0),'P2':(1024,1024,at(1,0.25,0),0,0),'P3':(1024,1024,at(1,-30,-50),0,0),
 'Q1':(1024,1024,at(1.25),0,0),'Q2':(1024,1024,at(.9),0,0),'Q3':(1024,1024,at(1.001),0,0),
 'S1':(1023,1023,{},0,0),'S2':(1000,1024,{},0,0),'S3':(1024,1025,{},0,0),'S4':(1025,1024,{},0,0),'S5':(1025,1000,{},0,0),'S6':(1026,1026,{},0,0),
 'U1':(700,700,at(1.6),0,0),'U2':(2048,2048,at(.5),0,0),'U3':(1300,1300,at(.7),0,0),'U4':(1000,1000,at(1.024),0,0),
 'G0':(1400,1400,{},0,0),'G1':(1400,1400,{},1,0),'G2':(1400,1400,{},0,1),'G3':(1400,1400,{},1,1),'G4':(1025,1025,{},1,1)},
 'second':{'P4':(1024,1024,at(1,0,-64),0,0),'P5':(1024,1024,at(1,12.5,20.75),0,0),'Q4':(1024,1024,at(1.5),0,0),'Q5':(1024,1024,at(.75),0,0),
 'S7':(1024,900,{},0,0),'S8':(1022,1023,{},0,0),'S9':(900,1100,{},0,0),'Sa':(1031,1029,{},0,0),
 'U5':(600,500,at(2.5),0,0),'U6':(1500,1500,at(.6827),0,0),'U7':(1100,1100,at(.8),0,0),'U8':(3000,3000,at(.5),0,0),
 'G5':(1200,1100,{},1,1),'G6':(2100,2100,{},1,1),'G7':(1250,1250,{},1,0),'G8':(1250,1250,{},0,1)}}
def numbers(o):
    f=np.float32; A,T=[],[]
    sets=[tuple(map(int,l.split())) for l in open(os.path.dirname(os.path.abspath(__file__))+'/line-sets.txt')]+[(w,w//(4 if w>4096 else 2),p) for w in (*W['first'],*W['second']) for p in range(0,32,2 if w>4096 else 1)]
    j=np.arange(-24,25).astype(f); pi=f(np.pi)
    for n,m,p in sets:
        x=(j-f(p/32))*(f(m)/f(n)); x=x[(abs(x)<5)&(x!=0)]; b=pi*x; A+=[b,b/f(5),pi*(x/f(5)),b*f(.2),pi*(x*f(.2)),(pi/f(5))*x]; T+=[x,x/f(5),x*f(.2)]
    for name,q in (('args',A),('turns',T)): q=np.unique(np.concatenate(q)); q.astype('<f4').tofile(f'{o}/{name}.f32'); print(name,len(q))
if __name__=='__main__':
    o=sys.argv[1]; I=[]
    for half,seed in (('first',90101),('second',90102)):
        R=random.Random(seed); ground=colour(.55,.85,.7) if half=='first' else colour(.8,.5,.3); os.makedirs(f'{o}/{half}/icons')
        # bright pixels, so that a line over them or its absence shows in every one
        def put(n,groups): icon(f'{o}/{half}/icons/{n}',groups,ground); I.append(f'{half} {n}')
        pic=lambda w,h:png(w,h,2,R,(),(40,120,200)); flat=dict(FLAT)
        for n,(w,h,p,glass,light) in ONE[half].items(): put(n,[({'specular':bool(light)},[(pic(w,h),{'glass':bool(glass),**p})])])
        sizes=(1024,1025) if half=='first' else (1024,1100)
        for w in sizes:
            pal=((b'PLTE',R.randbytes(600)),)
            put(f'Kg{w}',[({},[(png(w,w,0,R,(),(40,120,200)),flat)])]); put(f'Kp{w}',[({},[(png(w,w,3,R,pal,range(200)),flat)])])
            put(f'Ka{w}',[({},[(rgba(w,w,R,255),flat)])]); put(f'Kb{w}',[({},[(rgba(w,w,R,254),flat)])])
        s,l=(1024,1300) if half=='first' else (1024,1025)
        put('N1',[({},[(pic(s,s),flat),(pic(l,l),flat)])]); put('N2',[({},[(pic(l,l),flat),(pic(s,s),flat)])]); put('N3',[({},[(pic(s,s),flat)]),({},[(pic(l,l),flat)])]); put('N4',[({},[(pic(l,l),flat)]),({},[(pic(s,s),flat)])])
    for half,seed in (('first',90105),('second',90106)):
        R=random.Random(seed)
        for n,(w,h,kind) in GREY[half].items(): icon(f'{o}/{half}/icons/{n}',[({},[(faded(w,h,kind,R),dict(FLAT))])],colour(.55,.85,.7)); I.append(f'{half} {n}')
    L=[]
    for half,seed in (('first',90103),('second',90104)):
        R=random.Random(seed); os.makedirs(f'{o}/{half}/png')
        for w in W[half]:
            by=4 if w>4096 else 2; h=next(h for h in range(100*by+1,200*by) if not between(w//by,h//by))
            open(f'{o}/{half}/png/W{w}.png','wb').write(png(w,h,2,R)); L.append(f'{half} W{w} {wanted(w,h)}')
    open(o+'/list.txt','w').write('\n'.join(L)+'\n'); 
    if np: numbers(o)
    open(o+'/ios.txt','w').write('\n'.join(I)+'\n'); print(len(L),'pictures',len(I),'icons',[sum(i.startswith(h) for i in I) for h in('first','second')])
