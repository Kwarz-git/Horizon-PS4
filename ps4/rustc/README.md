# Rust's compiler on the PS4 (experiment)

Goal: compile mods on the console, as the PC launcher does.

State: rustc 1.100.1 with Cranelift builds for the console and, in an emulator, compiles a
small `no_std` file into an object file. Not yet run on a console.

Not done: turning the object into a loadable mod, procedural macros, the standard library and
the game's libraries, memory use on a real mod.

Before packaging, `files/` needs `target.json` (../x86_64-scei-freebsd.json) and `core.rmeta`,
`compiler_builtins.rmeta` from `target/x86_64-scei-freebsd/release/build/`. The file names in
`src/main.rs` carry that build's hashes.

Package: `BIN=rustc-probe ICON=../horizon/sce_sys/icon0.png CARGO_PROFILE_RELEASE_STRIP=false
CARGO_ARGS="-Zbuild-std=std,panic_abort,panic_unwind" ../package.sh rustc HRZN00012 "Rustc Test"`
with the `CFG_*` variables of build.sh set.
