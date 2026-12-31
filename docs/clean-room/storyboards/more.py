"""more.py OUT SEED N: storyboards and xibs of our own for eight things ibtool newly takes, N random ones of each; OUT/list.json has each one's group.
scroll: a scroll view's constraints on its own guides, the guide the first or the second item. deep: constraints on views deeper than the holder's
subviews. action: a plain view of a control's class with an action. caccess: accessibility settings of views in table and collection cells. spacing: a
stack view's spacing by size class. page: a segue to a page view controller, with and without an identifier. contain: a container view's settings.
embed: a container view with a page view controller in it."""
import json,os,random,sys
OUT,SEED,N=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); R=random.Random(SEED); AL='ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz0123456789'
used=set()
def ID():
    while True:
        w=''.join(R.choice(AL) for _ in range(8)); i=f'{w[:3]}-{w[3:5]}-{w[5:]}'
        if i not in used: used.add(i); return i
W=['gauge','kettle','ledger','marble','nickel','orchid','pepper','quartz','ribbon','saddle','timber','velvet']
word=lambda:R.choice(W)+str(R.randrange(100)); chance=lambda p:R.random()<p
rect=lambda x,y,w,h:'<rect key="frame" '+' '.join(f'{k}="{"0.0" if v==0 else v}"' for k,v in zip(('x','y','width','height'),(x,y,w,h)))+'/>'
MASK='<autoresizingMask key="autoresizingMask" widthSizable="YES" heightSizable="YES"/>'; FIX='<autoresizingMask key="autoresizingMask" flexibleMaxX="YES" flexibleMaxY="YES"/>'
def con(a,x,b=None,y=None,c=0): return f'<constraint firstItem="{a}" firstAttribute="{x}"'+(f' secondItem="{b}" secondAttribute="{y or x}"' if b else '')+(f' constant="{c}"' if c else '')+f' id="{ID()}"/>'
def own(x,c): return f'<constraint firstAttribute="{x}" constant="{c}" id="{ID()}"/>'
def color(): return '<color key="backgroundColor" '+' '.join(f'{k}="{R.randrange(0,9)/8}"' for k in('red','green','blue'))+' alpha="1" colorSpace="custom" customColorSpace="sRGB"/>'
def access(p=1): return '' if not chance(p) else '<accessibility key="accessibilityConfiguration"'+''.join(f' {k}="{word()}"' for k in('hint','identifier','label') if chance(.6))+'/>'
def acc():
    a=access(); return a if '=' in a[45:] else f'<accessibility key="accessibilityConfiguration" identifier="{word()}"/>'
def view(i,f,inside='',auto=False,kind='view',more='',cons='',tail=''):
    return f'<{kind} contentMode="scaleToFill"{more}{" "+chr(116)+"ranslatesAutoresizingMaskIntoConstraints="+chr(34)+"NO"+chr(34) if auto else ""} id="{i}">{f}{"" if auto else FIX}{"<subviews>"+inside+"</subviews>" if inside else ""}{color() if chance(.4) and kind=="view" else ""}{"<constraints>"+cons+"</constraints>" if cons else ""}{tail}</{kind}>'
def label(i,f,auto=False,tail=''): return f'<label opaque="NO" userInteractionEnabled="NO" contentMode="left" horizontalHuggingPriority="251" verticalHuggingPriority="251" text="{word()}" textAlignment="natural" lineBreakMode="tailTruncation" baselineAdjustment="alignBaselines" adjustsFontSizeToFit="NO"{" translatesAutoresizingMaskIntoConstraints="+chr(34)+"NO"+chr(34) if auto else ""} id="{i}">{f}{"" if auto else FIX}{tail.replace("@ACC","")}<fontDescription key="fontDescription" type="system" pointSize="17"/><nil key="textColor"/><nil key="highlightedColor"/></label>'
def root(inside,cons='',w=393,h=852,key=' key="view"',i=None,tail=''):
    return f'<view{key} contentMode="scaleToFill" id="{i or ID()}">{rect(0,0,w,h)}{MASK}<subviews>{inside}</subviews><viewLayoutGuide key="safeArea" id="{ID()}"/><color key="backgroundColor" red="1" green="1" blue="1" alpha="1" colorSpace="custom" customColorSpace="sRGB"/>{"<constraints>"+cons+"</constraints>" if cons else ""}{tail}</view>'
