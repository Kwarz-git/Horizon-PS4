//! Links the object files a mod compiles to into a `.hps4` file for one build of the game, on
//! the console, where there is no linker: what `modpack.py` does with `ld.lld` on a PC.
//!
//! The objects are x86-64 position-independent ELF. The game may be anywhere from the mod, so
//! its functions are reached through a jump and its data through a table of addresses, both
//! written by the loader's relocations.

use std::collections::HashMap;

const PAGE: u64 = 0x4000;
const ALLOC: u64 = 2;
const WRITE: u64 = 1;
const EXEC: u64 = 4;
const TLS: u64 = 0x400;
const NOBITS: u32 = 8;

type Result<T> = std::result::Result<T, String>;

fn u16_at(d: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(d.get(at..at + 2).ok_or("a cut file")?.try_into().unwrap()))
}
fn u32_at(d: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(d.get(at..at + 4).ok_or("a cut file")?.try_into().unwrap()))
}
fn u64_at(d: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(d.get(at..at + 8).ok_or("a cut file")?.try_into().unwrap()))
}

struct Section {
    kind: u32,
    flags: u64,
    offset: usize,
    size: u64,
    link: usize,
    info: usize,
    align: u64,
}

struct Symbol {
    name: String,
    binding: u8,
    section: u16,
    value: u64,
    size: u64,
}

struct Object<'a> {
    data: &'a [u8],
    sections: Vec<Section>,
    symbols: Vec<Symbol>,
    /// Where each section of the file went in the image, and in which segment.
    placed: Vec<Option<(usize, u64)>>,
}

fn read(data: &[u8]) -> Result<Object<'_>> {
    if data.get(..6) != Some(b"\x7fELF\x02\x01") || u16_at(data, 16)? != 1 {
        return Err("not an x86-64 object file".into());
    }
    let headers = u64_at(data, 40)? as usize;
    let mut count = u16_at(data, 60)? as usize;
    if count == 0 && headers != 0 {
        count = u64_at(data, headers + 32)? as usize;
    }
    let mut sections = Vec::new();
    for i in 0..count {
        let h = headers + i * 64;
        sections.push(Section {
            kind: u32_at(data, h + 4)?,
            flags: u64_at(data, h + 8)?,
            offset: u64_at(data, h + 24)? as usize,
            size: u64_at(data, h + 32)?,
            link: u32_at(data, h + 40)? as usize,
            info: u32_at(data, h + 44)? as usize,
            align: u64_at(data, h + 48)?.max(1),
        });
    }
    let mut symbols = Vec::new();
    if let Some(table) = sections.iter().find(|s| s.kind == 2) {
        if sections.iter().any(|s| s.kind == 18) {
            return Err("too many sections".into());
        }
        let strings = sections.get(table.link).ok_or("no names")?.offset;
        for at in (table.offset..table.offset + table.size as usize).step_by(24) {
            let start = strings + u32_at(data, at)? as usize;
            let rest = data.get(start..).ok_or("a cut file")?;
            let end = rest.iter().position(|&b| b == 0).ok_or("a cut name")?;
            symbols.push(Symbol {
                name: String::from_utf8_lossy(&rest[..end]).into_owned(),
                binding: *data.get(at + 4).ok_or("a cut file")? >> 4,
                section: u16_at(data, at + 6)?,
                value: u64_at(data, at + 8)?,
                size: u64_at(data, at + 16)?,
            });
        }
    }
    let placed = vec![None; sections.len()];
    Ok(Object { data, sections, symbols, placed })
}

/// Where a name leads: into the mod, into the game, or nowhere (a weak one left empty).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Image(usize, u64),
    Game(u64),
    Nothing,
}

/// Code, constants, then what is written.
struct Segment {
    protection: u64,
    data: Vec<u8>,
    /// Bytes of zeroes after `data`.
    zeroes: u64,
}

/// A word the loader writes: (segment, place in it, what it holds).
type Fixup = (usize, u64, Target);

