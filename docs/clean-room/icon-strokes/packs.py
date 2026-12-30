"""packs.py OUT packs-sizes.txt: 20 sheets that show how the pictures of layers with several shapes and a fill of their own share one sheet in Xcode's renderer. Our own drawings alone, white on black.
Every layer has three thin rings and a rounded rectangle in its cell of 128 pixels, whose soft edges show the start of its 2x2 blocks, and two dots that set its box to a chosen place and size.
packs.tsv lists each layer: sheet, layer, kind, left, top, width, height of the box in whole pixels, and how far inside each side the dots end.
packs-sizes.txt has the sizes of the pictures in two sheets of blocks.py (B27419B0, B81277B0), drawn again here as plain boxes."""
import sys,os,json,random
def num(v): return f'{v:.4f}'.rstrip('0').rstrip('.')
def marks(R,c):
    X,Y=128*(c%8),128*(c//8); e=[]
    for x,y in((66,66),(92,68),(68,92)): e.append(f'<circle cx="{num(X+x+R.randrange(8)/8)}" cy="{num(Y+y+R.randrange(8)/8)}" r="{num(R.randrange(50,75)/10)}" stroke="#FFFFFF" stroke-width="1"/>')
    return e+[f'<rect x="{num(X+86+R.randrange(8)/8)}" y="{num(Y+86+R.randrange(8)/8)}" width="14.4" height="12.7" rx="5" fill="#FFFFFF"/>']
def dots(l,t,w,h,f=(.5,.5,.5,.5)):  # two dots in opposite corners, their outer edges f inside the box's
    return [f'<rect x="{num(l+f[0])}" y="{num(t+f[1])}" width="1.5" height="1.5" fill="#FFFFFF"/>',f'<rect x="{num(l+w-f[2]-1.5)}" y="{num(t+h-f[3]-1.5)}" width="1.5" height="1.5" fill="#FFFFFF"/>']
def place(R,c,w,h):  # a box of this size around the marks of cell c
    r=[]
    for p,s in((128*(c%8),w),(128*(c//8),h)):
        lo,hi=max(0,p+103-s),min(p+57,1024-s); r.append(R.randrange(lo,hi+1))
    return r
LIST=[]
def sheet(out,name,R,layers):
    """layers: (cell or None, w, h, kind, fractions) from the first in the file on; groups divided by None"""
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); G=[[]]; i=0
    for q in layers:
        if q is None: G.append([]); continue
        c,w,h,kind,f=q; l,t=place(R,c,w,h)
        if kind=='one': e=[f'<rect x="{num(l+.5)}" y="{num(t+.5)}" width="{num(w-1)}" height="{num(h-1)}" fill="#FFFFFF"/>']
        else: e=marks(R,c)+dots(l,t,w,h,f); R.shuffle(e)
        open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(e)+'</svg>\n')
        G[-1].append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False}|({} if kind=='plain' else {'fill':{'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}})); LIST.append((name,i,c,kind,l,t,w,h,*f)); i+=1
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':f'G{j}','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False} for j,L in enumerate(G)],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
H=(.5,)*4
if __name__=='__main__':
    o=sys.argv[1]; R=random.Random(151230)
    box=lambda v,k='own',f=H:[(c,w,h,k,f) for c,(w,h) in enumerate(v)]
    sheet(o,'P00',R,box([(85,85)]*64)); sheet(o,'P01',R,box([(85,84)]*64)); sheet(o,'P02',R,box([(84,85)]*64))
    sheet(o,'P03',R,box([(85,85)]*18+[(85,84)]*21+[(85,83)]*25)); sheet(o,'P04',R,box([(85,88)]*26+[(85,85)]*10+[(85,82)]*28))
    v=[(85,R.randrange(75,92)) for _ in range(64)]; sheet(o,'P05',R,box(v)); sheet(o,'P06',R,box(v[::-1]))
    sheet(o,'P07',R,box([(R.randrange(70,100),R.randrange(75,92)) for _ in range(64)])); sheet(o,'P08',R,box([(R.randrange(48,120),R.randrange(48,120)) for _ in range(64)]))
    sheet(o,'P09',R,box([(R.randrange(48,120),R.randrange(48,120)) for _ in range(28)])); sheet(o,'P10',R,box([(R.randrange(200,420),R.randrange(150,420)) for _ in range(40)]))
    sheet(o,'P11',R,box([(R.randrange(700,1025),R.randrange(100,300)) for _ in range(16)])); sheet(o,'P12',R,box([(R.randrange(100,300),R.randrange(700,1025)) for _ in range(20)]))
    v=[(R.randrange(70,100),R.randrange(75,92)) for _ in range(64)]; one=set(R.sample(range(64),16))
    sheet(o,'P13',R,[(c,w,h,'one' if c in one else 'own',H) for c,(w,h) in enumerate(v)]); sheet(o,'P14',R,[(c,w,h,'plain' if c in one else 'own',H) for c,(w,h) in enumerate(v)])
    q=box([(R.randrange(70,100),R.randrange(75,92)) for _ in range(64)]); sheet(o,'P15',R,q[:30]+[None]+q[30:])
    # edges on whole pixels or a hair beside them
    F=[0,0,.004,.01,.02,.05,.95,.98,.99,.996]; sheet(o,'P16',R,[(c,85,R.choice([83,84,85,86]),'own',tuple(R.choice(F) for _ in range(4))) for c in range(64)])
    sheet(o,'P17',R,box([(R.randrange(70,100),83+(c//2)%2) for c in range(64)]))
    if len(sys.argv)>2:  # the measured box sizes of two earlier sheets, as plain boxes
        for n,l in zip(('P18','P19'),open(sys.argv[2]).read().split('\n')): sheet(o,n,R,box([tuple(map(int,z.split('x'))) for z in l.split()]))
    open(o+'/packs.tsv','w').write('sheet\tlayer\tcell\tkind\tleft\ttop\twidth\theight\tfl\tft\tfr\tfb\n'+''.join('\t'.join(map(str,q))+'\n' for q in LIST))
