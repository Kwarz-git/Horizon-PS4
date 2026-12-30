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

errors, memory, threads, time, hashing and files pass. The console refuses `lstat` (operation not
permitted), worked around in the shim. `std`'s `TcpListener::bind` fails with invalid argument while
the kernel's `bind` and `listen` succeed: the `fcntl` and `SO_REUSEADDR` calls `std` adds are now
optional; not yet run again.
`sceRandomGetRandomNumber` must not be called without loading libSceRandom: it killed the first run.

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
| `x86_64-scei-ps4.json` | The Rust target: AMD Jaguar, FreeBSD ABI, no native TLS |
| `std-patches/` | The changes to `std`: the console's kernel is an old FreeBSD (9) |
| `shim/freebsd_shim.c` | Symbols `std` expects, and OpenOrbis libc functions that cannot work |
| `shim/heap.c` | The heap: dlmalloc over direct memory |
| `build.sh`, `package.sh` | Cross-compiling and packaging |

Known gaps: host name resolution (OpenOrbis' `getaddrinfo` uses Linux layouts); the heap is one
fixed block of at most 2 GiB, to be sized again once the GPU driver is in.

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

It only compiles so far: nothing links against it yet, and it has never run.
