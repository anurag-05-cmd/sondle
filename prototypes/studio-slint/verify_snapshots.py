"""Render landmarks from the Orange desktop themes. Native software screenshots."""
from pathlib import Path
from PIL import Image

RAIL = (22,22,24)
BG = (16,16,17)
DOCK = RAIL
ACCENT = (255,112,31)
SELECTION = (57,35,25)
RED = (255,98,123)
TEXT = (247,247,248)

def orange(im,box,count,label):
    matches=sum(r>244 and 80<=g<=169 and 13<=b<=68 for r,g,b in im.crop(box).get_flattened_data())
    assert matches>=count,f"{label}: {matches} orange pixels; need {count}"

def close(a,b,tol=5):
    return max(abs(x-y) for x,y in zip(a,b)) <= tol

def check(im,x,y,target,label):
    actual=im.getpixel((x,y))
    assert close(actual,target),f"{label} ({x},{y}): expected {target}, got {actual}"

def has(im,box,target,count,label):
    matches=sum(close(p,target) for p in im.crop(box).get_flattened_data())
    assert matches>=count,f"{label}: {matches} pixels; need {count}"

def verify(name,width,height):
    path=Path("snapshots")/f"{name}.ppm"
    im=Image.open(path).convert("RGB")
    im.save(path.with_suffix(".png"))
    assert im.size==(width,height),(name,im.size)
    if name=="mini":
        orange(im,(140,62,180,104),350,"mini play button")
        has(im,(100,12,340,42),TEXT,10,"mini song title")
        return
    if name=="appearance":
        orange(im,(310,10,960,300),400,"theme preview and done")
        has(im,(326,38,620,84),TEXT,20,"appearance title")
        return
    if name=="light":
        check(im,4,72,(255,255,255),"daylight rail")
        check(im,220,90,(248,248,250),"daylight canvas")
        has(im,(230,80,480,130),(23,23,25),25,"dark ink on light")
        orange(im,(width//2-25,height-64,width//2+25,height-10),350,"daylight transport")
        return
    if name=="midnight":
        check(im,68,82,(12,19,33),"collapsed rail and navy canvas")
        has(im,(10,90,50,320),(99,172,255),8,"blue active navigation")
        has(im,(148,194,500,250),TEXT,6,"list row title")
        return
    rail=62 if width<880 else 186 if width<=900 else 210
    side=278 if width>=1120 else 0
    main=width-rail-side
    content=min(1220,main-2*(14 if width<880 else 18 if width<=900 else 24))
    start=rail+(main-content)//2
    # Detail and listening pages have a full-width artwork wash. In the
    # preview the source is #ff782f, fading to the neutral workspace.
    header = {"detail":(51,30,20),"liked":(51,30,20),"focus":(61,36,23)}.get(name,BG)
    if name in ("detail","liked","focus"):
        check(im,rail+4,height-130,BG,f"{name} wash ends before dock")
    for x,y,c,label in [(width-90,5,RAIL,"header"),(4,72,RAIL,"rail"),(4,height-103,RAIL,"rail bottom"),(rail+4,72,header,"main gutter"),(width-8,height-8,DOCK,"dock")]:
        check(im,x,y,c,f"{name} {label}")
    if side:
        check(im,width-5,72,RAIL,"sidecar starts below header")
        check(im,width-5,height-103,RAIL,"sidecar reaches dock")
        has(im,(width-265,92,width-60,126),TEXT,10,"on deck heading")
    orange(im,(17,14,47,44),100,"brand icon")
    if rail>62: has(im,(57,0,179,36),TEXT,12,"brand wordmark")
    orange(im,(width//2-25,height-64,width//2+25,height-10),350,"centered playback button")
    active={"home":90,"search":130,"albums":278,"playlists":318,"narrow":90,"empty-home":90,"empty-playlists":318,"detail":318,"focus":170,"wide":90,"liked":238}.get(name)
    if active is not None:
        has(im,(10,active,rail-10,active+37),SELECTION,100,f"{name} active rail")
    if name in ("search","albums","playlists","empty-playlists"):
        has(im,(start,80,start+min(450,content),126),TEXT,20,f"{name} page title")
    if name in ("home","narrow","empty-home","wide"):
        has(im,(start,80,start+min(550,content),127),TEXT,20,"home title")
        if name=="empty-home":
            has(im,(start+10,154,start+400,200),TEXT,10,"first play title")
            orange(im,(start+10,220,start+185,275),250,"first play action")
        else:
            has(im,(start,137,start+300,171),TEXT,12,"rotation title")
            # Covers occupy two separate positions. A blank shelf must fail.
            for x in (start+16,start+210):
                assert not close(im.getpixel((x,233)),BG), "missing artwork"
            has(im,(start,404,start+330,525),TEXT,12,"playlist shelf")
        if width>1600:
            check(im,rail+8,170,BG,"capped central content")
    if name=="liked":
        has(im,(0,height-64,width//2-100,height-5),RED,40,"filled heart on dock")
    if name=="empty-playlists":
        orange(im,(start,162,start+146,202),100,"new playlist button")
        check(im,start+40,228,BG,"gap below creation action")
        has(im,(start+60,246,start+350,307),TEXT,10,"empty playlist card")
    if name=="detail":
        has(im,(start+145,114,start+int(content),174),TEXT,10,"liner title")
    print(f"sidecar_render={name}:PASS")

for spec in (("home",1240,780),("search",1240,780),("albums",1240,780),("playlists",1240,780),("narrow",820,600),("empty-home",1240,780),("empty-playlists",1240,780),("detail",1240,780),("focus",1240,780),("wide",1920,900),("liked",1240,780),("light",1360,820),("appearance",1240,780),("mini",432,130),("midnight",1240,780)):
    verify(*spec)
