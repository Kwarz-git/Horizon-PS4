#!/usr/bin/env python3
"""Builds Rust mods into the PS4 game.

The console loads no libraries, so a mod is compiled into the executable, the way Horizon builds
its own. mods/mods.txt lists them, one folder per line: a path inside Horizon's sources, or a
folder of mods/. Each is on in the game.

Writes work/crates/horizon-ps4-mods, which the game calls before it starts.
"""
import json
import re
import shutil
import sys
import tomllib
from pathlib import Path

here = Path(__file__).resolve().parent
work = here / "work"
out = work / "crates" / "horizon-ps4-mods"


def fail(why):
    sys.exit(f"mods.py: {why}")


def mods():
    for line in (here / "mods" / "mods.txt").read_text().splitlines():
        line = line.split("#")[0].strip()
        if not line:
            continue
        own = here / "mods" / line
        folder = own if own.is_dir() else work / line
        if not (folder / "horizon-mod.toml").is_file():
            fail(f"{line}: no horizon-mod.toml")
        yield folder, own.is_dir()


shutil.rmtree(out, ignore_errors=True)
(out / "src").mkdir(parents=True)
dependencies, registrations = [], []
for folder, external in mods():
    text = (folder / "horizon-mod.toml").read_text()
    manifest = tomllib.loads(text)
    ident, version = manifest["id"], manifest["version"]
    if manifest.get("native", {}).keys() & {"mixin", "bridge", "state", "loop", "module"}:
        fail(f"{ident}: it rewrites the game's own code, which this build cannot do yet")
    if any((folder / name).is_dir() for name in ("assets", "data")):
        fail(f"{ident}: it carries assets or data, which this build cannot pack yet")
    cargo = tomllib.loads((folder / "Cargo.toml").read_text())
    package = cargo["package"]["name"]
    crate = cargo.get("lib", {}).get("name", package.replace("-", "_"))
    if external:
        # Its own copy inside the workspace, built against the game's mod API.
        copy = out / "mods" / ident
        shutil.copytree(folder, copy, ignore=shutil.ignore_patterns("target", "Cargo.lock"))
        manifest_file = (copy / "Cargo.toml").read_text()
        manifest_file, found = re.subn(
            r"(?m)^mod_api\s*=.*$",
            'mod_api = { package = "horizon-mod-api", path = "../../../horizon-mod-api" }',
            manifest_file,
        )
        if found != 1:
            fail(f"{ident}: its Cargo.toml needs one line starting with `mod_api =`")
        (copy / "Cargo.toml").write_text(manifest_file.split("\n[workspace]")[0] + "\n")
        path = f"mods/{ident}"
    else:
        path = "../../" + folder.relative_to(work).as_posix()
    dependencies.append(f'{package} = {{ path = "{path}" }}')

    # A mod of the game is listed in the Mods screen. It starts on: the console has nowhere to
    # turn one on from. `mod.<id>:false` in horizon-mods.txt turns it off.
    for key, value in (("builtin", True), ("default_enabled", True)):
        line = f"{key} = {str(value).lower()}"
        text, found = re.subn(rf"(?m)^{key}\s*=.*$", line, text)
        if not found:
            text = line + "\n" + text
    library = (folder / "src" / "lib.rs").read_text()
    if "pub const BUILT:" in library:
        built = f"{crate}::BUILT"
        entry = f"{crate}::entry"
        legacy = f"{crate}::settings::legacy_preferences"
    else:
        side = {"client": "Client", "both": "Both", "server": "Server"}[manifest.get("side", "client")]
        built = (
            "mod_api::__private::native::BuiltMod { "
            f"id: {json.dumps(ident)}, version: {json.dumps(version)}, side: mod_api::Side::{side} }}"
        )
        entry = f"|| mod_api::ModEntry::new({json.dumps(ident)}, {crate}::hooks())"
        legacy = "|_, _, _| {}"
    registrations.append(
        "    horizon_mod_host::register_builtin(horizon_mod_host::BuiltinMod {\n"
        f"        built: {built},\n"
        f"        manifest_toml: r####\"{text}\"####,\n"
        f"        entry: {entry},\n"
        f"        legacy_preferences: {legacy},\n"
        "    });\n"
    )

(out / "Cargo.toml").write_text(
    """# Written by ps4/horizon/mods.py.
[package]
name = "horizon-ps4-mods"
version = "0.0.0"
edition = "2024"
license = "LGPL-3.0-or-later"
publish = false

[dependencies]
horizon-mod-host = { path = "../horizon-mod-host", default-features = false }
mod_api = { package = "horizon-mod-api", path = "../horizon-mod-api" }
"""
    + "".join(f"{line}\n" for line in dependencies)
)
(out / "src" / "lib.rs").write_text(
    "//! Written by ps4/horizon/mods.py: the Rust mods built into the game.\n\n"
    "/// Registers them, before the game starts.\n"
    "pub fn register() {\n" + "".join(registrations) + "}\n"
)
print(f"mods.py: {len(registrations)} mod(s) built into the game")
