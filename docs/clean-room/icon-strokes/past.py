"""past.py OUT: what hides the light line along a dark icon's edge, where line.py left questions. OUT/first is learned from, OUT/second stays closed until the rule, our hashes and what it says of each icon are pushed. Through Xcode for the iPhone.

The rule: a picture (PNG layer) hides the line where it is the only layer of its group and reaches past the icon's edge; shapes always hide it. That it must be the only one comes from two icons (N1 and N2 of line.py).

M  pictures in a group with something else: another picture that reaches past as well, one that doesn't, a small shape, a hidden layer, a layer of opacity 0, a layer wholly off the icon; and with an opacity of their own or of their group
R  shapes: a rectangle as large as the icon, one reaching past it, the two behind or before a picture, in one group and in two
T  pictures with opacity 128 throughout, within the icon and past it, and with a clear border
Z  the group scaled or moved, so that a picture within its layer reaches past, or one past comes within
In the second half sizes, places, colours and orders are others, and eight (X) are put together at random."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
from pictures import png
from line import rgba
import struct,zlib
def veiled(w,h,R,alpha,clear=0):
    c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d)); rows=[]
    for y in range(h):
        r=bytearray()
        for x in range(w): r+=bytes((R.randrange(256),R.randrange(256),R.randrange(256),0 if min(x,y,w-1-x,h-1-y)<clear else alpha))
        rows.append(b'\0'+bytes(r))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,6,0,0,0))+c(b'sRGB',b'\0')+c(b'IDAT',zlib.compress(b''.join(rows),1))+c(b'IEND',b'')
at=lambda s=1,x=0,y=0:{'position':{'scale':s,'translation-in-points':[x,y]}}
def build(out,half,R):
    N=[]; flat=dict(FLAT); pic=lambda w,h=None:png(w,h or w,2,R,(),(40,120,200)); ground=colour(.55,.85,.7) if half=='first' else colour(.8,.5,.3)
    put=lambda n,G:(icon(f'{out}/{n}',G,ground),N.append(n)); one=half=='first'; big=1100 if one else 1240; less=1024 if one else 1000
    rect=lambda by,c: f'<rect x="{-by}" y="{-by}" width="{1024+2*by}" height="{1024+2*by}" fill="{c}"/>'; dot=lambda: f'<circle cx="{R.randrange(300,700)}" cy="{R.randrange(300,700)}" r="{R.randrange(60,140)}" fill="#E0A030"/>'; c='#4070C0' if one else '#B05040'
    P=lambda w,**k:(pic(w),{**flat,**k}); V=lambda body,**k:(body,{**flat,**k})
    put('M0',[({},[P(big),P(big+30)])]); put('M1',[({},[V(dot()),P(big)])]); put('M2',[({},[P(big),V(dot())])]); put('M3',[({},[P(big),V(dot(),hidden=True)])]); put('M4',[({},[P(big),V(dot(),opacity=0)])])
    put('M5',[({},[P(big),V('<circle cx="-300" cy="200" r="80" fill="#E0A030"/>')])]); put('M6',[({},[P(big,opacity=.5)])]); put('M7',[({'opacity':.5},[P(big)])]); put('M8',[({},[P(less),P(less-60)])])
    put('R0',[({},[V(rect(0,c))])]); put('R1',[({},[V(rect(20,c))])]); put('R2',[({},[V(rect(0,c)),P(big)])]); put('R3',[({},[P(less),V(rect(20,c))])]); put('R4',[({},[P(less)]),({},[V(rect(20,c))])])
    for k,(w,a,b) in enumerate(((1024,128,0),(big,128,0),(big,255,60 if one else 45),(1024,255,3))): put(f'T{k}',[({},[(veiled(w,w,R,a,b),flat)])])
    put('Z0',[(at(1.1 if one else 1.25),[P(1024)])]); put('Z1',[(at(.9 if one else .8),[P(big)])]); put('Z2',[(at(1,30 if one else 0,0 if one else -44),[P(1024)])]); put('Z3',[(at(.5),[P(1024,**at(2))])])
    if not one:
        for k in range(8):
            G=[]
            for g in range(R.choice((1,1,2))):
                L=[]
                for l in range(R.choice((1,1,2,3))):
                    how=R.choice(('within','past','shape','past')); L.append(P(R.choice((700,1000,1024)),**at(1,0,0)) if how=='within' else P(R.randrange(1030,1400)) if how=='past' else V(rect(R.choice((0,15)),c) if R.random()<.4 else dot()))
                G.append(({},L))
            put(f'X{k}',G)
    return N
if __name__=='__main__':
    o=sys.argv[1]; I=[]
    for half,seed in(('first',90201),('second',90202)): I+=[f'{half} {n}' for n in build(f'{o}/{half}/icons',half,random.Random(seed))]
    open(o+'/ios.txt','w').write('\n'.join(I)+'\n'); print(len(I),'icons',[sum(i.startswith(h) for i in I) for h in('first','second')])