HEAD='<?xml version="1.0" encoding="UTF-8"?>\n<document type="com.apple.InterfaceBuilder3.CocoaTouch.{t}" version="3.0" toolsVersion="23504" targetRuntime="iOS.CocoaTouch" propertyAccessControl="none" useAutolayout="YES" useTraitCollections="YES" useSafeAreas="YES" colorMatched="YES"{i}><device id="retina6_12" orientation="portrait" appearance="light"/><dependencies><plugIn identifier="com.apple.InterfaceBuilder.IBCocoaTouchPlugin" version="23506"/><capability name="Safe area layout guides" minToolsVersion="9.0"/><capability name="documents saved in the Xcode 8 format" minToolsVersion="8.0"/></dependencies>'
def board(scenes,first): return HEAD.format(t='Storyboard.XIB',i=f' initialViewController="{first}"')+'<scenes>'+''.join(f'<scene sceneID="{ID()}"><objects>{s}<placeholder placeholderIdentifier="IBFirstResponder" id="{ID()}" userLabel="First Responder" sceneMemberID="firstResponder"/></objects><point key="canvasLocation" x="{100+700*k}" y="100"/></scene>' for k,s in enumerate(scenes))+'</scenes></document>\n'
def xib(objs): return HEAD.format(t='XIB',i='')+f'<objects><placeholder placeholderIdentifier="IBFilesOwner" id="-1" userLabel="File\'s Owner"/><placeholder placeholderIdentifier="IBFirstResponder" id="-2" customClass="UIResponder"/>{objs}</objects></document>\n'
def ctl(v,i=None,more='',tail='',kind='viewController'): return f'<{kind} id="{i or ID()}"{more} sceneMemberID="viewController">{v}{tail}</{kind}>'
def either(r): # a storyboard of one controller or a xib of its view
    if chance(.5): return xib(r(' ')),'xib'
    i=ID(); return board([ctl(r(' key="view" '),i)],i),'storyboard'
def pins(a,b,sides=('top','leading','bottom','trailing'),flip=None): return [con(*((b,s,a) if (chance(.5) if flip is None else flip) else (a,s,b)),c=R.choice([0,0,8,12,16,20])) for s in sides]
def scroll():
    s,inn,cg,fg,rt=(ID() for _ in range(5)); w,h=R.choice([(300,400),(361,500),(393,852)]); x,y=R.choice([(0,0),(16,100),(20,59)]); kids=label(inn,rect(0,0,w,R.choice([300,600])),True) if chance(.4) else view(inn,rect(0,0,w,R.choice([400,900])),auto=True)
    c=pins(inn,cg); g=[f'<viewLayoutGuide key="contentLayoutGuide" id="{cg}"/>',f'<viewLayoutGuide key="frameLayoutGuide" id="{fg}"/>']
    if chance(.7): c.append(con(*((fg,'width',inn) if chance(.5) else (inn,'width',fg))))
    if chance(.3): c.append(con(*((fg,'height',inn) if chance(.5) else (inn,'height',fg))))
    if chance(.3): c+=[con(inn,'width',s)]
    R.shuffle(c); sv=f'<scrollView clipsSubviews="YES" multipleTouchEnabled="YES" contentMode="scaleToFill" translatesAutoresizingMaskIntoConstraints="NO" id="{s}">{rect(x,y,w,h)}<subviews>{kids}</subviews><constraints>{"".join(c)}</constraints>{"".join(g)}</scrollView>'
    o=pins(s,rt); return either(lambda k:root(sv,''.join(o),key=k.rstrip(),i=rt))
