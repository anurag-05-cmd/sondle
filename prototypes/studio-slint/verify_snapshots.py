"""Render landmarks from the Orange desktop themes. Native software screenshots."""
from pathlib import Path
from PIL import Image

BG = (6,6,8)
DECK = (34,36,41)
ACCENT = (255,121,63)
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
    light=name=="light"
    midnight=name=="midnight"
    canvas=(248,248,250) if light else (12,19,33) if midnight else BG
    ink=(23,23,25) if light else TEXT
    accent=(99,172,255) if midnight else ACCENT
    def backdrop(y):
        amount=(.055 if light else .09)*max(0,1-y/(.72*height))
        return tuple(round(a+(b-a)*amount) for a,b in zip(canvas,accent))
    # Header, rail and scroll gutter share a single vertical fade. Both
    # sides of its bottom edge must converge on the untinted canvas.
    edge=int(.72*height)
    check(im,4,edge-2,canvas,f"{name} fade end")
    check(im,4,edge+2,canvas,f"{name} canvas below fade")
    assert close(im.getpixel((4,edge-2)),im.getpixel((4,edge+2)),2),f"{name} clipped gradient"
    rail=62 if width<880 or midnight else 190
    deck=width>=1060 and name!="focus"
    main=width-rail-(406 if deck else 0)
    content=min(1220,main-2*(14 if rail==62 else 26))
    start=rail+(main-content)//2
    for x,y,label in [(width-90,5,"header"),(4,72,"rail"),(4,height-124,"rail bottom"),(rail+4,72,"gutter"),(width-8,height-8,"inset")]:
        check(im,x,y,backdrop(y),f"{name} {label}")
    inset=max(16,(height-816)//2)
    bottom=height-inset
    if deck:
        if not midnight:
            check(im,width-22,inset+56,(238,238,242) if light else DECK,"listening surface")
        has(im,(width-398,inset+11,width-90,inset+53),ink,8,"module tabs")
        has(im,(width-236,bottom-118,width-186,bottom-68),accent,350,"player transport")
        has(im,(width-376,bottom-240,width-54,bottom-208),ink,10,"playing title")
    else:
        orange(im,(width//2-25,height-93,width//2+25,height-43),350,"compact transport")
    orange(im,(17,14,47,44),100,"brand icon")
    if rail>62: has(im,(57,0,179,42),ink,12,"brand wordmark")
    active={"home":78,"search":120,"albums":220,"playlists":262,"narrow":78,"empty-home":78,"empty-playlists":262,"detail":262,"wide":78,"liked":178,"midnight":220}.get(name)
    if active is not None:
        has(im,(10,active,rail-10,active+37),accent,14,f"{name} active navigation")
    if name in ("search","albums","playlists","empty-playlists","midnight"):
        has(im,(start,80,start+min(450,content),126),ink,20,"page title")
    if name in ("home","narrow","empty-home","wide","light"):
        has(im,(start,80,start+min(550,content),127),ink,20,"home title")
        if name=="empty-home":
            has(im,(start+10,154,start+400,200),ink,10,"first play title")
            orange(im,(start+10,220,start+185,275),250,"first play action")
        else:
            has(im,(start,137,start+300,171),ink,12,"rotation title")
            for x in (start+16,start+210):
                assert not close(im.getpixel((x,233)),backdrop(233)), "missing artwork"
            has(im,(start,400,start+330,525),ink,12,"playlist shelf")
    if name=="liked":
        has(im,(width-120,height-247,width-32,height-177),RED,40,"liked recording")
    if name=="empty-playlists":
        orange(im,(start,162,start+146,202),100,"new playlist button")
        check(im,start+40,228,backdrop(228),"gap below creation action")
        has(im,(start+60,246,start+350,307),ink,10,"empty playlist")
    if name=="detail":
        has(im,(start+135,80,start+content,128),ink,10,"playlist title")
        orange(im,(start+135,160,start+230,200),350,"collection play")
        check(im,start+400,285,backdrop(285),"playing row remains neutral")
        has(im,(start,264,start+5,320),accent,15,"playing marker")
    print(f"sidecar_render={name}:PASS")

for spec in (("home",1240,780),("search",1240,780),("albums",1240,780),("playlists",1240,780),("narrow",820,600),("empty-home",1240,780),("empty-playlists",1240,780),("detail",1240,780),("focus",1240,780),("wide",1920,900),("liked",1240,780),("light",1360,820),("appearance",1240,780),("mini",432,130),("midnight",1240,780)):
    verify(*spec)
