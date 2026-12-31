# Rust's compiler on the PS4 (experiment)

Makes the file the game loads for each Rust mod installed by the launcher, on the console, as
the PC launcher builds mods. rustc 1.100.1 with Cranelift, packaged as its own application
("Rustc Test", `HRZN00012`).

What it does when started (`src/mods.rs`):

1. unpacks the libraries it carries into `/data/horizon/modkit`;
2. finds the `.hmod` files of every `horizon-native-mods` folder under `/data/horizon`;
3. writes `/data/horizon/native-mods/<id>.hps4` for those that have none for this build of the
   game, and removes the files of mods uninstalled or turned off;
4. logs what happened to `/data/horizon/modkit/log.txt`.

State: in the emulator, all 27 code-only mods of the catalogue for 26.4.1 are made and mapped
by the game. On a console, one mod (Jump Boat) has been compiled and loaded.

Not done: mods with `assets/` or `data/`, mods that change the game's code (mixins), and being
part of the launcher.

## Building

The libraries are those of one build of the game: a mod file only loads in that build.

    ./build.sh                       # the compiler (needs the game's sources, ../horizon/fetch.sh)
    ./payload.py ARTIFACTS SYMBOLS rustc-data.bin

`ARTIFACTS` is the game build's `cargo build --message-format=json` output and `SYMBOLS` the
game's `llvm-nm --defined-only --extern-only` listing; `../horizon/package.sh` must have run.
`payload.py` also compiles every mod of the catalogue to find the libraries they read.

`compiler.patch` is what the compiler's own sources need: the console loads no dynamic library,
so the mods' procedural macros (the mod API's and serde's) are part of it (`macros.py`).

## Packaging

With the `CFG_*` variables and `PS4_UNWIND=1` of `build.sh` set, from `ps4/`:

    EXTRA_FILE=/path/to/rustc-data.bin BIN=rustc-probe ICON=$PWD/horizon/sce_sys/icon0.png \
    CARGO_PROFILE_RELEASE_STRIP=false CARGO_ARGS="-Zbuild-std=std,panic_abort,panic_unwind,proc_macro" \
    ./package.sh rustc HRZN00012 "Rustc Test"
