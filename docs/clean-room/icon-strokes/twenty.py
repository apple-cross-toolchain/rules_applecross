"""twenty.py OUT: rounded rectangles, each alone in a layer with a fill of its own, 20 to an icon (4 across, 5 down), to find which are covered twice.
OUT/first steps one thing at a time from two sizes known to be covered twice in some places (123.75 x 189.75 with a radius of 24, 134.75 x 182 with 28):
X across by 1 about 48, 256, 512 and 768, Y down by 1 about 32, 256, 512 and 776, W, H and C the width, the height and the radius by a quarter, F a fraction's bits. OUT/second is random."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import LIT,colour,icon
from macround import box
B=(123.75,189.75,24); A=(134.75,182,28); COLS=(44.25,284.25,524.25,779.25); ROWS=(6.75,208.75,410.75,612.75,814.75)
def sheets(out,R):
    names=[]
    def put(n,L): assert len(L)==20; icon(f'{out}/{n}',[(LIT,[(box(*b),{'fill':{'solid':colour(*(R.uniform(.2,.9) for _ in range(3)))}}) for b in L])],{'solid':colour(.9,.88,.8)}); names.append(n)
    grid=lambda f:[f(i,j,20) for j in range(5) for i in range(4)]
    if out.endswith('first'):
        for m,(w,h,r) in enumerate((B,A)):
            for k in range(4):
                near=(38.25,246.25,502.25,758.25); put(f'X{4*m+k}',grid(lambda i,j,_:(near[i]+4*j+k,ROWS[j],w,h,r)))
            for k in range(2):
                step=lambda i,j:(5*(i%2)+j+10*k)
                x=lambda i:(44.25,284.25,540.25,779.25)[i]
                put(f'W{2*m+k}',grid(lambda i,j,_:(x(i),ROWS[j],w-2.5+.25*(step(i//3,j)),h,r))); put(f'H{2*m+k}',grid(lambda i,j,_:(x(i),ROWS[j],w,h-2.5+.25*(step(i//3,j)),r))); put(f'C{2*m+k}',grid(lambda i,j,_:(x(i),ROWS[j],w,h,r-2.5+.25*(step(i//3,j)))))
                put(f'Y{2*m+k}',grid(lambda i,j,_:(x(i),ROWS[j]+2*(i%2)+k+.25*(i//2),w,h,r)))
            put(f'F{m}',grid(lambda i,j,_:(COLS[i]+.5**(j+3),ROWS[j],w,h,r)))
    else:
        q=lambda a,b:R.randrange(a*4,b*4)/4
        for n in range(10):
            v=(lambda a,b:round(R.uniform(a,b),3)) if n>5 else q
            put(f'R{n}',grid(lambda i,j,_:(v(6,64)+240*i+(18 if i==3 else 0),v(4,12)+203*j,v(110,165),v(150,190),v(8,50) if n>5 else R.randrange(32,200)/4)))
    return names
if __name__=='__main__':
    o=sys.argv[1]; L=[]
    for where,seed in(('first',30417),('second',84263)): L+=[f'{where} {a}' for a in sheets(f'{o}/{where}',random.Random(seed))]
    open(o+'/ios.txt','w').write('\n'.join(L)+'\n'); print(len(L))