def nest(d,w,h): # d views in one another, with ids
    L=[ID() for _ in range(d)]; t=''
    for k in range(d-1,-1,-1):
        x,y=(R.choice([0,8,10,24]),R.choice([0,5,12,30])); sib=view(ID(),rect(4,4,10,10)) if chance(.3) else ''
        t=(label(L[k],rect(x,y,w-40*k,40),True) if k==d-1 and chance(.5) else view(L[k],rect(x,y,w-40*k,h-60*k),t+sib,auto=True))
    return L,t
def deep():
    L,t=nest(R.choice([3,3,4]),300,300); rt,h=ID(),ID(); c=pins(L[0],h,('top','leading')); A=['top','leading','trailing','bottom','centerX','centerY']; k=R.sample(range(1,len(L)),R.choice([1,2,2]) if len(L)>2 else 1)
    for j in k:
        for s in R.sample(A,R.choice([1,2,3])): c.append(con(*((L[j],s,h) if chance(.5) else (h,s,L[j])),c=R.choice([0,4,10,-6])))
    if len(L)>2 and chance(.4): c.append(con(L[1],'width',L[2]))
    if chance(.4): z=ID(); t+=view(z,rect(200,200,30,30),auto=True); c+=[con(z,'top',L[1],'bottom'),con(L[-1],'leading',z)]
    R.shuffle(c); m=view(h,rect(10,60,340,400),t,auto=True,cons=''.join(c)); o=pins(h,rt,('top','leading')); return either(lambda k:root(m,''.join(o),key=k.rstrip(),i=rt))
def action():
    n=R.choice([1,2,3]); vs=''; vc=ID(); own_=chance(.5)
    for k in range(n):
        ev=R.choice(['touchUpInside','valueChanged']); m=f' customClass="{R.choice(["Dial","Knob","Lever"])}"'+(' customModule="App" customModuleProvider="target"' if chance(.6) else ''); a=''.join(f'<action selector="{s}:" destination="@V" eventType="{ev}" id="{ID()}"/>' for s in R.sample(W,R.choice([1,1,2]))); vs+=view(ID(),rect(20,80*k+60,60,40),more=m,tail=f'<connections>{a}</connections>')
    if chance(.5): vs+=f'<button opaque="NO" contentMode="scaleToFill" contentHorizontalAlignment="center" contentVerticalAlignment="center" buttonType="system" lineBreakMode="middleTruncation" id="{ID()}">{rect(200,60,80,40)}{FIX}<state key="normal" title="{word()}"/><connections><action selector="{R.choice(W)}:" destination="@V" eventType="touchUpInside" id="{ID()}"/></connections></button>'
    if chance(.4): return xib(root(vs.replace('@V','-1'),key='')),'xib'
    return board([ctl(root(vs.replace('@V',vc)),vc,' customClass="Panel" customModule="App" customModuleProvider="target"')],vc),'storyboard'
def tree(d=0): # views in a cell, some with settings
    t=''
    for k in range(R.choice([1,2,3]) if d<2 else 0):
        f=rect(10+30*k,4,28,20); t+=label(ID(),f,tail=acc() if chance(.6) else '') if chance(.5) else (lambda i,s:f'<view contentMode="scaleToFill" id="{i}">{f}{FIX}{"<subviews>"+s+"</subviews>" if s else ""}{acc() if chance(.6) else ""}</view>')(ID(),tree(d+1))
    return t
