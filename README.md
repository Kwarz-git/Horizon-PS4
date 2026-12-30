# Horizon-PS4

A native PS4 (homebrew) port of [Horizon](https://github.com/horizon-rust/horizon), a rewrite of
Minecraft: Java Edition in Rust. **Work in progress: there is no playable game yet.**

Running it needs a PS4 that can install homebrew packages (GoldHEN). Horizon ships no Minecraft
files: you need your own copy of Minecraft: Java Edition. Not affiliated with Mojang or Microsoft.

## Status

| Step | State |
|---|---|
| Rust `std` on PS4, packaged as a `.pkg` | Every check passes on a PS4 Slim |
| Vulkan driver (Mesa RADV) | Links into a program; not yet run on a console |
| Vulkan triangle from Rust | Built; waiting for a console run |
| `wgpu` presenting to the television | To do |
| Horizon's client: menu, controller, sound, world | To do |

See [ps4/README.md](ps4/README.md) to build.
