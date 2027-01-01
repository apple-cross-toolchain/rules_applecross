"""pictures.py OUT: pictures of our own larger than the icon, plain noise, for what is warned of when Xcode makes them smaller: OUT/first to learn from, OUT/second closed until the rules and our hashes are pushed.
OUT/HALF/png goes through ImageIO's public CGImageSourceCreateThumbnailAtIndex (thumb-files.swift), one line of list.txt each: half, name, the longer side asked for. OUT/HALF/icons are some of them as the only layer of an icon, for Xcode.

W: odd widths that are halved. In each half eight widths where the 60 orders of steps that give everything measured so far disagree, and in the second eight more at random
T: columns that lie between two of the source's, 1, 7 and 73 of them, with and without a half before
G: grey, with a stored width that leaves 0, 1, 2 and 3 when divided by 4
S: a size of an odd number and a half
M: one side mixed from two neighbours and the other filtered
P: a palette, t a transparent colour, with and without a half before (Pa a palette with opacity)"""
import os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
W={'first':(2139,2287,3289,3985,5625,5761,6285,7675),'second':(2519,2617,3815,4293,4917,5349,5527,7255)}
T={'first':((1122,500),(1450,420),(1388,600),(2244,700),(2776,500)),'second':((1288,450),(1576,500),(1858,640),(2900,520),(2576,800))}
G={'first':((900,1310),(901,1310),(902,1310),(903,1310),(1700,1100)),'second':((700,1203),(703,1203),(705,1203),(706,1203),(1706,2310))}
S={'first':((2048,1027),(1280,645),(3072,1023)),'second':((2048,1035),(1536,771),(4096,1012))}
M={'first':((1030,220),(1031,200),(1027,90)),'second':((1030,300),(1029,120),(2062,300))}
P={'first':(1500,2300),'second':(1410,2420)}
ICONS={'first':('W2139','W3289','T1388x600','G901x1310','S2048x1027','M1030x220','P1500','Pa1500','Pt1500','Pg1500'),'second':('W2519','W3815','T1858x640','G705x1203','S2048x1035','M1030x300','P1410','Pa1410','Pt1410','Pg1410')}
def png(w,h,kind,R,before=(),of=None):
    n={0:1,2:3,3:1}[kind]; b=b''.join(b'\0'+(bytes(R.choices(of,k=n*w)) if of else R.randbytes(n*w)) for _ in range(h)); c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,kind,0,0,0))+(c(b'sRGB',b'\0') if kind else b'')+b''.join(c(*q) for q in before)+c(b'IDAT',zlib.compress(b,1))+c(b'IEND',b'')
def wanted(w,h):
    return int(max(w,h)*(1024/(w if w>1024 else h)))
if __name__=='__main__':
    o=sys.argv[1]; L=[]; I=[]
    for half,seed in (('first',61301),('second',61302)):
        R=random.Random(seed); os.makedirs(f'{o}/{half}/png'); Q=[]
        more=random.Random(61303).sample(range(2051,8192,2),8) if half=='second' else ()
        for w in (*W[half],*more): Q.append((f'W{w}',w,401 if w<4096 else 802,2,(),None))
        for w,h in T[half]: Q.append((f'T{w}x{h}',w,h,2,(),None))
        for w,h in G[half]: Q.append((f'G{w}x{h}',w,h,0,(),None))
        for w,h in S[half]: Q.append((f'S{w}x{h}',w,h,2,(),None))
        for w,h in M[half]: Q.append((f'M{w}x{h}',w,h,2,(),None))
        for w in P[half]:
            plte=(b'PLTE',R.randbytes(3*200)); Q+=[(f'P{w}',w,300,3,(plte,),range(200)),(f'Pa{w}',w,300,3,(plte,(b'tRNS',R.randbytes(200))),range(200))]
            # few values, so that an eighth and a fifth of the pixels have the transparent colour
            Q+=[(f'Pt{w}',w,300,2,((b'tRNS',struct.pack('>HHH',230,20,230)),),(20,230)),(f'Pg{w}',w,300,0,((b'tRNS',struct.pack('>H',190)),),(10,70,130,190,250))]
        for name,w,h,kind,before,of in Q:
            b=png(w,h,kind,R,before,of); open(f'{o}/{half}/png/{name}.png','wb').write(b); L.append(f'{half} {name} {wanted(w,h)}')
            if name in ICONS[half]: icon(f'{o}/{half}/icons/{name}',[({},[(b,dict(FLAT))])],colour(.55,.85,.7)); I.append(f'{half} {name}')
    open(o+'/list.txt','w').write('\n'.join(L)+'\n'); open(o+'/ios.txt','w').write('\n'.join(I)+'\n'); print(len(L),'pictures',len(I),'icons')
