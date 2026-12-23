"""Rewrite a PE32+ image so every section starts on a 4 KiB file offset, so
Wine can mmap it (shared between processes) instead of copying it.
Test-sandbox only: drops the Authenticode signature."""
import struct, sys

src, dst = sys.argv[1], sys.argv[2]
data = bytearray(open(src, 'rb').read())
pe = struct.unpack_from('<I', data, 0x3c)[0]
nsec = struct.unpack_from('<H', data, pe + 6)[0]
optsz = struct.unpack_from('<H', data, pe + 20)[0]
opt = pe + 24
assert struct.unpack_from('<H', data, opt)[0] == 0x20b
sec = opt + optsz
PAGE = 0x1000
align = lambda v: (v + PAGE - 1) & ~(PAGE - 1)

sections = []
for i in range(nsec):
    o = sec + 40 * i
    vsize, va, rsize, rptr = struct.unpack_from('<IIII', data, o + 8)
    sections.append((o, va, vsize, rsize, rptr))

headers_end = sec + 40 * nsec
new_headers = align(headers_end)
assert new_headers <= min(va for _, va, *_ in sections if va)
out = bytearray(data[:headers_end])
out.extend(b'\0' * (new_headers - headers_end))
moves = []
for o, va, vsize, rsize, rptr in sorted(sections, key=lambda s: s[4]):
    if rsize == 0 or rptr == 0:
        continue
    start = align(len(out))
    out.extend(b'\0' * (start - len(out)))
    out.extend(data[rptr:rptr + rsize])
    out.extend(b'\0' * (align(len(out)) - len(out)))
    moves.append((rptr, rsize, start))
    struct.pack_into('<II', out, o + 16, align(rsize), start)

def new_offset(old):
    for rptr, rsize, start in moves:
        if rptr <= old < rptr + rsize:
            return start + old - rptr
    return 0

def rva_to_offset(rva):
    for o, va, vsize, rsize, rptr in sections:
        if va <= rva < va + max(vsize, rsize):
            return new_offset(rptr + rva - va)
    return 0

struct.pack_into('<I', out, opt + 36, PAGE)          # FileAlignment
struct.pack_into('<I', out, opt + 60, new_headers)   # SizeOfHeaders
struct.pack_into('<I', out, opt + 64, 0)             # CheckSum
dirs = opt + 112
struct.pack_into('<II', out, dirs + 8 * 4, 0, 0)     # certificate table
dbg_rva, dbg_size = struct.unpack_from('<II', out, dirs + 8 * 6)
if dbg_rva:
    base = rva_to_offset(dbg_rva)
    for i in range(dbg_size // 28):
        e = base + 28 * i
        old = struct.unpack_from('<I', out, e + 24)[0]
        struct.pack_into('<I', out, e + 24, new_offset(old) if old else 0)
open(dst, 'wb').write(out)
print(f'{src}: {len(data)} -> {len(out)} bytes')
