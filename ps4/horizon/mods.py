#!/usr/bin/env python3
"""Builds Rust mods into the PS4 game.

The console loads no libraries, so a mod is compiled into the executable, the way Horizon builds
its own. mods/mods.txt lists them, one folder per line: a path inside Horizon's sources, or a
folder of mods/. Each is on in the game.

mods/loadable.txt lists, the same way, mods left out of the game and loaded from a file when it
starts (modpack.py makes the file). The game still compiles them, unregistered, so that it keeps
the functions they call.

Writes work/crates/horizon-ps4-mods, which the game calls before it starts.
"""
import hashlib
import io
import json
import re
import shutil
import sys
import tomllib
import urllib.request
import zipfile
from pathlib import Path

here = Path(__file__).resolve().parent
work = here / "work"
out = work / "crates" / "horizon-ps4-mods"


def fail(why):
    sys.exit(f"mods.py: {why}")


def mods(listed):
    for line in (here / "mods" / listed).read_text().splitlines():
        line = line.split("#")[0].strip()
        if not line:
            continue
        own = here / "mods" / line
        folder = own if own.is_dir() else work / line
        if not (folder / "horizon-mod.toml").is_file():
            fail(f"{line}: no horizon-mod.toml")
        yield folder, own.is_dir()


def catalogue():
    """The mods of mods/registry.txt, downloaded once into work/registry-mods."""
    for line in (here / "mods" / "registry.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        ident, url, digest = line.split("\t")
        if not re.fullmatch(r"[a-z0-9_]+", ident) or not url.startswith("https://"):
            fail(f"{ident}: not a mod of the list")
        folder = work / "registry-mods" / ident
        mark = folder / ".sha256"
        if not (mark.is_file() and mark.read_text() == digest):
            data = urllib.request.urlopen(url, timeout=60).read()
            if hashlib.sha256(data).hexdigest() != digest:
                fail(f"{ident}: the download is not the file the list names")
            shutil.rmtree(folder, ignore_errors=True)
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                archive.extractall(folder)  # ZipFile keeps every name inside the folder
            mark.write_text(digest)
        yield folder, True


shutil.rmtree(out, ignore_errors=True)
(out / "src").mkdir(parents=True)
dependencies, registrations, kept = [], [], []
listed = [(*m, False) for m in mods("mods.txt")] + [(*m, True) for m in [*mods("loadable.txt"), *catalogue()]]
for folder, external, loadable in listed:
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
        # Its tests' dependencies name the SDK where the launcher puts it: left out.
        manifest_file = re.sub(r"(?ms)^\[dev-dependencies\].*?(?=^\[|\Z)", "", manifest_file)
        manifest_file, found = re.subn(
            r"(?m)^(mod_api|horizon-mod-api)\s*=.*$",
            # Under its own name the crate keeps its library's: a `package =` would rename it.
            lambda m: ('mod_api = { package = "horizon-mod-api", ' if m[1] == "mod_api" else "horizon-mod-api = { ")
            + 'path = "../../../horizon-mod-api" }',
            manifest_file,
        )
        # The console makes no dynamic library: a mod is linked into its file by modpack.py.
        manifest_file = re.sub(r"(?m)^crate-type\s*=.*\n", "", manifest_file)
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
    value = (
        "horizon_mod_host::BuiltinMod {\n"
        f"        built: {built},\n"
        f"        manifest_toml: r####\"{text}\"####,\n"
        f"        entry: {entry},\n"
        f"        legacy_preferences: {legacy},\n"
        "    }"
    )
    if not loadable:
        registrations.append(f"    horizon_mod_host::register_builtin({value});\n")
        continue
    # A crate of its own with one named function: what modpack.py links with the mod.
    shim = out.parent / f"horizon-ps4-mod-{ident.replace('_', '-')}"
    shutil.rmtree(shim, ignore_errors=True)
    (shim / "src").mkdir(parents=True)
    (shim / "Cargo.toml").write_text(
        "# Written by ps4/horizon/mods.py.\n"
        f'[package]\nname = "{shim.name}"\nversion = "0.0.0"\nedition = "2024"\n'
        'license = "LGPL-3.0-or-later"\npublish = false\n\n[dependencies]\n'
        'horizon-mod-host = { path = "../horizon-mod-host", default-features = false }\n'
        'mod_api = { package = "horizon-mod-api", path = "../horizon-mod-api" }\n'
        + dependencies.pop().replace('path = "mods/', 'path = "../horizon-ps4-mods/mods/') + "\n"
    )
    (shim / "src" / "lib.rs").write_text(
        "//! Written by ps4/horizon/mods.py.\n\n"
        "#[unsafe(no_mangle)]\n"
        f"pub fn horizon_ps4_mod_{ident}() -> horizon_mod_host::BuiltinMod {{\n    {value}\n}}\n"
    )
    dependencies.append(f'{shim.name} = {{ path = "../{shim.name}" }}')
    kept.append(f"{shim.name.replace('-', '_')}::horizon_ps4_mod_{ident}")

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
    '#[cfg(target_vendor = "scei")]\nmod loader;\n\n'
    "/// Registers them, and those loaded from files, before the game starts.\n"
    "pub fn register() {\n" + "".join(registrations)
    + "".join(f"    std::hint::black_box({k} as fn() -> _);\n" for k in kept)
    + '    #[cfg(target_vendor = "scei")]\n    loader::load_all();\n}\n'
)
shutil.copy(here / "loader.rs", out / "src" / "loader.rs")
print(f"mods.py: {len(registrations)} mod(s) built into the game, {len(kept)} loadable")
