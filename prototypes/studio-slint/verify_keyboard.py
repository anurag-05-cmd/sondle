"""Native keyboard regression against the production Windows executable."""
import json, math, struct, subprocess, tempfile, time, wave
from pathlib import Path
from keyboard_support import C, W, user, until, window_for, tap

with tempfile.TemporaryDirectory() as tmp:
    path=Path(tmp)
    audio=path/"fixture.wav"
    report=path/"state.json"
    with wave.open(str(audio),"wb") as f:
        f.setparams((1,2,44100,0,"NONE","not compressed"))
        second=b"".join(struct.pack("<h",int(7000*math.sin(2*math.pi*440*i/44100))) for i in range(44100))
        f.writeframes(second*30)
    proc=subprocess.Popen([str(Path("target/release/veloce.exe").resolve()),"studio-keyboard-probe",str(audio),str(report)])
    try:
        hwnd=until(lambda:window_for(proc.pid),"keyboard window missing")
        user.SetWindowPos(hwnd,W.HWND(-1),20,20,0,0,0x0001|0x0040)
        user.SetForegroundWindow(hwnd)
        until(lambda:user.GetForegroundWindow()==hwnd,"keyboard window not foreground")
        def state():
            try: return json.loads(report.read_text(encoding="utf-8"))
            except (FileNotFoundError, PermissionError, json.JSONDecodeError): return {}
        def expect(test,message):
            return until(lambda: (s if (s:=state()) and test(s) else None),message+"; last="+str(state()))
        expect(lambda s:not s["playing"] and s["queue"]==1,"initial paused track")
        tap(0x20)
        expect(lambda s:s["playing"] and s["position"]>0,"Space did not play")
        tap(0x20)
        paused=expect(lambda s:not s["playing"],"Space did not pause")
        tap(0x27)
        expect(lambda s:s["position"]>=paused["position"]+4000,"Right did not seek forward")
        tap(0x25)
        expect(lambda s:s["position"]<paused["position"]+1500,"Left did not seek back")
        tap(0x26)
        expect(lambda s:abs(s["volume"]-.85)<.011,"Up did not raise volume")
        tap(0x28)
        expect(lambda s:abs(s["volume"]-.8)<.011,"Down did not lower volume")
        tap(ord("M"))
        expect(lambda s:s["volume"]==0,"mute failed")
        tap(ord("M"))
        expect(lambda s:abs(s["volume"]-.8)<.011,"unmute failed")
        tap(ord("S"))
        expect(lambda s:s["shuffle"],"shuffle failed")
        tap(ord("R"))
        expect(lambda s:s["repeat"]==1,"repeat failed")
        tap(ord("R"))
        tap(ord("R"))
        expect(lambda s:s["repeat"]==0,"repeat reset failed")
        tap(ord("K"),control=True)
        expect(lambda s:s["search_focused"],"Ctrl+K did not focus search")
        tap(ord("A"))
        tap(0x20)
        tap(ord("B"))
        expect(lambda s:s["query"].lower()=="a b" and not s["playing"],"Space was stolen from text input")
        tap(0x25)
        tap(ord("C"))
        expect(lambda s:s["query"].lower()=="a cb" and not s["playing"],"Left was stolen from text input")
        tap(0x1B)
        expect(lambda s:not s["search_focused"] and not s["suggestions"],"Escape did not dismiss search")
        tap(0x20)
        expect(lambda s:s["playing"],"Space after search dismissal failed")
        tap(0x27,control=True)
        expect(lambda s:s["queue"]==0 and s["history"]>=1,"Ctrl+Right did not advance")
        print("sidecar_native_keyboard_text_focus=PASS")
    finally:
        proc.terminate()
        proc.wait(timeout=8)