def caccess():
    vc,t=ID(),tree()
    if 'accessibilityConf' not in t: t+=label(ID(),rect(100,4,40,20),tail=acc())
    if chance(.5):
        cell=f'<tableViewCell clipsSubviews="YES" contentMode="scaleToFill" preservesSuperviewLayoutMargins="YES" selectionStyle="default" indentationWidth="10" reuseIdentifier="{word()}" id="@C">{rect(0,50,393,44)}<autoresizingMask key="autoresizingMask"/><tableViewCellContentView key="contentView" opaque="NO" clipsSubviews="YES" multipleTouchEnabled="YES" contentMode="center" preservesSuperviewLayoutMargins="YES" insetsLayoutMarginsFromSafeArea="NO" tableViewCell="@C" id="{ID()}">{rect(0,0,393,44)}<autoresizingMask key="autoresizingMask"/><subviews>{t}</subviews></tableViewCellContentView></tableViewCell>'.replace('@C',ID())
        if chance(.4): return xib(cell),'xib'
        tv=ID(); return board([ctl(f'<tableView key="view" clipsSubviews="YES" contentMode="scaleToFill" alwaysBounceVertical="YES" dataMode="prototypes" style="plain" separatorStyle="default" rowHeight="-1" estimatedRowHeight="-1" sectionHeaderHeight="-1" estimatedSectionHeaderHeight="-1" sectionFooterHeight="-1" estimatedSectionFooterHeight="-1" id="{tv}">{rect(0,0,393,852)}{MASK}{color()}<prototypes>{cell}</prototypes><connections><outlet property="dataSource" destination="{vc}" id="{ID()}"/><outlet property="delegate" destination="{vc}" id="{ID()}"/></connections></tableView>',vc,kind='tableViewController')],vc),'storyboard'
    cell=f'<collectionViewCell opaque="NO" clipsSubviews="YES" multipleTouchEnabled="YES" contentMode="center"{" reuseIdentifier="+chr(34)+word()+chr(34)} id="{ID()}">{rect(0,0,200,90)}<autoresizingMask key="autoresizingMask" flexibleMaxX="YES" flexibleMaxY="YES"/><collectionViewCellContentView key="contentView" opaque="NO" clipsSubviews="YES" multipleTouchEnabled="YES" contentMode="center" insetsLayoutMarginsFromSafeArea="NO" id="{ID()}">{rect(0,0,200,90)}<autoresizingMask key="autoresizingMask"/><subviews>{t}</subviews></collectionViewCellContentView></collectionViewCell>'
    if chance(.4): return xib(cell),'xib'
    return board([ctl(f'<collectionView key="view" clipsSubviews="YES" multipleTouchEnabled="YES" contentMode="scaleToFill" dataMode="prototypes" id="{ID()}">{rect(0,0,393,852)}{MASK}{color()}<collectionViewFlowLayout key="collectionViewLayout" minimumLineSpacing="10" minimumInteritemSpacing="10" id="{ID()}"><size key="itemSize" width="200" height="90"/><size key="headerReferenceSize" width="0.0" height="0.0"/><size key="footerReferenceSize" width="0.0" height="0.0"/><inset key="sectionInset" minX="0.0" minY="0.0" maxX="0.0" maxY="0.0"/></collectionViewFlowLayout><cells>{cell}</cells><connections><outlet property="dataSource" destination="{vc}" id="{ID()}"/><outlet property="delegate" destination="{vc}" id="{ID()}"/></connections></collectionView>',vc,kind='collectionViewController')],vc),'storyboard'
def spacing():
    s=''
    for k in range(R.choice([1,1,2])):
        i=ID(); keys=R.sample(['heightClass=regular-widthClass=compact','heightClass=compact','widthClass=regular','heightClass=regular-widthClass=regular','widthClass=compact','heightClass=regular'],1 if chance(.85) else 2); v=''.join(f'<variation key="{q}"'+(f' spacing="{R.choice([0,2,6,12,20,7.5])}"' if (z:=chance(.9)) else '')+(f' axis="{R.choice(["vertical","horizontal"])}"' if not z else '')+'/>' for q in keys)
        if 'spacing=' not in v: v=v.replace('/>',' spacing="9"/>',1)
        n=R.choice([2,3]); s+=f'<stackView opaque="NO" contentMode="scaleToFill"{" axis="+chr(34)+"vertical"+chr(34) if chance(.5) else ""}{" distribution="+chr(34)+"fillEqually"+chr(34) if chance(.3) else ""}{f" spacing={chr(34)}{R.choice([4,8,10.5])}{chr(34)}" if chance(.6) else ""} id="{i}">{rect(20,60+200*k,240,150)}{FIX}<subviews>{"".join(view(ID(),rect(0,0,60,40)) for _ in range(n))}</subviews>{v}</stackView>'
    return either(lambda k:root(s,key=k.rstrip()))
