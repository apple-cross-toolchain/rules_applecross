"""steady.py OUT: eight icons that change one thing at a time about the lines whose corner Xcode paints. Our own drawings alone."""
import os,json,sys
OUT=sys.argv[1]
def icon(n,els):
    d=f'{OUT}/{n}/Icon.icon'; os.makedirs(d+'/Assets')
    open(d+'/Assets/l0.svg','w').write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'+'\n'.join(els)+'</svg>\n')
    json.dump({'fill':{'solid':'srgb:0.00000,0.00000,0.00000,1.00000'},'groups':[{'layers':[{'image-name':'l0.svg','name':'l0','glass':False}],'name':'G','shadow':{'kind':'none','opacity':0.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
def line(x,y,l,w,t=False,back=False):
    a,b=(x+l,x) if back else (x,x+l); return f'<path d="M{y} {a}V{b}" stroke="#FFFFFF" stroke-width="{w}"/>' if t else f'<path d="M{a} {y}H{b}" stroke="#FFFFFF" stroke-width="{w}"/>'
def grid(l,w,t=False,back=False,pitch=146,step=1): return [line(60+step*r+pitch*c,110+146*r,l,w,t,back) for r in range(6) for c in range(6)]
old=lambda t=False:[line(72+146*c,139+146*r,134,134,t) for r in range(6) for c in range(6)]
at=lambda x,y:f'<rect x="{x}" y="{y}" width="4" height="4" fill="#FFFFFF"/>'
icon('A0',grid(100,60)); icon('A1',grid(101,61)); icon('A2',grid(100,60,t=True)); icon('A3',grid(100,60,back=True)); icon('A4',grid(100,60,pitch=147))
icon('A5',old()+[at(71,208)]); icon('A6',old()+[at(70,208)]); icon('A7',old(True))
