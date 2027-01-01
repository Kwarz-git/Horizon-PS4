//! Makes the loadable file of each Rust mod the launcher installed: what `ps4/horizon/mods.py`
//! and the game's build do on a PC.
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const KIT: &str = "/data/horizon/modkit";
/// Where the game looks for mod files (loader.rs).
const OUT: &str = "/data/horizon/native-mods";
/// The launcher's folders of installed mods are named so, one per instance.
const INSTALLED: &str = "horizon-native-mods";

/// Makes every installed mod that has no file for this build of the game. `compile` runs the
/// compiler and says whether it succeeded. Returns how many mods have their file, and how many not.
pub fn make_all(compile: &mut dyn FnMut(&[String]) -> bool) -> (usize, usize) {
    let mut found = Vec::new();
    find(Path::new("/data/horizon"), 0, &mut found);
    found.sort();
    eprintln!("{} installed mod(s)", found.len());
    found.retain(|package| {
        let off = turned_off(package);
        if off {
            eprintln!("{}: turned off in the launcher", package.display());
        }
        !off
    });
    remove_others(&found);
    let total = found.len();
    let mut ready = 0;
    for package in found {
        let shown = package.display().to_string();
        let began = std::time::Instant::now();
        eprintln!("{shown}: making");
        // A fault of the compiler on one mod leaves the others.
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&package, compile))) {
            Ok(Ok(said)) => {
                ready += 1;
                eprintln!("{shown}: {said} ({:.1} s)", began.elapsed().as_secs_f32());
            }
            Ok(Err(why)) => eprintln!("{shown}: NOT MADE: {why}"),
            Err(_) => eprintln!("{shown}: NOT MADE: the compiler failed on it (see above)"),
        }
    }
    (ready, total - ready)
}

fn find(folder: &Path, depth: u32, found: &mut Vec<PathBuf>) {
    let installed = folder.file_name().is_some_and(|name| name == INSTALLED);
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if installed {
            if path.extension().is_some_and(|e| e == "hmod") {
                found.push(path);
            }
        // Not into the game's thousands of files, nor the compiler's own.
        } else if depth < 10
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !["assets", "libraries", "modkit", "saves", "logs"].iter().any(|skip| entry.file_name() == *skip)
        {
            find(&path, depth + 1, found);
        }
    }
}

/// Whether `horizon-mods.txt`, beside the folder of installed mods, says `mod.<id>:false`.
fn turned_off(package: &Path) -> bool {
    let (Some(list), Some(id)) = (package.parent().and_then(Path::parent), package.file_stem()) else {
        return false;
    };
    let key = format!("mod.{}", id.to_string_lossy());
    std::fs::read_to_string(list.join("horizon-mods.txt")).is_ok_and(|text| {
        text.lines().filter_map(|line| line.split_once(':')).any(|(k, v)| k.trim() == key && v.trim() == "false")
    })
}

/// The game loads every file of `OUT`: those of mods no longer installed (or turned off) go.
fn remove_others(wanted: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(OUT) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_some_and(|e| e == "hps4")
            && !wanted.iter().any(|package| package.file_stem() == path.file_stem())
        {
            match std::fs::remove_file(&path) {
                Ok(()) => eprintln!("{}: removed, the mod is no longer installed", path.display()),
                Err(why) => eprintln!("{}: not removed: {why}", path.display()),
            }
            let _ = std::fs::remove_file(path.with_extension("from"));
            let _ = std::fs::remove_dir_all(path.with_extension(""));
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn text(path: &Path) -> Result<String, String> {
    String::from_utf8(read(path)?).map_err(|_| format!("{}: not text", path.display()))
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let fail = |e| format!("{}: {e}", path.display());
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/"))).map_err(fail)?;
    std::fs::write(path, data).map_err(fail)
}

/// Copies a folder and all in it.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            copy(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// The sources of a package, unpacked into `to`; whether it also carries assets or data.
fn unpack(package: &[u8], to: &Path) -> Result<bool, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package)).map_err(|e| e.to_string())?;
    let mut content = false;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|e| e.to_string())?;
        // A name that stays inside the folder.
        let Some(name) = file.enclosed_name() else {
            return Err("a file of the package points outside it".into());
        };
        content |= name.starts_with("assets") || name.starts_with("data");
        if file.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data).map_err(|e| e.to_string())?;
        write(&to.join(name), &data)?;
    }
    Ok(content)
}

fn word<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
    table.get(key).and_then(toml::Value::as_str)
}

