# Mods that change the game's code (`[[native.mixin]]`): state of the work

Not working yet on the console. On a computer the launcher does not rebuild the game for them:
it copies the targeted functions, compiles the copies against the prebuilt game and installs
them through slots (`launcher/src/native_mods/patch.rs`, `horizon-mod-api-gen/src/patch.rs`).
The console can do the same.

## Done (by hand)

1. The game source, copied out of `horizon/work`, staged with
   `horizon-stage . build-data/points.json build-data/internals.json <commit>`
   (21915 functions get a replacement slot).
2. The PS4 game built from that copy with `build.sh`. It starts in the emulator.
   The copy needs `HORIZON_GAME_BUILD_ID=<commit>`, and `boot.c`, `files.h`, `exectest.h`,
   `sce_sys` and `mesa/` where its relative paths look for them.

The tool itself (horizon-mixins at `4b21053b491513f3991272cca1898e39889de06c`) no longer needs
`cargo`, `rustc` or `git` on the console: `rustc/mixins.patch`. On a computer, with no program to
run, `apply` gave the same 12 injections and 2 states on a patch-shaped copy of its `effects`
fixture. A mod whose bundle crate has its own dependencies would still need `cargo update`.

## Left

1. Make the staged build the normal one (`mods.py`, then stage, then build).
2. Run `horizon_mod_api_gen::patch::generate` and horizon-mixins (github.com/horizon-rust/horizon-mixins,
   pinned in `horizon-mod-package/src/mixins_tool.rs`) inside the compiler (`rustc/`), with
   `rustc/mixins.patch` applied.
3. Carry the game sources and `functions.json` the generator reads.
4. Compile the patch crates and install them from each mod's loadable file.
5. Test with the mods of `horizon/work/tools/ci/fn-replace-check/`.
