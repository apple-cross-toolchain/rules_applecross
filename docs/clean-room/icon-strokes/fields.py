"""fields.py OUT: icons of our own for the distance fields of macOS icons: OUT/first and OUT/second are the same sheets with other numbers.
D: squares in a layer over a large lower one, whose sides lie about the middle of a pixel of the canvas of 824 (D0, D2) or of 412 (D1, D3), so that the next
texel out is about a pixel from them, the limit of the upper layer's light: 36 squares, each a 36th of a fifth of a pixel further on, across and down.
S: shapes a few pixels of the smallest canvases large, a layer or several. L: one large shape, its colour and the light's settings changed one at a time.
U: random icons (material.py's)."""
import os,random,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from material import GROUND,LIT,PANE,anything,colour,icon,rect
BARE={'shadow':{'kind':'none','opacity':.5},'specular':True,'lighting':'individual'}; BOTH={**BARE,'lighting':'combined'}; DARK=colour(.05,.05,.05)
f=lambda v:f'{v:.6f}'.rstrip('0').rstrip('.')
def box(x,y,w,h,rx=0,ink='#404040'): return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}"'+(f' rx="{f(rx)}"' if rx else '')+f' fill="{ink}"/>'
def middles(R,px,n=36):
    """n squares of whole pixels of px units, their near sides from .4 to .6 of a pixel, across and down in different orders"""
    across,down=list(range(n)),list(range(n)); R.shuffle(across); R.shuffle(down); a=R.random(); w=round(58/px)*px; out=[]
    for i in range(n):
        x,y=(int((112+138*q+R.randrange(30))/px) for q in(i%6,i//6)); out.append(((x+.4+.2*(across[i]+a)/n)*px,(y+.4+.2*(down[i]+a)/n)*px,w))
    return out
def sheets(out,R):
    names=[]
    def put(n,groups,fill=DARK): icon(f'{out}/{n}',groups,fill); names.append(n)
    full=lambda ink='#303030': rect(R.randrange(50,80),R.randrange(50,80),890,890,ink)
    for i,(size,ink,low) in enumerate([(824,'#404040','#303030'),(412,'#404040','#303030'),(824,'#5A7A3C','#8A4030'),(412,'#5A7A3C','#8A4030')]):
        q=[box(x,y,w,w,0,ink) for x,y,w in middles(R,1024/size)]; put(f'D{i}',[(BARE,[(s,{}) for s in q]+[(full(low),{})] if i>1 else [(''.join(q),{}),(full(low),{})])])
    P=1024/52; at=[((4+8*(i%6)+R.random())*P,(4+8*(i//6)+R.random())*P) for i in range(36)]; w=(5+R.random())*P; r=round(R.uniform(18,30),3)
    kinds=[[box(x,y,w,w) for x,y in at],[box(x,y,w,w*.8,r) for x,y in at],[f'<circle cx="{f(x+w/2)}" cy="{f(y+w/2)}" r="{f(w/2)}" fill="#404040"/>' for x,y in at],
        [f'<path d="M{f(x)} {f(y)}L{f(x+w)} {f(y+R.random()*w)}L{f(x+R.random()*w)} {f(y+w)}Z" fill="#404040"/>' for x,y in at]]
    for i,s in enumerate(kinds): put(f'S{2*i}',[(BARE,[(''.join(s),{})])]); put(f'S{2*i+1}',[(BOTH if i%2 else BARE,[(q,{}) for q in s[:12]]+[(''.join(s[12:]),{}),(full(),{})])])
    x,y=(180+R.random()*40 for _ in(0,1)); big=lambda ink='#404040': box(x,y,610.3,580.7,150.4,ink); own=lambda *c:{'fill':{'solid':colour(*c)}}
    for i,(g,s,k,fill) in enumerate([(BARE,big('#FFFFFF'),{},DARK),(BARE,big(),own(.85,.2,.15),DARK),(BARE,big(),own(.1,.3,.85),GROUND),(BOTH,big('#000000'),{},GROUND),(LIT,big('#C8D0DC'),{},DARK),({**BARE,'opacity':.6},big('#FFFFFF'),{},GROUND)]): put(f'L{i}',[(g,[(s,k)])],fill)
    return names
if __name__=='__main__':
    o=sys.argv[1]; L=[]
    for where,seed in(('first',71903),('second',26417)):
        L+=[f'{where} {n}' for n in sheets(f'{o}/{where}',random.Random(seed))]; R=random.Random(str(seed))
        for i in range(14): anything(f'{o}/{where}/U{seed}x{i:02}',R,['','V','','B','','P','VBP'][i%7]); L.append(f'{where} U{seed}x{i:02}')
    open(o+'/mac.txt','w').write('\n'.join(L)+'\n')
