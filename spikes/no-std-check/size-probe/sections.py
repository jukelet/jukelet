"""Print the size of the loadable sections of a 32-bit little-endian ELF file."""
import struct
import sys

data = open(sys.argv[1], "rb").read()
shoff, = struct.unpack_from("<I", data, 0x20)
shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x2E)
headers = [struct.unpack_from("<10I", data, shoff + i * shentsize) for i in range(shnum)]
names = headers[shstrndx][4]
total = 0
for name, kind, flags, _addr, _offset, size, *_ in headers:
    if flags & 0x2 and kind != 8 and size:  # allocated, not .bss
        label = data[names + name:data.index(b"\0", names + name)].decode()
        print(f"{label:<20}{size:>10}")
        total += size
print(f"{'flash total':<20}{total:>10}")
