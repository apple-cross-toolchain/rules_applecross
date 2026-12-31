"""mixed.py OUT: ten sheets like those of packs.py, for what those leave open: images wider than half a sheet among narrow ones, sizes about the limits, boxes that leave the icon's canvas,
shapes without paint, strokes painted with a gradient, layers whose own fill is one, and glass. mixed.tsv lists each layer: sheet, layer, cell, kind, left, top, width, height."""
import sys,os,json,random
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from packs import marks,dots,num,H
LIST=[]; SOLID={'solid':'srgb:1.00000,1.00000,1.00000,1.00000'}; WAY={'linear-gradient':['srgb:1.00000,1.00000,1.00000,1.00000','srgb:0.60000,0.60000,0.60000,1.00000']}
def place(R,c,w,h,off=False):
    r=[]
    for i,(p,s) in enumerate(((128*(c%8),w),(128*(c//8),h))):
        lo,hi=max(0,p+103-s),min(p+57,1024-s)
        if off and p+103-s<=-20: lo,hi=p+103-s,-20
        elif off and 1044-s<=p+57: lo,hi=1044-s,p+57
        r.append(R.randrange(lo,hi+1))
    return r
def sheet(out,name,R,layers,glass=False):
    d=f'{out}/{name}/Icon.icon'; os.makedirs(d+'/Assets'); L=[]
    for i,(c,w,h,kind) in enumerate(layers):
        l,t=place(R,c,w,h,kind=='off'); e=marks(R,c)+(dots(l,t,w,h) if kind!='curve' else []); defs=''
        if kind=='ghost': e[-1]=e[-1].replace('fill="#FFFFFF"','fill="none"')   # the lower right dot has no paint
        if kind=='clear': e[-1]=e[-1].replace('fill="#FFFFFF"','fill="#FFFFFF" fill-opacity="0"')
        if kind=='curve':  # a flat ended curve painted with a gradient reaches furthest up and left, the pen 8 wide
            defs='<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="1024" y2="1024"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="#AAAAAA"/></linearGradient></defs>'
            a,b=l+4.5,t+4.5; e+=[f'<path d="M{num(a)} {num(b)}C{num(a)} {num(b+12)} {num(a+3)} {num(b+20)} {num(a+20)} {num(b+22)}" fill="none" stroke="url(#g)" stroke-width="8"/>',dots(l,t,w,h)[1]]
        R.shuffle(e); open(f'{d}/Assets/l{i}.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+defs+'\n'.join(e)+'</svg>\n')
        L.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':glass,'fill':WAY if kind=='way' else SOLID}); LIST.append((name,i,c,kind,l,t,w,h))
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':L,'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
if __name__=='__main__':
    o=sys.argv[1]; R=random.Random(161230); n=lambda lo=(70,100),hi=(75,92):(R.randrange(*lo),R.randrange(*hi)); wide=lambda a=75,b=200:(R.randrange(520,900),R.randrange(a,b))
    def cells(sizes,kinds=None): return [(c,*s,(kinds or {}).get(i,'own')) for i,(c,s) in enumerate(zip(R.sample(range(64),len(sizes)),sizes))]
    sheet(o,'W0',R,cells([n() for _ in range(40)]+[(701,147)])); sheet(o,'W1',R,cells([(655,81)]+[n() for _ in range(40)]))
    v=[n() for _ in range(34)]; v[7:7]=[(777,163)]; v[22:22]=[(560,64)]; sheet(o,'W2',R,cells(v))
    v=[n((60,90)) for _ in range(30)]; [v.insert(R.randrange(len(v)),(w,R.randrange(75,130))) for w in(509,510,511,512,513)]; sheet(o,'W3',R,cells(v))
    # wide ones that leave no room, or just little, under them
    v=[n() for _ in range(26)]; v[3:3]=[(811,333)]; v[9:9]=[(610,342)]; v[17:17]=[(702,291)]; sheet(o,'W4',R,cells(v))
    v=[n() for _ in range(20)]+[(R.randrange(150,260),R.randrange(250,460)) for _ in range(9)]; R.shuffle(v); v[5:5]=[(733,401)]; v[14:14]=[(588,322)]; sheet(o,'W5',R,cells(v))
    # about as wide and as high as the sheet
    v=[n() for _ in range(16)]; v[2:2]=[(1021,57)]; v[6:6]=[(1022,63)]; v[10:10]=[(1023,71)]; v[13:13]=[(90,1022)]; v[15:15]=[(81,1023)]; sheet(o,'W6',R,cells(v))
    v=[n() for _ in range(24)]+[(R.randrange(230,420),R.randrange(230,420)) for _ in range(12)]; sheet(o,'W7',R,cells(v,{i:'off' for i in range(24,36)}))
    v=[n() for _ in range(56)]; k={i:R.choice(['ghost','clear','curve','way']) for i in range(0,56,2)}; sheet(o,'W8',R,cells(v,k))
    v=[n() for _ in range(40)]; v[11:11]=[(640,120)]; sheet(o,'W9',R,cells(v),glass=True)
    open(o+'/mixed.tsv','w').write('sheet\tlayer\tcell\tkind\tleft\ttop\twidth\theight\n'+''.join('\t'.join(map(str,q))+'\n' for q in LIST))