const FMODF: &[u8] = &[0x48, 0x83, 0xEC, 0x08, 0xF3, 0x0F, 0x11, 0x0C, 0x24, 0xD9, 0x04, 0x24, 0xF3, 0x0F, 0x11, 0x04, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0xF8, 0xDF, 0xE0, 0x66, 0xA9, 0x00, 0x04, 0x75, 0xF6, 0xD9, 0x1C, 0x24, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xDD, 0xD8, 0x48, 0x83, 0xC4, 0x08, 0xC3];
const FMOD: &[u8] = &[0x48, 0x83, 0xEC, 0x08, 0xF2, 0x0F, 0x11, 0x0C, 0x24, 0xDD, 0x04, 0x24, 0xF2, 0x0F, 0x11, 0x04, 0x24, 0xDD, 0x04, 0x24, 0xD9, 0xF8, 0xDF, 0xE0, 0x66, 0xA9, 0x00, 0x04, 0x75, 0xF6, 0xDD, 0x1C, 0x24, 0xF2, 0x0F, 0x10, 0x04, 0x24, 0xDD, 0xD8, 0x48, 0x83, 0xC4, 0x08, 0xC3];

/// Roundings the console's compiler calls where a PC's writes the instruction: the console's
/// processor has it (SSE4.1), so the function is the instruction and a return.
fn rounding(name: &str) -> Option<Vec<u8>> {
    // The remainders have no instruction of their own: the x87's, repeated until it is whole.
    match name {
        "fmodf" => return Some(FMODF.to_vec()),
        "fmod" => return Some(FMOD.to_vec()),
        _ => {}
    }
    let (size, mode) = match name {
        "floor" => (0x0B, 9),
        "floorf" => (0x0A, 9),
        "ceil" => (0x0B, 10),
        "ceilf" => (0x0A, 10),
        "trunc" => (0x0B, 11),
        "truncf" => (0x0A, 11),
        "rint" | "roundeven" => (0x0B, 8),
        "rintf" | "roundevenf" => (0x0A, 8),
        _ => return None,
    };
    Some(vec![0x66, 0x0F, 0x3A, size, 0xC0, mode, 0xC3])
}

