"""imports.py FILE.exe: prints the libraries that Windows has to load for this program, and fails if one of them is a C
runtime that a fresh Windows may not have. Reads the import tables; a library that is only mentioned in a text does not count."""
import struct, sys

d = open(sys.argv[1], "rb").read()
u16 = lambda o: struct.unpack_from("<H", d, o)[0]
u32 = lambda o: struct.unpack_from("<I", d, o)[0]
pe = u32(0x3C)
assert d[:2] == b"MZ" and d[pe : pe + 4] == b"PE\0\0", "no Windows program"
opt = pe + 24
assert u16(opt) == 0x20B, "not 64 bit"
first = opt + u16(pe + 20)
sections = [struct.unpack_from("<IIII", d, first + 40 * i + 8) for i in range(u16(pe + 6))]  # size, address, size in the file, place in the file


def place(address):
    return next(address - a + p for size, a, raw, p in sections if a <= address < a + max(size, raw))


def names(directory, step, field):
    address = u32(opt + 112 + 8 * directory)
    at = place(address) if address else None
    while at is not None and u32(at + field):
        n = place(u32(at + field))
        yield d[n : d.index(b"\0", n)].decode().lower()
        at += step


found = sorted({*names(1, 20, 12), *names(13, 32, 4)})  # loaded at the start, loaded when first used
print("libraries it needs:", *found)
assert "kernel32.dll" in found, "that cannot be right"
runtime = [n for n in found if n != "msvcrt.dll" and n.startswith(("vcruntime", "msvcp", "msvcr", "ucrtbase", "api-ms-win-crt", "libgcc", "libwinpthread"))]
sys.exit(f"needs a runtime that a fresh Windows may not have: {runtime}" if runtime else 0)
