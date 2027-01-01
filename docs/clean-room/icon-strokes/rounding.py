"""rounding.py OUT: pictures and icons of our own for five things that only a last place decides, or that two icons can't tell apart. OUT/first is learned from, OUT/second stays closed until the rules and our hashes are pushed.
OUT/HALF/png goes through CGImageSourceCreateThumbnailAtIndex (thumb-files.swift, a line of list.txt each), OUT/HALF/icons through Xcode for the iPhone (ios.txt).

W  odd widths: in the second half the 20 for which the orders of arithmetic tried disagree, of 160 at random, and 6 more at random; in the first 15 where a weight lies within two last places of a whole number
V  a row whose middle the added steps put exactly between two of the source's, in a palette (never halved) and in RGB
GA grey with opacity: 512 x 512 pixels, each of the 65,536 pairs four times; in the second half 700 x 500 pairs at random
E  an opaque picture, once with and once without each of glass, highlight, shadow (none, neutral, the layer's colour) and the group's lighting; in the second half with translucency, another picture and another fill
K  20 rounded rectangles to an icon, each alone in a layer with a fill of its own. One thing at a time from B, 123.75 x 189.75 with a radius of 24, or A, 134.75 x 182 with 28: KW and KA the width, KH the height with a radius that, divided by the height and multiplied again in single precision, comes out higher, KX and KY across.
   The second half is such rectangles at random
OUT/args.f32: the numbers whose sine the weights of the first half's widths and of 4,917 pixels take, for sines.swift"""
import os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,LIT,colour,icon
from macround import box
from pictures import png,wanted
W={'first':(4843,7683,6813,6153,7615,4123,7245,7619,5533,7195,4865,7811,7401,6107,6783),'second':(2529,2827,2253,3441,3067,3603,2083,3467,2885,2699,3823,2107,4043,2737,7031,6323,7091,7933,5689,7159)}
V={'first':((3708,316),(3494,446),(3599,453),(3968,152),(3165,200),(3355,280),(2603,146),(3599,454),(1930,138),(1566,350),(1365,308),(1790,219),(1289,324),(1104,208)),
   'second':((3968,292),(3803,347),(3415,325),(3708,119),(3803,391),(1566,322),(1592,142),(1592,226),(1706,108),(1342,295))}
B=(123.75,189.75,24); A=(134.75,182,28); ROWS=(6.75,208.75,410.75,612.75,814.75)
one=lambda v: struct.unpack('f',struct.pack('f',v))[0]
def higher(r,h):
    "whether r, divided by h and multiplied again in single precision, comes out higher"
    return one(one(r/h)*h)>r
def rects(out,half,R,put):
    sheet=lambda n,L: put(n,[(LIT,[(box(*b),{'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}) for b in L])],{'solid':colour(.9,.88,.8)})
    X=(44.25,284.25,524.25,779.25); cell=lambda f:[f(i,j) for j in range(5) for i in range(4)]
    if half=='first':
        for name,(w,h,r) in (('KW',B),('KA',A)):
            # 20 widths from 90.25 to 185.25, each once in each column
            for k in range(4): sheet(f'{name}{k}',cell(lambda i,j:(X[i],ROWS[j],90.25+5*(4*j+(i+k)%4),h,r)))
        H=[(h,[r for r in (q/4 for q in range(64,128)) if higher(r,h)]) for h in (q/4 for q in range(600,800,10))]; H=[(h,min(r,key=lambda r:abs(r-24))) for h,r in H if r]
        for k in range(len(H)//5): sheet(f'KH{k}',cell(lambda i,j:(X[i],ROWS[j],123.75,*H[5*k+j])))
        for k in range(4):
            sheet(f'KX{k}',cell(lambda i,j:(2.25+240*i+22*j+5.5*k,ROWS[j],*B)))
            sheet(f'KY{k}',cell(lambda i,j:(122.25+240*i+22*j+5.5*k if i<3 else 842.25+12*j+3*k,ROWS[j],*B)))
    else:
        q=lambda a,b:R.randrange(a*4,b*4)/4
        for n in range(6):
            def some(i,j):
                while True:
                    h,r=q(150,190),q(8,50)
                    if higher(r,h): return (q(4,64)+240*i+(18 if i==3 else 0),q(4,12)+203*j,q(90,170),h,r)
            sheet(f'KR{n}',cell(some))
if __name__=='__main__':
    o=sys.argv[1]; L=[]; I=[]
    for half,seed in (('first',80401),('second',80402)):
        R=random.Random(seed); os.makedirs(f'{o}/{half}/png'); os.makedirs(f'{o}/{half}/icons')
        def put(n,groups,fill): icon(f'{o}/{half}/icons/{n}',groups,fill); I.append(f'{half} {n}')
        def picture(n,b,w,h): open(f'{o}/{half}/png/{n}.png','wb').write(b); L.append(f'{half} {n} {wanted(w,h)}')
        for w in (*W[half],*(random.Random(80403).sample(range(2051,8192,2),6) if half=='second' else ())): picture(f'W{w}',png(w,401 if w<4096 else 802,2,R),w,401 if w<4096 else 802)
        for w,h in V[half]:
            pal=((b'PLTE',R.randbytes(600)),) if w>2048 else (); picture(f'V{w}x{h}',png(w,h,3 if pal else 2,R,pal,range(200) if pal else None),w,h)
        pairs=[bytes((g,a)) for g in range(256) for a in range(256)]*4 if half=='first' else [R.randbytes(2) for _ in range(350000)]; R.shuffle(pairs); w=512 if half=='first' else 700
        body=b''.join(b'\0'+b''.join(pairs[y*w:y*w+w]) for y in range(len(pairs)//w)); c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
        put('GA',[({},[(b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,len(pairs)//w,8,4,0,0,0))+c(b'IDAT',zlib.compress(body,1))+c(b'IEND',b''),dict(FLAT))])],colour(.55,.85,.7))
        b=png(1024,1024,2 if half=='first' else 0,R,(),(40,120,200)) ; k=0
        for glass in (False,True):
            for light in (False,True):
                for shade in ('none','neutral','layer-color'):
                    for how in ('individual','combined'):
                        k+=1
                        if half=='second' and k%3: continue
                        g={'shadow':{'kind':shade,'opacity':.5},'specular':light,'lighting':how}
                        if half=='second': g['translucency']={'enabled':True,'value':.5}
                        put(f'E{k:02d}',[(g,[(b,{'glass':glass})])],colour(.55,.85,.7) if half=='first' else colour(.3,.35,.8))
        rects(o,half,R,put)
    PI=one(3.141592653589793); args=set()
    for w in (*W['first'],4917):
        to=w//4; scale=one(to/w)
        for p in range(16):
            for j in range(-21,22):
                b=one(PI*one(one(j*scale)-p/16*scale)); args|={b,one(b/5)}
    args=sorted(args); open(o+'/args.f32','wb').write(struct.pack(f'<{len(args)}f',*args))
    open(o+'/list.txt','w').write('\n'.join(L)+'\n'); open(o+'/ios.txt','w').write('\n'.join(I)+'\n'); print(len(L),'pictures',len(I),'icons',len(args),'numbers')
