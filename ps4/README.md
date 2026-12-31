# Rust `std` on PS4

Horizon needs Rust's standard library, which has no PS4 target. This builds it as a FreeBSD target,
against [OpenOrbis](https://github.com/OpenOrbis/OpenOrbis-PS4-Toolchain).

## Build

Linux, with `clang-18`, `lld-18`, `llvm-18` and `rustup`:

```bash
rustup toolchain install 1.100.1 --component rust-src
export OPENORBIS=/path/to/OpenOrbis/PS4Toolchain   # release v0.5.2
./package.sh std-probe HRZN00001 "Horizon std probe"
```

The package lands in `std-probe/out/`. OpenOrbis' `PkgTool.Core` needs OpenSSL 1.1: on a recent
distribution, put a copy of it in `LD_LIBRARY_PATH`.

## Test on a console

1. Install the `.pkg` and start it. The screen stays black; notifications name each check and
   give the total.
2. After about ten seconds, fetch `/data/horizon_std_probe.txt` over FTP.
3. Close the application.

Each check writes `run`, then `ok` or `FAIL`. A `run` with nothing after it is where it crashed.

## Results on a console (PS4 Slim)

Every check passes. What the console refused on the way, and is now worked around: `lstat`
(operation not permitted), `fcntl(F_SETFD)` (invalid argument), and `sceRandomGetRandomNumber`
without libSceRandom loaded (kills the application). Non-blocking sockets and host name resolution
are not tested.

## Results in the emulator (shadPS4 0.22.0)

| Check | Result |
|---|---|
| errors, memory (512 MiB), threads, time, files, hashing, network (TCP on loopback) | pass |

shadPS4 refuses to bind ports 40000 and above (and several ranges below), with error 13.

Limits of the emulator run: `poll`, `getsockname` and
`cpuset_getaffinity` are stubs there, so nothing is proven about them.

## What is in here

| Path | Contents |
|---|---|
| `x86_64-scei-freebsd.json` | The Rust target: AMD Jaguar, FreeBSD ABI, no native TLS |
| `std-patches/` | The changes to `std`: the console's kernel is an old FreeBSD (9) |
| `shim/freebsd_shim.c` | Symbols `std` expects, and OpenOrbis libc functions that cannot work |
| `shim/heap.c` | The heap: dlmalloc over direct memory |
| `build.sh`, `package.sh` | Cross-compiling and packaging |

Known gaps: host name resolution (OpenOrbis' `getaddrinfo` uses Linux layouts); the heap is one
fixed block of at most 2 GiB, to be sized again once the GPU driver is in.

## Horizon's client

```bash
./horizon/fetch.sh
OPENORBIS=... MESA_BUILD=... ./horizon/package.sh    # horizon/work/out/*.pkg
```

The package holds no Minecraft files. Copy the prepared folder of your own copy, made by Horizon on
a computer (`.local/horizon-client/26.4.1`, holding `horizon-resources.json`), by FTP to the same
path under `/data/horizon`. The program writes its output and any crash to
`/data/horizon_client.txt`; GoldHEN's klog server (port 3232) shows what the kernel says.

**On a PS4 Slim** a single player world can be created and played with the controller, with sound,
and is still there, with the changes made to it, after a restart.

| | State |
|---|---|
| Shader packs | **Do not enable one**: the first tried hung the GPU (error CE-36329-3), and the console needed many restarts. To undo a saved choice, delete `horizon-graphics.txt` |
| Mods | Built to run on Wasmtime's interpreter; not tried |
| Multiplayer, Microsoft account | Not tried; there is no sign-in on the console |
| Launcher | Not ported: it is a desktop application |
| Controller vibration | None |

One freeze on "Loading terrain" left no trace and has not happened again.

## wgpu

```bash
./horizon/fetch.sh
OPENORBIS=... MESA_BUILD=$PWD/mesa/work/build ./package.sh wgpu-probe HRZN00006 "Horizon wgpu probe"
```

`horizon/fetch.sh` gets Horizon at a fixed commit and applies `horizon/patches/`: on the PS4, its
`wgpu-hal` takes Vulkan from the linked driver (through ps4-kit's presenter, which adds the surface
and the swapchain on VideoOut) instead of loading a library. The program turns a textured cube and
writes `/data/horizon_wgpu_probe.txt`. In shadPS4 it stops at adapter enumeration, as the driver
does there. **It works on a PS4 Slim**: the textured cube turns at 59.9 frames a second with none missed
after the first five seconds (55.4 over the first 300 frames, which include the start), the GPU
busy 0.6 ms a frame.

## Credits

`third_party/dlmalloc` is Doug Lea's allocator (MIT-0). The FreeBSD-versus-musl pitfalls were
documented by [ps4-kit](https://github.com/iHaiDeeZ/ps4-kit) (MIT), and the link and package
recipe follows OpenOrbis' samples.

## Vulkan driver

`mesa/build-mesa.sh` builds RADV for the console as static libraries, from Mesa 26.0.8 and
[ps4-kit](https://github.com/iHaiDeeZ/ps4-kit)'s PS4 patches:

```bash
OPENORBIS=/path/to/OpenOrbis/PS4Toolchain ./mesa/build-mesa.sh
```

## First triangle

```bash
OPENORBIS=... MESA_BUILD=$PWD/mesa/work/build ./package.sh gpu-probe HRZN00002 "Horizon GPU probe"
```

The program shows a plain dark blue screen (VideoOut alone), then draws a triangle with Vulkan and
shows it. It writes `/data/horizon_gpu_probe.txt`; the driver writes
`/data/horizon_gpu/radv-ps4.log`. In shadPS4 the screen and the Vulkan instance work, then the driver
cannot resolve libSceGnmDriver's functions, an emulator limit. **It works on a PS4 Slim**: the triangle is on screen, and the driver reports
`AMD Liverpool (PS4) (RADV BONAIRE)`.

The link needed a few things beyond the driver archives (see `build.sh` and the shim): OpenOrbis'
linker script leaves `.data.*` sections apart and the console then sees zeros, and the kernel's
`pthread_once` overflows the headers' 4-byte type. ps4-kit's program authority ID and
authentication info must not be used here: with them `sceVideoOutOpen` crashed the console, with
or without the driver linked. `--no-default-features` builds the screen test alone.

## Releases and updates

Raising the number in `ps4/VERSION` and pushing makes GitHub build the package from scratch and
publish it as release `vN` (`.github/workflows/release.yml`). On a console, a launcher built that
way looks for a newer release when it starts, downloads it to `/data/pkg` and says so; install it
with GoldHEN's Package Installer.

## Rust mods

The console loads no libraries, so Rust mods are built into the game: see `horizon/mods/mods.txt`.
