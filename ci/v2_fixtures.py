"""Deterministic encoded streams. No external players, downloads or transcoding."""
from pathlib import Path
import math
import struct
from fragmented_fixture import child, children, fragmented_aac, full, u32


def aac():
    source = Path("tests/fixtures/tone.m4a").read_bytes()
    mdia = child(child(child(bytes(8)+source, b"moov"), b"trak"), b"mdia")
    rate = struct.unpack_from(">I", child(mdia, b"mdhd"), 20)[0]
    table = child(child(child(mdia, b"minf"), b"stbl"), b"stsz")
    ticks = struct.unpack_from(">I", table, 16)[0] * 8 * 1024
    count = math.ceil(190 * rate / ticks)
    init, movie, *parts = children(bytes(8) + fragmented_aac(source, count))
    track = struct.unpack_from(">I", child(child(movie, b"trak"), b"tkhd"), 20)[0]
    refs = b"".join(u32(len(a)+len(b), ticks, 0x90000000) for a,b in zip(parts[::2], parts[1::2]))
    index = full(b"sidx", 0, u32(track, rate, 0, 0, count) + refs)
    return init + movie + index + b"".join(parts), count * ticks / rate


def webm(path, tail=False, padded=False):
    def elem(tag, payload):
        if isinstance(payload, int):
            payload = payload.to_bytes(max(1, (payload.bit_length()+7)//8), "big")
        return bytes.fromhex(tag) + (0x10000000 | len(payload)).to_bytes(4, "big") + payload

    data = memoryview(Path(path).read_bytes())
    packets = []
    while data:
        n = int.from_bytes(data[:2], "little")
        assert 1 <= n <= 4096 and len(data) >= n+2
        packets.append(bytes(data[2:n+2]))
        data = data[n+2:]
    assert len(packets) == 1500
    header = elem("1a45dfa3", elem("4286",1)+elem("42f7",1)+elem("42f2",4)+elem("42f3",8)
                  +elem("4282",b"webm")+elem("4287",4)+elem("4285",2))
    info = elem("1549a966", elem("2ad7b1",1000000)+elem("4d80",b"Sondle")+elem("5741",b"Sondle")
                +elem("4489",struct.pack(">d",180000.)))
    head = b"OpusHead"+struct.pack("<BBHIhB",1,2,312 if padded else 0,48000,0,0)
    tracks = elem("1654ae6b",elem("ae",elem("d7",1)+elem("73c5",1)+elem("83",2)+elem("86",b"A_OPUS")
                  +elem("63a2",head)+elem("23e383",20000000)
                  +elem("e1",elem("b5",struct.pack(">d",48000.))+elem("9f",2))))
    def block(i,j):
        payload=b"\x81"+struct.pack(">hB",j*20,0x80)+packets[(i*250+j)%1500]
        if padded and i==35 and j==249:
            return elem("a0",elem("a1",payload)+elem("75a2",5000000))
        return elem("a3",payload)
    clusters = [elem("1f43b675",elem("e7",i*5000)+b"".join(
        block(i,j)
        for j in range(250))) for i in range(36)]

    def seek(offset):
        return elem("114d9b74",elem("4dbb",elem("53ab",bytes.fromhex("1c53bb6b"))+
                    elem("53ac",offset.to_bytes(8,"big"))))

    def cues(offset):
        rows = []
        for i,cluster in enumerate(clusters):
            rows.append(elem("bb",elem("b3",i*5000)+elem("b7",elem("f7",1)+elem("f1",offset.to_bytes(8,"big")))))
            offset += len(cluster)
        return elem("1c53bb6b", b"".join(rows))

    prefix = len(seek(0)+info+tracks)
    body = b"".join(clusters)
    table = cues(prefix if tail else prefix+len(cues(0)))
    return header+elem("18538067",seek(prefix+(len(body) if tail else 0))+info+tracks+
                       (body+table if tail else table+body)), 180.
