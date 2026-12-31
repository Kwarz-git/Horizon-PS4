#!/usr/bin/env python3
"""Makes the file the game loads a mod from: modpack.py <mod id> <out.hps4>.

The mod, as compiled for the game, is linked alone, and every place where it names a function or a
value of the game is written down as a distance inside that game. The file works with that build
of the game only, whose mark it carries.
"""
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
work = here / "work"
built = work / "target" / "x86_64-scei-freebsd" / "release" / "build"
PAGE = 0x4000


def fail(why):
    sys.exit(f"modpack.py: {why}")


def rlib(package):
    found = sorted(built.glob(f"{package}/*/out/lib*.rlib"), key=lambda p: p.stat().st_mtime)
    if not found:
        fail(f"{package} is not built: run package.sh first")
    return found[-1]


def sections(data):
    offset, = struct.unpack_from("<Q", data, 0x28)
    size, count = struct.unpack_from("<HH", data, 0x3A)
    return [struct.unpack_from("<IIQQQQIIQQ", data, offset + i * size) for i in range(count)]


def symbols(data, kind):
    """The symbols of the table of `kind` (2: all, 11: dynamic): (name, section, value, binding)."""
    all_sections = sections(data)
    for s in all_sections:
        if s[1] != kind:
            continue
        names = all_sections[s[6]][4]
        for at in range(s[4], s[4] + s[5], 24):
            name, info, _, section, value, _ = struct.unpack_from("<IBBHQQ", data, at)
            end = data.index(b"\0", names + name)
            yield data[names + name:end].decode(), section, value, info >> 4


def main():
    ident, out = sys.argv[1], Path(sys.argv[2])
    dashed = ident.replace("_", "-")
    mark = (work / "out" / "client.id").read_text().strip().encode()
    if len(mark) != 32:
        fail("client.id is not 32 characters")
    game = (work / "out" / "horizon-client.elf").read_bytes()
    addresses = {name: value for name, section, value, _ in symbols(game, 2) if section and name}
    anchor = addresses.get("horizon_ps4_anchor")
    if anchor is None:
        fail("the game has no horizon_ps4_anchor")

    shim = rlib(f"horizon-ps4-mod-{dashed}")
    name = next(
        line.split()[0]
        for line in (work / "crates" / f"horizon-ps4-mod-{dashed}" / "Cargo.toml").read_text().split("[dependencies]")[1].splitlines()[1:]
        if line and line.split()[0] not in ("horizon-mod-host", "mod_api")
    )
    with tempfile.TemporaryDirectory() as folder:
        so = Path(folder) / "mod.so"
        subprocess.run(
            ["ld.lld-18", "-shared", "-m", "elf_x86_64", "-Bsymbolic", "-z", "now",
             "-z", f"max-page-size={PAGE}", "-z", "separate-loadable-segments",
             "--unresolved-symbols=ignore-all", "--whole-archive", str(shim), str(rlib(name)),
             "-o", str(so)],
            check=True,
        )
        mod = so.read_bytes()

    offset, = struct.unpack_from("<Q", mod, 0x20)
    size, count = struct.unpack_from("<HH", mod, 0x36)
    segments = []
    for i in range(count):
        kind, flags, at, vaddr, _, filesz, memsz, _ = struct.unpack_from("<IIQQQQQQ", mod, offset + i * size)
        if kind == 7:
            fail("the mod has thread-local values, which the loader does not do")
        if kind == 1:
            # The file's flags are execute, write, read: the console's are read, write, execute.
            protection = (flags >> 2 & 1) | (flags & 2) | (flags & 1) << 2
            segments.append((vaddr, mod[at:at + filesz], memsz, protection))
    end = max(v + m for v, _, m, _ in segments)
    end = (end + PAGE - 1) // PAGE * PAGE

    if any(s[1] in (14, 15) for s in sections(mod)):
        fail("the mod runs code when loaded, which the loader does not do")
    dynamic = list(symbols(mod, 11))
    entry = next((v for n, s, v, _ in dynamic if n == f"horizon_ps4_mod_{ident}" and s), None)
    if entry is None:
        fail("the mod has no entry function")
    relocations, missing = [], []
    for s in sections(mod):
        if s[1] == 9:
            fail("unexpected relocations without addends")
        if s[1] != 4:
            continue
        for at in range(s[4], s[4] + s[5], 24):
            where, info, addend = struct.unpack_from("<QQq", mod, at)
            kind, index = info & 0xFFFFFFFF, info >> 32
            if kind == 8:  # relative
                relocations.append((where, 0, addend))
                continue
            if kind not in (1, 6, 7):
                fail(f"a relocation of type {kind}, which the loader does not do")
            symbol, section, value, binding = dynamic[index]
            addend = addend if kind == 1 else 0
            if section:
                relocations.append((where, 0, value + addend))
            elif symbol in addresses:
                relocations.append((where, 1, addresses[symbol] + addend))
            elif f"horizon_ps4_import_{symbol}" in addresses:  # what the game only imports
                relocations.append((where, 1, addresses[f"horizon_ps4_import_{symbol}"] + addend))
            elif binding != 2:  # a weak one may stay empty
                missing.append(symbol)
    if missing:
        fail(f"the game lacks {len(missing)} of what the mod uses, the first: {missing[0]}")

    blob = bytearray(b"HPS4MOD1" + mark)
    blob += struct.pack("<QQQQ", anchor, end, entry, len(segments))
    for vaddr, data, memsz, protection in segments:
        blob += struct.pack("<QQQQ", vaddr, len(data), memsz, protection) + data
    blob += struct.pack("<Q", len(relocations))
    for where, in_game, value in relocations:
        blob += struct.pack("<QQQ", where, in_game, value & 0xFFFFFFFFFFFFFFFF)
    out.write_bytes(blob)
    print(f"modpack.py: {out} ({len(blob)} bytes, {sum(r[1] for r in relocations)} links to the game)")


main()