def pagectl(i,ident): return f'<pageViewController{f" storyboardIdentifier={chr(34)}{word()}{chr(34)}" if ident else ""}{" autoresizesArchivedViewToFullSize="+chr(34)+"NO"+chr(34) if chance(.5) else ""}{" customClass="+chr(34)+"Pages"+chr(34)+" customModule="+chr(34)+"App"+chr(34)+" customModuleProvider="+chr(34)+"target"+chr(34) if chance(.4) else ""} transitionStyle="{R.choice(["scroll","pageCurl"])}" navigationOrientation="{R.choice(["horizontal","vertical"])}" spineLocation="none" id="{i}" sceneMemberID="viewController">{"<navigationItem key="+chr(34)+"navigationItem"+chr(34)+f" id={chr(34)}{ID()}{chr(34)}/>" if chance(.2) else ""}</pageViewController>'
def page():
    a,p=ID(),ID(); kind=R.choice(['show','presentation']); s=f'<segue destination="{p}" kind="{kind}"{f" identifier={chr(34)}{word()}{chr(34)}" if chance(.6) else ""} id="{ID()}"/>'
    if chance(.5): v,t=root(view(ID(),rect(10,60,100,40))),f'<connections>{s}</connections>'
    else: v,t=root(f'<button opaque="NO" contentMode="scaleToFill" contentHorizontalAlignment="center" contentVerticalAlignment="center" buttonType="system" lineBreakMode="middleTruncation" id="{ID()}">{rect(40,60,80,40)}{FIX}<state key="normal" title="{word()}"/><connections>{s}</connections></button>'),''
    L=[ctl(v,a,tail=t),pagectl(p,chance(.5))]; return board(L if chance(.6) else L[::-1],a),'storyboard'
def container(dest,extra):
    m=f' opaque="NO" contentMode="scaleToFill"'; o={'horizontalHuggingPriority':R.choice(['251','750']),'verticalHuggingPriority':R.choice(['249','800']),'clearsContextBeforeDrawing':'NO','layoutMarginsFollowReadableWidth':'YES','userInteractionEnabled':'NO','clipsSubviews':'YES'}; pick=[k for k in o if chance(.4)] if extra else []
    if extra and not pick: pick=[R.choice(list(o))]
    rt=f'<userDefinedRuntimeAttributes>'+''.join(f'<userDefinedRuntimeAttribute type="{t}" keyPath="{R.choice(W)}"{e}' for t,e in R.sample([('boolean',' value="YES"/>'),('string',' value="moss"/>'),('number','><integer key="value" value="7"/></userDefinedRuntimeAttribute>')],R.choice([1,2])))+'</userDefinedRuntimeAttributes>' if extra and chance(.4) else ''
    return f'<containerView{m}{"".join(f" {k}={chr(34)}{o[k]}{chr(34)}" for k in pick)} id="{ID()}">{rect(16,R.choice([100,300]),200,120)}{FIX}{color() if chance(.4) else ""}{rt}<connections><segue destination="{dest}" kind="embed"{f" identifier={chr(34)}{word()}{chr(34)}" if chance(.5) else ""} id="{ID()}"/></connections></containerView>'
def contain():
    a,b=ID(),ID(); return board([ctl(root((view(ID(),rect(10,20,30,30)) if chance(.5) else '')+container(b,True)),a),ctl(root(view(ID(),rect(0,0,50,50)),w=200,h=120),b)],a),'storyboard'
def embed():
    a,b=ID(),ID(); return board([ctl(root((view(ID(),rect(10,20,30,30)) if chance(.5) else '')+container(b,chance(.3))),a),pagectl(b,chance(.4))],a),'storyboard'
if __name__=='__main__':
    os.makedirs(OUT,exist_ok=True); M=[]
    for g in(scroll,deep,action,caccess,spacing,page,contain,embed):
        for k in range(N): t,e=g(); n=f'{g.__name__}{SEED}x{k:02}'; open(f'{OUT}/{n}.{e}','w').write(t); M.append({'name':f'{n}.{e}','group':g.__name__})
    json.dump(M,open(OUT+'/list.json','w'),indent=0); print(len(M))
