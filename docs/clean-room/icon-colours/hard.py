"""hard.py SEED OUT NFILL NGREY NRANDOM NP3: icons of flat colours of our own, 36 to an icon, that tell how each operation of the colour
rule is rounded (icon-renderer.md, "Colours beside a step").

One component of each colour lies within three last places of single precision of a step of the filter's tables (for a grey: of a half that
changes it), by the formula calculated exactly; no rounding rule's answer is used to pick them. NRANDOM icons are of random colours, NP3 of
Display P3 colours in an SVG. A line per colour goes to standard output, with the component and its distance in last places.

    hard.py 33143 OUT 28 12 0 8    to learn from (hard-33143.tsv)
    hard.py 66772 OUT 14 6 2 5     the test (hard-66772.tsv)

Written down before Xcode drew either: a third of 33143, the icons whose number divided by 3 leaves 2, is held back while fitting. A
rule is clear if one or two candidates are left, each a sequence of steps someone would write, the same for every colour; if it gives
all of 33143, the held third included, and all of 71503, 61757 and 90533. Only then is it frozen and pushed, and 66772 opened, once.
"""
import json, os, sys

import numpy as np

import pick as P

np.seterr(all="ignore")
F=np.float32
def exact(c,scale,M):
    v=c/scale; l=np.where(v<=.04045,v/12.92,((v+.055)/1.055)**2.4); y=l@np.array(M,float).T; a=np.abs(y); return np.copysign(np.where(a<=.0031308,12.92*a,1.055*np.maximum(a,1e-12)**.41667-.055),y)
def near(p,step):  # distance to the nearest tie at which the step (8) or the half (1) changes, in last places
    a=np.maximum(np.abs(p),1e-4); sp=np.spacing(a.astype(np.float16)).astype(float); c=a/sp; b=(np.round((c-(step-.5))/step)*step+step-.5)*sp; return (a-b)/np.spacing(a.astype(F)).astype(float),b
def main():
    seed,out=int(sys.argv[1]),sys.argv[2]; nf,ng,nr,np3=map(int,sys.argv[3:7]); rng=np.random.default_rng(seed)
    def colours(n,k):
        v=rng.random((n,3)); return np.round(np.where(rng.random((n,3))<.5,v,v**3)*k).astype(int)
    fills,greys,p3s=[],[],[]; ch=[0,0,0]
    while len(fills)<36*nf:
        c=colours(2000000,1000); p=exact(c,1000,P.M1); d,_=near(p,8); m=np.abs(d); w=np.nonzero(((m<=3).sum(1)==1)&((m<=30).sum(1)==1)&(p>.04).all(1))[0]
        fills+=[('fill',tuple(map(int,c[i])),int(m[i].argmin()),float(d[i][m[i].argmin()])) for i in w]
    while len(greys)<36*ng:
        c=colours(1000000,1000); p=exact(c,1000,P.M1); d,b=near(p,1); m=np.abs(d); w=np.nonzero(((m<=3).sum(1)==1)&((m<=30).sum(1)==1)&(p>.04).all(1))[0]; k=m[w].argmin(1); lo,hi=p[w].copy(),p[w].copy(); r=np.arange(len(w)); e=np.spacing(b[w][r,k].astype(F))*40; lo[r,k]=b[w][r,k]-e; hi[r,k]=b[w][r,k]+e; f_=np.abs(P.tint(lo)-P.tint(hi))>.02
        greys+=[('grey',tuple(map(int,c[i])),int(m[i].argmin()),float(d[i][m[i].argmin()])) for i in w[f_]]
    while len(p3s)<36*np3:
        c=colours(2000000,10000); p=exact(c,10000,P.M2); d,_=near(p,8); m=np.abs(d); w=np.nonzero(((m<=3).sum(1)==1)&((m<=30).sum(1)==1)&(np.abs(p)>.04).all(1))[0]
        p3s+=[('p3',tuple(map(int,c[i])),int(m[i].argmin()),float(d[i][m[i].argmin()])) for i in w]
    rand=[('random',tuple(map(int,c)),-1,0.) for c in colours(36*nr,1000)]
    print('icon\tplace\tkind\tcolour\tchannel\tplaces')
    pos=lambda i:(72+i%6*146,72+i//6*146); fill=lambda c:'srgb:%.5f,%.5f,%.5f,1.00000'%tuple(v/1000 for v in c); HEAD='<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'
    for kind,L in (('F',fills[:36*nf]),('G',greys[:36*ng]),('R',rand),('P',p3s[:36*np3])):
        for n in range(0,len(L),36):
            icon='%s%dx%02d'%(kind,seed,n//36); d=os.path.join(out,icon,'Icon.icon'); os.makedirs(d+'/Assets'); layers=[]; shapes=''
            for i,(k,c,ch_,dist) in enumerate(L[n:n+36]):
                x,y=pos(i); text='display-p3 %.4f %.4f %.4f'%tuple(v/10000 for v in c) if kind=='P' else fill(c); print(icon,i,k,text,ch_,'%.3f'%dist,sep='\t'); r=f'<rect x="{x}" y="{y}" width="134" height="134" fill='
                if kind=='P': shapes+=r+f'"color({text})"/>'
                else:
                    open(f'{d}/Assets/l{i}.svg','w').write(HEAD+r+'"#FFFFFF"/></svg>'); layers.append({'image-name':f'l{i}.svg','name':f'l{i}','glass':False,'fill':{'solid':text}})
            if kind=='P': open(d+'/Assets/l0.svg','w').write(HEAD+shapes+'</svg>'); layers=[{'image-name':'l0.svg','name':'l0','glass':False}]
            json.dump({'fill':{'solid':fill((500,500,500))},'groups':[{'layers':layers,'name':'G0','shadow':{'kind':'none','opacity':.5},'translucency':{'enabled':False,'value':0},'specular':False}],'supported-platforms':{'circles':['watchOS'],'squares':'shared'}},open(d+'/icon.json','w'),indent=1)
main()
