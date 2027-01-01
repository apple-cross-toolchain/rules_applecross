"""sizes.py OUT: icons of our own with one PNG layer larger than the icon, without glass, to find at which sizes Xcode changes how it makes them smaller.
Every pixel is the sum of a random value of its column and one of its row, other ones for red, green and blue, so each way can be read by itself. All are to learn from."""
import os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
SQUARE=(1026,1028,1032,1040,1048,1056,1064,1072,1088,2049,2056,2080,2112,2176,2240,2304,2368,2600,3072,4096)
OTHER=((2400,2400),(2400,800),(1500,1025),(1030,700),(2100,1400),(700,1030),(1025,1100),(3000,1100))
def picture(w,h,R):
    a=[bytes(R.randrange(128) for _ in range(w)) for _ in range(3)]; rows=[]; was=(0,0,0)
    for y in range(h):
        now=tuple(R.randrange(128) for _ in range(3)); r=bytearray(3*w)
        # the first row as it is, each other one as what it is more than the one above
        for k in range(3): r[k::3]=bytes(v+now[k] for v in a[k]) if y==0 else bytes([(now[k]-was[k])&255])*w
        rows.append((b'\0' if y==0 else b'\2')+r); was=now
    part=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+part(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+part(b'sRGB',b'\0')+part(b'IDAT',zlib.compress(b''.join(rows),6))+part(b'IEND',b'')
if __name__=='__main__':
    o=sys.argv[1]; R=random.Random(61207); N=[]
    for w,h in [(s,s) for s in SQUARE]+list(OTHER): icon(f'{o}/first/Z{w}x{h}',[({},[(picture(w,h,R),dict(FLAT))])],colour(.55,.85,.7)); N.append(f'first Z{w}x{h}')
    open(o+'/ios.txt','w').write('\n'.join(N)+'\n'); open(o+'/mac.txt','w').write(''); print(len(N))
