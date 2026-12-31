#!/usr/bin/env python3
"""Writes rustc-data.bin: what the console's compiler needs to make mod files for one build of
the game. Run after horizon/package.sh.

Usage: payload.py ARTIFACTS SYMBOLS OUT
ARTIFACTS is the game build's `cargo build --message-format=json` output, SYMBOLS the game's
`llvm-nm --defined-only --extern-only` listing.

The libraries kept are those a mod of the catalogue reads: each is compiled here to find out.
"""
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ps4 = Path(__file__).resolve().parent.parent
work = ps4 / "horizon" / "work"
artifacts, symbols, out = map(Path, sys.argv[1:])
kit = Path(tempfile.mkdtemp())
target = "x86_64-scei-freebsd"
lib = kit / "sysroot" / "lib" / "rustlib" / target / "lib"
deps = kit / "deps"
lib.mkdir(parents=True)
deps.mkdir()

named = {}
for line in artifacts.read_text().splitlines():
    message = json.loads(line)
    if message.get("reason") != "compiler-artifact":
        continue
    source = message["target"]["src_path"]
    for name in map(Path, message["filenames"]):
        if name.suffix == ".rmeta" and f"/{target}/" in str(name):
            std = "/.std-src/" in source or "/library/" in source
            shutil.copy(name, lib if std else deps)
            if message["target"]["name"].replace("-", "_") in ("mod_api", "serde", "serde_json", "log"):
                named[message["target"]["name"].replace("-", "_")] = name.name
        elif name.suffix == ".so" and "proc-macro" in message["target"]["kind"]:
            shutil.copy(name, deps)

shutil.copy(ps4 / f"{target}.json", kit)
shutil.copy(ps4 / f"{target}.json", kit / "sysroot" / "lib" / "rustlib" / target / "target.json")

used, refused = set(), []
for mod in sorted((work / "registry-mods").iterdir()):
    cargo = tomllib.loads((mod / "Cargo.toml").read_text())
    name = cargo.get("lib", {}).get("name", cargo["package"]["name"].replace("-", "_"))
    externs = []
    for key in cargo.get("dependencies", {}):
        key = key.replace("-", "_")
        key = "mod_api" if key == "horizon_mod_api" else key
        externs += ["--extern", f"{key}={deps / named[key]}"] if key in named else []
    with tempfile.TemporaryDirectory() as scratch:
        run = subprocess.run(
            ["rustc", str(mod / "src" / "lib.rs"), "--crate-name", name, "--edition",
             cargo["package"].get("edition", "2024") if isinstance(cargo["package"].get("edition"), str) else "2024",
             "--crate-type", "rlib", "--target", str(kit / f"{target}.json"), "-Zunstable-options",
             "--sysroot", str(kit / "sysroot"), "-L", f"dependency={deps}", "--cap-lints", "allow",
             "-Cpanic=abort", "--emit=metadata", "--out-dir", scratch, *externs],
            env={**os.environ, "RUSTC_BOOTSTRAP": "1", "RUSTC_LOG": "rustc_metadata=info",
                 "CARGO_PKG_VERSION": "0.0.0", "CARGO_PKG_NAME": cargo["package"]["name"],
                 "CARGO_MANIFEST_DIR": str(mod)},
            capture_output=True, text=True,
        )
    if run.returncode:
        errors = [l for l in run.stderr.splitlines() if l.startswith("error")]
        refused.append(f"{mod.name}: {errors[0] if errors else run.stderr[-300:]}")
    used |= {l.split("reading metadata from: ")[1].split()[0]
             for l in run.stderr.splitlines() if "reading metadata from: " in l}
for folder in (deps, lib):
    for file in folder.iterdir():
        if str(file) not in used:
            file.unlink()

(kit / "deps.txt").write_text("".join(f"{n} {f}\n" for n, f in named.items() if (deps / f).exists()))
shutil.copy(work / "out" / "client.id", kit / "token")
shutil.copy(symbols, kit / "game.syms")
with out.open("wb") as packed:
    for file in sorted(p for p in kit.rglob("*") if p.is_file()):
        name = str(file.relative_to(kit)).encode()
        data = file.read_bytes()
        packed.write(struct.pack("<IQ", len(name), len(data)) + name + data)
print(f"payload.py: {out} ({out.stat().st_size} bytes), {len(list(deps.iterdir()))} + {len(list(lib.iterdir()))} libraries")
print(f"{len(refused)} mod(s) of the catalogue do not compile:", *refused, sep="\n  ")
shutil.rmtree(kit)