/// `game`: the address of each of the game's symbols, `horizon_ps4_anchor` among them.
/// `entry`: the function the loader calls. Returns the file's bytes.
pub fn link(objects: &[&[u8]], game: &HashMap<String, u64>, token: &str, entry: &str) -> Result<Vec<u8>> {
    let anchor = *game.get("horizon_ps4_anchor").ok_or("the game has no anchor")?;
    if token.len() != 32 {
        return Err("the game's mark is not 32 characters".into());
    }
    let mut objects = objects.iter().map(|d| read(d)).collect::<Result<Vec<_>>>()?;
    // The console's protection bits: 1 read, 2 write, 4 execute. It forbids reading what is only
    // executable, which an emulator does not.
    let mut segments = [5, 1, 3].map(|protection| Segment { protection, data: Vec::new(), zeroes: 0 });
    const CODE: usize = 0;
    const TABLE: usize = 2;

    // Lay the sections out. Unwinding tables are left out: a mod's panic ends the game.
    for bss in [false, true] {
        for object in &mut objects {
            for (i, s) in object.sections.iter().enumerate() {
                if s.flags & ALLOC == 0 || (s.kind == NOBITS) != bss || s.kind == 7 || s.kind == 0x7000_0001 {
                    continue;
                }
                if s.flags & TLS != 0 {
                    return Err("the mod uses thread-local storage".into());
                }
                if s.kind == 14 || s.kind == 15 || s.align > PAGE {
                    return Err("the mod runs code before it is loaded".into());
                }
                let which = if s.flags & EXEC != 0 { CODE } else if s.flags & WRITE != 0 { 2 } else { 1 };
                let segment = &mut segments[which];
                let end = segment.data.len() as u64 + segment.zeroes;
                let at = end.next_multiple_of(s.align);
                if bss {
                    segment.zeroes += at - end + s.size;
                } else {
                    segment.data.resize(at as usize, if which == CODE { 0xCC } else { 0 });
                    let bytes = object.data.get(s.offset..s.offset + s.size as usize).ok_or("a cut file")?;
                    segment.data.extend_from_slice(bytes);
                }
                object.placed[i] = Some((which, at));
            }
        }
    }

    // What every object names for the others: a strong definition wins over a weak one.
    let mut defined: HashMap<String, (Target, bool)> = HashMap::new();
    let mut common: Vec<(String, u64, u64)> = Vec::new();
    for object in &objects {
        for s in &object.symbols {
            if s.binding == 0 || s.name.is_empty() || s.section == 0 {
                continue;
            }
            if s.section == 0xFFF2 {
                common.push((s.name.clone(), s.size, s.value.max(1)));
                continue;
            }
            let Some(&Some((segment, at))) = object.placed.get(s.section as usize) else { continue };
            let weak = s.binding != 1;
            if defined.get(&s.name).is_none_or(|&(_, other_weak)| other_weak && !weak) {
                defined.insert(s.name.clone(), (Target::Image(segment, at + s.value), weak));
            }
        }
    }
    for (name, size, align) in common {
        if !defined.contains_key(&name) {
            let segment = &mut segments[TABLE];
            let end = segment.data.len() as u64 + segment.zeroes;
            let at = end.next_multiple_of(align);
            segment.zeroes += at - end + size;
            defined.insert(name, (Target::Image(TABLE, at), false));
        }
    }

    for object in &objects {
        for s in &object.symbols {
            if s.section == 0 && !defined.contains_key(&s.name) && !game.contains_key(&s.name) {
                if let Some(code) = rounding(&s.name) {
                    let into = &mut segments[CODE].data;
                    into.resize(into.len().next_multiple_of(16), 0xCC);
                    defined.insert(s.name.clone(), (Target::Image(CODE, into.len() as u64), false));
                    into.extend_from_slice(&code);
                }
            }
        }
    }

    // Each relocation: where, its kind, its name's target and addend.
    let mut relocations: Vec<(usize, u64, u32, Target, i64)> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for object in &objects {
        for s in &object.sections {
            if s.kind == 9 {
                return Err("relocations without addends".into());
            }
            if s.kind != 4 {
                continue;
            }
            let Some(&Some((segment, base))) = object.placed.get(s.info) else { continue };
            for at in (s.offset..s.offset + s.size as usize).step_by(24) {
                let place = base + u64_at(object.data, at)?;
                let info = u64_at(object.data, at + 8)?;
                let addend = u64_at(object.data, at + 16)? as i64;
                let (kind, index) = (info as u32, (info >> 32) as usize);
                let symbol = object.symbols.get(index).ok_or("a relocation names nothing")?;
                let own = match object.placed.get(symbol.section as usize) {
                    Some(&Some((s, a))) => Some(Target::Image(s, a + symbol.value)),
                    _ => None,
                };
                // A local name is its object's; a shared one is whichever definition won.
                let target = if symbol.binding == 0 {
                    own.ok_or("a relocation to a section left out")?
                } else if let Some(&(t, _)) = defined.get(&symbol.name) {
                    t
                } else if let Some(&a) = game
                    .get(&symbol.name)
                    .or_else(|| game.get(&format!("horizon_ps4_import_{}", symbol.name)))
                {
                    Target::Game(a)
                } else {
                    if symbol.binding != 2 {
                        missing.push(symbol.name.clone());
                    }
                    Target::Nothing
                };
                relocations.push((segment, place, kind, target, addend));
            }
        }
    }
    if let Some(first) = missing.first() {
        return Err(format!("the game lacks {} of what the mod uses: {first} {}", missing.len(), missing.join(" ")));
    }

    // The table of addresses and the jumps to the game, one per name.
    let mut fixups: Vec<Fixup> = Vec::new();
    let mut table: HashMap<Target, u64> = HashMap::new();
    let mut jumps: HashMap<Target, u64> = HashMap::new();
    // The table is part of the data: it follows the initialised bytes, so the zeroes move
    // behind it. Their places were counted from the data's end: write them out as bytes.
    let data_end = segments[TABLE].data.len() + segments[TABLE].zeroes as usize;
    segments[TABLE].data.resize(data_end.next_multiple_of(8), 0);
    segments[TABLE].zeroes = 0;
    let mut slot = |segments: &mut [Segment; 3], fixups: &mut Vec<Fixup>, target: Target| {
        *table.entry(target).or_insert_with(|| {
            let at = segments[TABLE].data.len() as u64;
            segments[TABLE].data.extend_from_slice(&[0; 8]);
            if target != Target::Nothing {
                fixups.push((TABLE, at, target));
            }
            at
        })
    };
    // A jump through the table: `jmp *slot(%rip)`. Its distance is written once laid out.
    let mut thunks: Vec<(u64, u64)> = Vec::new();
    // Patches that wait for the segments' places: (segment, place, target, addend, size, relative).
    let mut patches = Vec::new();
    for (segment, place, kind, target, addend) in relocations {
        match kind {
            0 => {}
            // 64-bit address
            1 => match target {
                Target::Nothing => {}
                Target::Image(s, a) => fixups.push((segment, place, Target::Image(s, a.wrapping_add_signed(addend)))),
                Target::Game(a) => fixups.push((segment, place, Target::Game(a.wrapping_add_signed(addend)))),
            },
            // 32 and 64 bits from here
            2 | 4 | 24 => {
                let target = match target {
                    Target::Image(..) => target,
                    _ if kind == 24 => return Err("a distance to the game".into()),
                    _ => {
                        let jump = *jumps.entry(target).or_insert_with(|| {
                            let entry = slot(&mut segments, &mut fixups, target);
                            let code = &mut segments[CODE].data;
                            code.resize(code.len().next_multiple_of(8), 0xCC);
                            let at = code.len() as u64;
                            code.extend_from_slice(&[0xFF, 0x25, 0, 0, 0, 0, 0xCC, 0xCC]);
                            thunks.push((at, entry));
                            at
                        });
                        Target::Image(CODE, jump)
                    }
                };
                patches.push((segment, place, target, addend, if kind == 24 { 8 } else { 4 }));
            }
            // Through the table
            9 | 41 | 42 => {
                let entry = slot(&mut segments, &mut fixups, target);
                patches.push((segment, place, Target::Image(TABLE, entry), addend, 4));
            }
            other => return Err(format!("a relocation of type {other}, which is not done")),
        }
    }

    let mut bases = [0u64; 3];
    let mut end = 0u64;
    for (i, s) in segments.iter().enumerate() {
        bases[i] = end;
        end += (s.data.len() as u64 + s.zeroes).next_multiple_of(PAGE);
    }
    let mut patch = |segments: &mut [Segment; 3], segment: usize, place: u64, to: u64, addend: i64, size: usize| {
        let value = (to as i64).wrapping_add(addend).wrapping_sub((bases[segment] + place) as i64);
        if size == 4 && i32::try_from(value).is_err() {
            return Err(String::from("the mod is too large"));
        }
        let bytes = segments[segment]
            .data
            .get_mut(place as usize..place as usize + size)
            .ok_or("a relocation out of its section")?;
        bytes.copy_from_slice(&value.to_le_bytes()[..size]);
        Ok(())
    };
    for (segment, place, target, addend, size) in patches {
        let Target::Image(s, a) = target else { return Err("a distance to nowhere".into()) };
        patch(&mut segments, segment, place, bases[s] + a, addend, size)?;
    }
    for (at, entry) in thunks {
        patch(&mut segments, CODE, at + 2, bases[TABLE] + entry, -4, 4)?;
    }
    let Some(&(Target::Image(s, a), _)) = defined.get(entry) else {
        return Err("the mod has no entry function".into());
    };

    let used: Vec<usize> = (0..3).filter(|&i| !segments[i].data.is_empty() || segments[i].zeroes > 0).collect();
    let mut out = b"HPS4MOD1".to_vec();
    out.extend_from_slice(token.as_bytes());
    for value in [anchor, end, bases[s] + a, used.len() as u64] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for i in used {
        let s = &segments[i];
        for value in [bases[i], s.data.len() as u64, s.data.len() as u64 + s.zeroes, s.protection] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&s.data);
    }
    out.extend_from_slice(&(fixups.len() as u64).to_le_bytes());
    for (segment, place, target) in fixups {
        let (in_game, value) = match target {
            Target::Image(s, a) => (0u64, bases[s] + a),
            Target::Game(a) => (1, a),
            Target::Nothing => continue,
        };
        for value in [bases[segment] + place, in_game, value] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    Ok(out)
}