fn make(package: &Path, compile: &mut dyn FnMut(&[String]) -> bool) -> Result<String, String> {
    let kit = Path::new(KIT);
    // Each step is said: if the console ends the program, the log shows where.
    eprintln!("step: reading the package");
    let data = read(package)?;
    let token = text(&kit.join("token"))?;
    let token = token.trim();

    let source = kit.join("mod");
    let _ = std::fs::remove_dir_all(&source);
    eprintln!("step: unpacking {} bytes", data.len());
    let content = unpack(&data, &source)?;
    eprintln!("step: unpacked");
    let manifest = text(&source.join("horizon-mod.toml"))?;
    let parsed: toml::Table = manifest.parse().map_err(|e| format!("horizon-mod.toml: {e}"))?;
    let id = word(&parsed, "id").filter(|id| {
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    });
    let id = id.ok_or("horizon-mod.toml has no usable id")?.to_owned();
    let version = word(&parsed, "version").unwrap_or_default().to_owned();

    // A file made from this package for this build is kept.
    let out = Path::new(OUT).join(format!("{id}.hps4"));
    let note = Path::new(OUT).join(format!("{id}.from"));
    let from = format!("{token} {} {version}", data.len());
    if out.is_file() && std::fs::read_to_string(&note).ok().as_deref() == Some(&from) {
        return Ok("already made".into());
    }
    let _ = std::fs::remove_file(&out);
    // The folder the game reads the mod's textures and data from, made again with the file.
    let beside = Path::new(OUT).join(&id);
    let _ = std::fs::remove_dir_all(&beside);

    let native = parsed.get("native").and_then(toml::Value::as_table);
    if native.is_some_and(|n| ["mixin", "bridge", "state", "loop", "module"].iter().any(|k| n.contains_key(*k))) {
        return Err("it changes the game's own code, which the console cannot do yet".into());
    }
    eprintln!("step: reading its manifest");
    let cargo: toml::Table = text(&source.join("Cargo.toml"))?.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let section = |name: &str| cargo.get(name).and_then(toml::Value::as_table);
    let package_table = section("package").ok_or("Cargo.toml has no [package]")?;
    let package_name = word(package_table, "name").ok_or("Cargo.toml names no package")?;
    let name = section("lib").and_then(|l| word(l, "name")).map_or_else(|| package_name.replace('-', "_"), str::to_owned);
    let edition = word(package_table, "edition").unwrap_or("2024");

    let libraries: HashMap<String, String> = text(&kit.join("deps.txt"))?
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(n, f)| (n.to_owned(), f.to_owned()))
        .collect();
    let library = |name: &str| {
        libraries.get(name).map(|file| format!("{name}={KIT}/deps/{file}")).ok_or(format!("it needs the library `{name}`"))
    };
    let mut externs = Vec::new();
    for key in section("dependencies").into_iter().flat_map(|d| d.keys()) {
        let key = key.replace('-', "_");
        externs.push(library(if key == "horizon_mod_api" { "mod_api" } else { &key })?);
    }

    // What Cargo tells a crate about itself.
    for (variable, value) in [("CARGO_PKG_VERSION", version.as_str()), ("CARGO_PKG_NAME", package_name)] {
        // SAFETY: the compiler's threads of the mod before have ended.
        unsafe { std::env::set_var(variable, value) };
    }
    unsafe { std::env::set_var("CARGO_MANIFEST_DIR", &source) };

    let work = kit.join("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let work = work.display().to_string();
    let source = source.display().to_string();
    let command = |file: String, name: &str, edition: &str, emit: String, externs: &[String]| {
        let mut args: Vec<String> = [
            "rustc", &file, "--crate-name", name, "--edition", edition, "--crate-type", "rlib", "--target",
            &format!("{KIT}/x86_64-scei-freebsd.json"), "-Zunstable-options", "--sysroot", &format!("{KIT}/sysroot"),
            "-L", &format!("dependency={KIT}/deps"), "-Cpanic=abort", "-Copt-level=2", "-Crelocation-model=pic",
            "-Ccodegen-units=1", "--cap-lints", "allow", "--out-dir", &work, &format!("-Ztemps-dir={work}/temps"),
            &format!("--emit={emit}"),
        ]
        .map(str::to_owned)
        .to_vec();
        for e in externs {
            args.extend(["--extern".to_owned(), e.clone()]);
        }
        args
    };

    let object = format!("{work}/mod.o");
    let metadata = format!("{work}/lib{name}.rmeta");
    let first = command(format!("{source}/src/lib.rs"), &name, edition, format!("obj={object},metadata={metadata}"), &externs);
    eprintln!("step: compiling");
    if !compile(&first) {
        return Err("the compiler refused it (see above)".into());
    }

    // The function the game calls: a crate of its own.
    let entry = format!("horizon_ps4_mod_{}", id.replace('-', "_"));
    let side = match word(&parsed, "side").unwrap_or("client") {
        "both" => "Both",
        "server" => "Server",
        _ => "Client",
    };
    let (built, start, legacy) = if text(Path::new(&format!("{source}/src/lib.rs")))?.contains("pub const BUILT:") {
        (format!("{name}::BUILT"), format!("{name}::entry"), format!("{name}::settings::legacy_preferences"))
    } else {
        (
            format!("mod_api::__private::native::BuiltMod {{ id: {id:?}, version: {version:?}, side: mod_api::Side::{side} }}"),
            format!("|| mod_api::ModEntry::new({id:?}, {name}::hooks())"),
            "|_, _, _| {}".to_owned(),
        )
    };
    // A mod of the game is listed in the Mods screen, and on: the launcher's list is what turns it off.
    let mut listed = manifest.clone();
    for key in ["builtin", "default_enabled"] {
        let mut lines: Vec<String> = listed.lines().map(str::to_owned).collect();
        let line = format!("{key} = true");
        match lines.iter_mut().find(|l| l.split('=').next().is_some_and(|k| k.trim() == key)) {
            Some(found) => *found = line,
            None => lines.insert(0, line),
        }
        listed = lines.join("\n");
    }
    let shim = format!(
        r#####"pub struct BuiltinMod {{
    pub built: mod_api::__private::native::BuiltMod,
    pub manifest_toml: &'static str,
    pub entry: fn() -> mod_api::ModEntry,
    pub legacy_preferences: fn(&str, &mut dyn FnMut(&str, bool), &mut dyn FnMut(&str, String)),
}}

