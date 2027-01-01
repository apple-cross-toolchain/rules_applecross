"""sizes.py OUT: icons of our own with one PNG layer larger than the icon, without glass, to find at which sizes Xcode changes how it makes them smaller.
Every pixel is the sum of a random value of its column and one of its row, other ones for red, green and blue, so each way can be read by itself; Y are grey. All are to learn from."""
import os,random,struct,sys,zlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import FLAT,colour,icon
SQUARE=(1026,1027,1028,1030,1032,1035,1040,1041,1048,1056,1064,1072,1088,2049,2051,2056,2080,2112,2145,2176,2240,2241,2304,2368,2399,2600,3072,4096)
OTHER=((2400,2400),(2400,1024),(2400,1000),(2400,800),(1600,2400),(2200,900),(2100,1400),(3000,1100),(2048,1025),(1500,1025),(1200,1025),(1100,1025),(1025,1100),(1025,700),(1030,700),(700,1030))
GREY=((1700,1700),(2400,1600),(1025,1025))
def picture(w,h,R,n=3):
    a=[bytes(R.randrange(128) for _ in range(w)) for _ in range(n)]; rows=[]; was=(0,)*n
    for y in range(h):
        now=tuple(R.randrange(128) for _ in range(n)); r=bytearray(n*w)
        # the first row as it is, each other one as what it is more than the one above
        for k in range(n): r[k::n]=bytes(v+now[k] for v in a[k]) if y==0 else bytes([(now[k]-was[k])&255])*w
        rows.append((b'\0' if y==0 else b'\2')+r); was=now
    part=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+part(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2 if n==3 else 0,0,0,0))+(part(b'sRGB',b'\0') if n==3 else b'')+part(b'IDAT',zlib.compress(b''.join(rows),6))+part(b'IEND',b'')
if __name__=='__main__':
    o=sys.argv[1]; R=random.Random(61207); N=[]
    for w,h,n in [(s,s,3) for s in SQUARE]+[(*q,3) for q in OTHER]+[(*q,1) for q in GREY]:
        name=f'{"Z" if n==3 else "Y"}{w}x{h}'; icon(f'{o}/first/{name}',[({},[(picture(w,h,R,n),dict(FLAT))])],colour(.55,.85,.7)); N.append('first '+name)
    open(o+'/ios.txt','w').write('\n'.join(N)+'\n'); open(o+'/mac.txt','w').write(''); print(len(N))
