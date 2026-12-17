"""Native keyboard regression against the production Windows executable."""
import os, json, math, struct, subprocess, tempfile, time, wave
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
    os.environ["SONDLE_PLAYBACK_TRACE"]="1"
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
        def scrub(frac, outside=False):
            start=state()
            x,y,span=start["scrub"]
            scale=start["scale"]
            def move(f,dy=0):
                pt=W.POINT(round((x+span*f)*scale),round((y+dy)*scale))
                assert user.ClientToScreen(hwnd,C.byref(pt))
                assert user.SetCursorPos(pt.x,pt.y)
            move(.12)
            time.sleep(.08)
            user.mouse_event(2,0,0,0,0)
            try:
                expect(lambda s:s["held_seek"],"scrub did not capture")
                for i in range(1,9):
                    move(.12+(frac-.12)*i/14)
                    time.sleep(.016)
                # Observe a changed pixel on the real progress line.
                dc=C.windll.user32.GetDC
                dc.argtypes=[W.HWND]
                dc.restype=W.HDC
                hdc=dc(hwnd)
                pixel=C.windll.gdi32.GetPixel
                pixel.argtypes=[W.HDC,C.c_int,C.c_int]
                pixel.restype=W.DWORD
                def sample(): return pixel(hdc,round((x+span*(.12+(.78*(frac-.12))))*scale),round(y*scale))
                try:
                    time.sleep(.09)
                    before=sample()
                    t=time.perf_counter()
                    move(frac,-36 if outside else 0)
                    while sample()==before and time.perf_counter()-t<1: time.sleep(.002)
                    elapsed=(time.perf_counter()-t)*1000
                    assert sample()!=before, "progress did not repaint"
                    print("scrub final move to visible progress ms",round(elapsed,2),flush=True)
                finally:
                    release=C.windll.user32.ReleaseDC
                    release.argtypes=[W.HWND,W.HDC]
                    release(hwnd,hdc)
                preview=expect(lambda s:abs(s["preview"]-frac)<.018,"preview missed pointer")
                assert preview["commits"]==start["commits"]
            finally:
                user.mouse_event(4,0,0,0,0)
            end=expect(lambda s:not s["held_seek"] and s["commits"]==start["commits"]+1
                       and not s["pending"] and abs(s["position"]-30000*frac)<850,"release missed seek")
            assert end["playing"]==start["playing"]
        scrub(.74,True)
        tap(0x20)
        expect(lambda s:s["playing"],"resume after drag failed")
        scrub(.42)
        tap(0x20)
        expect(lambda s:not s["playing"],"pause after drag failed")
        print("native_drag_seek=PASS")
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
        tap(ord("J"),control=True)
        expect(lambda s:s["drawer"] and not s["lyrics"] and not s["audio_tab"],"Queue did not open on Ctrl+J")
        tap(0x1B)
        expect(lambda s:not s["drawer"] and not s["lyrics"] and not s["audio_tab"],"Escape did not dismiss listening module")
        print("workspace_native_open_close=PASS")
        before=state()
        tap(ord("M"),control=True)
        expect(lambda s:s["mini"] and s["width"]<600 and s["height"]<240,"mini player did not resize")
        tap(0x1B)
        expect(lambda s:not s["mini"] and s["width"]==before["width"] and s["height"]==before["height"],"main player size not restored")
        tap(0xBC,control=True)
        expect(lambda s:s["settings"],"settings shortcut failed")
        tap(0x1B)
        expect(lambda s:not s["settings"],"settings did not dismiss")
        print("orange_native_window_and_settings=PASS")

        def point(x, y):
            scale=state()["scale"]
            pt=W.POINT(round(x*scale),round(y*scale))
            assert user.ClientToScreen(hwnd,C.byref(pt))
            assert user.SetCursorPos(pt.x,pt.y)
            time.sleep(.08)

        # Enter Home through navigation, then hold over the first recent
        # recording across at least two refreshes before releasing the mouse.
        point(34,96)
        user.mouse_event(2,0,0,0,0)
        user.mouse_event(4,0,0,0,0)
        home=expect(lambda s:s["page"]==0 and s["recent"] and not s["original"],
                    "Home did not expose the previous recording")
        time.sleep(.25)
        point(home["first_x"]+54,232)
        user.mouse_event(2,0,0,0,0)
        try:
            expect(lambda s:s["held"] and s["deferred"] and s["held_updates"]>=2
                   and not s["original"],"Home lost the pressed tile during refresh")
        finally:
            user.mouse_event(4,0,0,0,0)
        expect(lambda s:s["original"] and s["playing"] and s["position"]>0
               and not s["held"] and not s["deferred"],"Home click did not start the selected track")
        print("home_click_across_refresh=PASS")
        offer=expect(lambda s:s["update_notice"],"missing signed update notice")
        # The 1000x700 test window has a 190 px sidebar and an inset transport.
        height=offer["height"]/offer["scale"]
        point(785,height-147)
        user.mouse_event(2,0,0,0,0)
        user.mouse_event(4,0,0,0,0)
        expect(lambda s:s["update_offer"] and not s["update_notice"] and s["playing"],
               "dismissing the update hid the offer or stopped playback")
        point(42,height-170)
        user.mouse_event(2,0,0,0,0)
        user.mouse_event(4,0,0,0,0)
        expect(lambda s:s["page"]==14 and s["playing"],"sidebar update link did not open release notes")
        print("update_notice_and_persistent_link=PASS")
    finally:
        proc.terminate()
        proc.wait(timeout=8)
