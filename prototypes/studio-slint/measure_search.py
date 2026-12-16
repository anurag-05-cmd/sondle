"""Windows Actions only. Measure Enter to the painted top-result card."""
import json, os, subprocess, tempfile, time, sys, wave
from pathlib import Path
from PIL import ImageGrab
from keyboard_support import C, W, user, until, window_for

def key(v,ctrl=False):
    if ctrl: user.keybd_event(17,0,0,0)
    user.keybd_event(v,0,0,0)
    user.keybd_event(v,0,2,0)
    if ctrl: user.keybd_event(17,0,2,0)

def probe(exe,live):
    with tempfile.TemporaryDirectory() as temp:
        root=Path(temp)
        (root/"Sondle").mkdir()
        (root/"Sondle/library.json").write_text(json.dumps(dict(version=2,likes=[],playlists=[],ui_zoom=100,update_mode=0)))
        audio=root/"keyboard.wav"
        with wave.open(str(audio),"wb") as w:
            w.setparams((1,2,44100,0,"NONE","not compressed"))
            w.writeframes(bytes(88200))
        args=["gui"] if live else ["studio-keyboard-probe",str(audio),str(root/"probe.json")]
        env=dict(os.environ,LOCALAPPDATA=temp,SLINT_SCALE_FACTOR="1",SLINT_BACKEND="winit-software")
        proc=subprocess.Popen([str(Path(exe).resolve()),*args],env=env,cwd=root)
        try:
            hwnd=until(lambda:window_for(proc.pid),"missing window")
            user.SetWindowPos(hwnd,W.HWND(-1),10,10,1000,700,0x40)
            user.SetForegroundWindow(hwnd)
            until(lambda:user.GetForegroundWindow()==hwnd,"focus")
            time.sleep(.35)
            origin=W.POINT(0,0)
            user.ClientToScreen(hwnd,C.byref(origin))
            def card():
                # Sample a panel strip right of the cover and the title ink.
                x,y=origin.x,origin.y
                im=ImageGrab.grab((x+310,y+208,x+630,y+286)).convert("RGB")
                panel=im.crop((0,0,320,16)).getcolors(6000) or []
                return any(n>2500 and rgb in ((28,30,36),(29,29,32),(34,36,41)) for n,rgb in panel) and im.crop((0,21,300,73)).convert("L").getextrema()[1]>180
            for label,term in [("cold","ADELE"),("warm","ABBA"),("repeat","ADELE")]:
                assert user.GetForegroundWindow()==hwnd
                key(75,True)
                time.sleep(.08)
                key(65,True)
                key(8)
                key(13)
                time.sleep(.25)
                key(75,True)
                time.sleep(.08)
                for ch in term: key(ord(ch))
                time.sleep(.04)
                start=time.perf_counter()
                key(13)
                while not card():
                    if proc.poll() is not None:raise RuntimeError("player exited")
                    if time.perf_counter()-start>(11 if live else 3):
                        if not live: raise AssertionError("fixture result did not render")
                        print(exe,"no live result in observation window",flush=True)
                        return
                    time.sleep(.006)
                print(exe,"live" if live else "fixture",label,"enter_to_card_ms",round(1000*(time.perf_counter()-start),1),flush=True)
        finally:
            if proc.poll() is None:proc.terminate()
            proc.wait(timeout=10)

for live in (False,True):
    for player in sys.argv[1:]:probe(player,live)
