"""Copy a LoRA GGUF without the tensors of some layers (stdlib only). Usage: drop_layers.py in.gguf out.gguf 6 17"""
import struct, sys
b = open(sys.argv[1], "rb").read(); lo, hi = int(sys.argv[3]), int(sys.argv[4]); pos = 0
def take(fmt):
    global pos
    v = struct.unpack_from("<" + fmt, b, pos)[0]; pos += struct.calcsize("<" + fmt); return v
def string():
    global pos
    n = take("Q"); s = b[pos:pos + n]; pos += n; return s
SIZE = {0: "B", 1: "b", 2: "H", 3: "h", 4: "I", 5: "i", 6: "f", 7: "?", 10: "Q", 11: "q", 12: "d"}
def value(t):
    if t == 8: return string()
    if t == 9:
        et, n = take("I"), take("Q"); return [value(et) for _ in range(n)]
    return take(SIZE[t])
assert b[:4] == b"GGUF"; pos = 4; version, n_t, n_kv = take("I"), take("Q"), take("Q")
align = 32
for _ in range(n_kv):
    k = string(); v = value(take("I"))
    if k == b"general.alignment": align = v
kv_end = pos; tensors = []
for _ in range(n_t):
    start = pos; name = string(); nd = take("I"); dims = [take("Q") for _ in range(nd)]; typ = take("I"); body = b[start:pos]; off = take("Q")
    n = 1
    for d in dims: n *= d
    tensors.append((name.decode(), body, off, n * {0: 4, 1: 2}[typ]))  # F32, F16
data = (pos + align - 1) // align * align
keep = [t for t in tensors if not (t[0].startswith("blk.") and lo <= int(t[0].split(".")[1]) <= hi)]
head = bytearray(b[:kv_end]); struct.pack_into("<Q", head, 8, len(keep)); blob = bytearray()
for name, body, off, size in keep:
    head += body + struct.pack("<Q", len(blob)); blob += b[data + off:data + off + size]; blob += bytes(-len(blob) % align)
head += bytes(-len(head) % align)
open(sys.argv[2], "wb").write(head + blob)
print(len(tensors), "->", len(keep), "tensors; layers kept:", sorted({int(t[0].split('.')[1]) for t in keep if t[0].startswith('blk.')}))
