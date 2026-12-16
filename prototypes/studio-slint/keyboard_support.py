"""Native keyboard regression against the production Windows executable."""
import ctypes as C
from ctypes import wintypes as W
import time

user = C.windll.user32
try:
    user.SetProcessDpiAwarenessContext(C.c_void_p(-4))
except Exception:
    pass
CALLBACK = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
user.EnumWindows.argtypes = [CALLBACK, W.LPARAM]
user.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]
user.IsWindowVisible.argtypes = [W.HWND]
user.GetClientRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
user.SetWindowPos.argtypes = [W.HWND,W.HWND,C.c_int,C.c_int,C.c_int,C.c_int,W.UINT]
user.SetForegroundWindow.argtypes = [W.HWND]
user.GetForegroundWindow.restype = W.HWND
user.ClientToScreen.argtypes = [W.HWND,C.POINTER(W.POINT)]
user.SetCursorPos.argtypes = [C.c_int,C.c_int]
user.mouse_event.argtypes = [W.DWORD,W.DWORD,W.DWORD,W.DWORD,C.c_size_t]
user.keybd_event.argtypes = [C.c_ubyte,C.c_ubyte,W.DWORD,C.c_size_t]

def until(check, message):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.08)
    raise AssertionError(message)

def window_for(pid):
    windows = []
    @CALLBACK
    def visit(hwnd, _):
        owner = W.DWORD()
        user.GetWindowThreadProcessId(hwnd,C.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            rect = W.RECT()
            if user.GetClientRect(hwnd, C.byref(rect)) and rect.right > 0 and rect.bottom > 0:
                windows.append(hwnd)
        return True
    user.EnumWindows(visit,0)
    return windows[0] if windows else None

def tap(key, control=False):
    if control:
        user.keybd_event(0x11,0,0,0)
    user.keybd_event(key,0,0,0)
    time.sleep(.05)
    user.keybd_event(key,0,2,0)
    if control:
        user.keybd_event(0x11,0,2,0)
    time.sleep(.15)