#[unsafe(no_mangle)]
pub fn {entry}() -> BuiltinMod {{
    BuiltinMod {{ built: {built}, manifest_toml: r####"{listed}"####, entry: {start}, legacy_preferences: {legacy} }}
}}
"#####
    );
    write(Path::new(&format!("{work}/shim.rs")), (shim + HELPERS).as_bytes())?;
    let shim_object = format!("{work}/shim.o");
    let second = command(
        format!("{work}/shim.rs"),
        &format!("shim_{}", id.replace('-', "_")),
        "2024",
        format!("obj={shim_object}"),
        &[library("mod_api")?, format!("{name}={metadata}")],
    );
    if !compile(&second) {
        return Err("the compiler refused its entry (see above)".into());
    }

    let game = text(&kit.join("game.syms"))?
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter_map(|(a, n)| Some((n.to_owned(), u64::from_str_radix(a, 16).ok()?)))
        .collect();
    let objects = [read(Path::new(&object))?, read(Path::new(&shim_object))?];
    let objects: Vec<&[u8]> = objects.iter().map(Vec::as_slice).collect();
    let file = hps4_link::link(&objects, &game, token, &entry)?;
    if content {
        let _ = std::fs::remove_dir_all(Path::new(&source).join("target"));
        copy(Path::new(&source), &beside)?;
    }
    write(&out, &file)?;
    write(&note, from.as_bytes())?;
    Ok("made".into())
}

/// What Cranelift calls and the game, built by LLVM, does not carry: defined beside each mod's entry.
/// (`trunc` is the linker's; a checked multiplication here would call itself.)
const HELPERS: &str = r#"
#[unsafe(no_mangle)]
pub extern "C" fn round(x: f64) -> f64 {
    let t = x.trunc();
    if (x - t).abs() >= 0.5 { t + 1f64.copysign(x) } else { t }
}

#[unsafe(no_mangle)]
pub extern "C" fn roundf(x: f32) -> f32 {
    let t = x.trunc();
    if (x - t).abs() >= 0.5 { t + 1f32.copysign(x) } else { t }
}

macro_rules! power {
    ($name:ident, $float:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(mut a: $float, b: i32) -> $float {
            let (mut left, mut result) = (b, 1.0);
            loop {
                if left & 1 != 0 {
                    result *= a;
                }
                left /= 2;
                if left == 0 {
                    break;
                }
                a *= a;
            }
            if b < 0 { 1.0 / result } else { result }
        }
    };
}
power!(__powisf2, f32);
power!(__powidf2, f64);

// Without dividing: the game has no 128-bit division either.
fn product(a: u128, b: u128) -> (u128, bool) {
    let wide = |x: u64, y: u64| (x as u128).wrapping_mul(y as u128);
    let (ah, al, bh, bl) = ((a >> 64) as u64, a as u64, (b >> 64) as u64, b as u64);
    let (one, two, low) = (wide(ah, bl), wide(al, bh), wide(al, bl));
    let high = (low >> 64).wrapping_add(one as u64 as u128).wrapping_add(two as u64 as u128);
    let lost = (ah != 0 && bh != 0) || (one >> 64) != 0 || (two >> 64) != 0 || (high >> 64) != 0;
    ((high << 64) | (low as u64 as u128), lost)
}

#[unsafe(no_mangle)]
pub extern "C" fn __rust_u128_mulo(a: u128, b: u128, overflow: &mut i32) -> u128 {
    let (value, lost) = product(a, b);
    *overflow = lost as i32;
    value
}

#[unsafe(no_mangle)]
pub extern "C" fn __rust_i128_mulo(a: i128, b: i128, overflow: &mut i32) -> i128 {
    let negative = (a < 0) != (b < 0);
    let (value, lost) = product(a.unsigned_abs(), b.unsigned_abs());
    *overflow = (lost || value > (i128::MAX as u128).wrapping_add(negative as u128)) as i32;
    a.wrapping_mul(b)
}
"#;
