"""Read PE icon resources as data only. No entry points are loaded."""
import ctypes as ct
from ctypes import wintypes as wt
from pathlib import Path
import struct
import sys


def verify_brand(payload, edge):
    """Check opaque BGRA pixels in the colour bitmap, excluding header and mask."""
    if len(payload) < 40 + edge * edge * 4 or struct.unpack_from("<IiiHH", payload) != (40, edge, edge * 2, 1, 32):
        raise ValueError("Invalid Sondle icon bitmap")
    orange = ink = 0
    low, high = 255, 0
    for blue, green, red, alpha in struct.iter_unpack("<BBBB", memoryview(payload)[40:40 + edge * edge * 4]):
        if alpha != 255:
            continue
        if red >= 253 and 86 <= green <= 137 and 20 <= blue <= 46:
            orange += 1
            low, high = min(low, green), max(high, green)
        elif (red, green, blue) == (23, 17, 15):
            ink += 1
    if orange < edge * edge // 4 or ink < edge * edge // 24 or high - low < 16:
        raise ValueError(f"Unexpected Sondle brand colors at {edge}px")


def extract(player):
    dll = ct.WinDLL("kernel32", use_last_error=True)

    def api(name, result, *args):
        fn = getattr(dll, name)
        fn.restype = result
        fn.argtypes = args
        return fn

    handle = wt.HANDLE
    load = api("LoadLibraryExW", handle, wt.LPCWSTR, handle, wt.DWORD)
    find = api("FindResourceW", handle, handle, handle, handle)
    size = api("SizeofResource", wt.DWORD, handle, handle)
    read = api("LoadResource", handle, handle, handle)
    lock = api("LockResource", handle, handle)
    free = api("FreeLibrary", wt.BOOL, handle)
    module = load(str(player.resolve()), None, 0x22)
    if not module:
        raise ct.WinError(ct.get_last_error())

    def resource(kind, number):
        ref = find(module, number, kind)
        if not ref:
            raise ValueError(f"Missing icon resource {number} in {player}")
        n = size(module, ref)
        data = lock(read(module, ref))
        if not data or not 0 < n <= 1024*1024:
            raise ValueError("Invalid PE icon size")
        return ct.string_at(data, n)

    try:
        group = resource(14, 1)
        if struct.unpack_from("<HHH", group) != (0, 1, 10):
            raise ValueError("Missing Windows icon sizes")
        directory = bytearray(group[:6])
        images = bytearray()
        for index, edge in enumerate((16,20,24,32,40,48,64,96,128,256)):
            pos = 6 + index*14
            row = group[pos:pos+14]
            payload = resource(3, int.from_bytes(row[12:], "little"))
            if (row[0] or 256) != edge or len(payload) != int.from_bytes(row[8:12], "little"):
                raise ValueError("Invalid icon resource")
            verify_brand(payload, edge)
            directory.extend(row[:12])
            directory.extend(struct.pack("<I", 166+len(images)))
            images.extend(payload)
        return directory + images
    finally:
        free(module)


if __name__ == "__main__":
    Path(sys.argv[2]).write_bytes(extract(Path(sys.argv[1])))
