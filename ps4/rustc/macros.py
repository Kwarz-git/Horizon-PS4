#!/usr/bin/env python3
"""Turns the mod API's procedural macro crate into a plain library, to be part of the compiler.

The console loads no dynamic library: the macros are compiled into the compiler instead, with
the list the Rust compiler would have generated. Usage: macros.py <macro crate> <out folder>
"""
import re
import shutil
import sys
import tomllib
from pathlib import Path

source, out = Path(sys.argv[1]), Path(sys.argv[2])
shutil.rmtree(out, ignore_errors=True)
shutil.copytree(source / "src", out / "src")
lib = out / "src" / "lib.rs"
decls = []  # in source order: the crate's metadata names the macros in that order


def take(match):
    kind, name = match["kind"], match["name"]
    arity = 2 if kind == "_attribute" else 1
    decls.append(f"    Client::expand{arity}({name}),\n")
    return match["keep"]


text, found = re.subn(
    r"(?m)^#\[proc_macro(?P<kind>_attribute|_derive|)(?:\(.*\))?\]\n(?P<keep>(?:(?:#\[.*\]|///.*)\n)*pub fn (?P<name>\w+))",
    take,
    lib.read_text(),
)
if not found or re.search(r"(?m)^#\[proc_macro", text):
    sys.exit("macros.py: a macro declared in a way this script does not read")
lib.write_text(
    "#![feature(proc_macro_internals)]\n"
    + text
    + ("" if "\nextern crate proc_macro;" in text else "\nextern crate proc_macro;")
    + "\nuse proc_macro::bridge::client::Client;\npub static DECLS: &[Client] = &[\n"
    + "".join(decls)
    + "];\n"
)
package = tomllib.loads((source / "Cargo.toml").read_text())["package"]
if package["name"] == "serde_derive":
    # The version is read by the macros (`serde::__private<patch>`): the game's serde must match.
    manifest = (
        f'[package]\nname = "horizon_serde_derive"\nversion = "{package["version"]}"\nedition = "2021"\n\n'
        '[dependencies]\nproc-macro2 = "1"\nquote = "1"\n'
        'syn = { version = "3", features = ["clone-impls", "derive", "parsing", "printing", "proc-macro"] }\n'
    )
else:
    manifest = (
        '[package]\nname = "horizon_mod_api_macros"\nversion = "0.1.0"\nedition = "2024"\n\n'
        '[dependencies]\nproc-macro2 = "1"\nquote = "1"\nsyn = { version = "2", features = ["full", "visit", "visit-mut"] }\n'
    )
(out / "Cargo.toml").write_text(manifest)
print(f"macros.py: {found} macros")
