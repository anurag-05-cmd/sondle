"""Run the production executable at three client sizes with public catalogue samples."""
import os
import subprocess
import urllib.request
from io import BytesIO
from pathlib import Path
from PIL import Image

art = Path("review-art")
art.mkdir(exist_ok=True)
for index, video in enumerate("POZs4Oi4gFY Fx3b85eDQvw 7ID-1jzek4Y khnokW3Mw24 qU9mHegkTc4 uSDWUx7S8dw PvM79DJ2PmM".split()):
    try:
        with urllib.request.urlopen(f"https://i.ytimg.com/vi/{video}/hqdefault.jpg",timeout=4) as response:
            with Image.open(BytesIO(response.read(512*1024))) as im:
                if im.size != (480,360):
                    raise ValueError("unexpected catalogue thumbnail")
                im.crop((105,45,375,315)).resize((256,256)).save(art/f"{index}.png")
    except (OSError,ValueError) as exc:
        print(f"::warning::No catalogue cover for {video}. Testing unavailable artwork. {exc}")

for w,h in ((1280,720),(1366,768),(1920,1080)):
    folder=Path(f"review-{w}")
    capture=subprocess.run(["target/release/veloce.exe","studio-snapshots",folder],check=True,timeout=75,stdout=subprocess.PIPE,text=True,
                   env={**os.environ,"SONDLE_CAPTURE_SIZE":str(w),"SLINT_SCALE_FACTOR":"1","SLINT_BACKEND":"winit-software"})
    print(w,capture.stdout,flush=True)
    for source in folder.glob("*.png"):
        with Image.open(source) as frame:
            assert frame.size==(w,h),(source,frame.size)
        source.replace(Path("snapshots")/f"{w}-{source.name}")
