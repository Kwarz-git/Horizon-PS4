//! `hps4-link SYMBOLS TOKEN ENTRY OUT OBJECT...`, to try the converter on a PC.
//! SYMBOLS: one `address name` a line, the address in hexadecimal.

use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [symbols, token, entry, out, objects @ ..] = &args[..] else {
        eprintln!("usage: hps4-link SYMBOLS TOKEN ENTRY OUT OBJECT...");
        std::process::exit(2);
    };
    let game: HashMap<String, u64> = std::fs::read_to_string(symbols)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(a, n)| (n.to_owned(), u64::from_str_radix(a, 16).unwrap()))
        .collect();
    let data: Vec<Vec<u8>> = objects.iter().map(|o| std::fs::read(o).unwrap()).collect();
    let data: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
    match hps4_link::link(&data, &game, token.trim(), entry) {
        Ok(file) => {
            println!("{out}: {} bytes", file.len());
            std::fs::write(out, file).unwrap();
        }
        Err(why) => {
            eprintln!("hps4-link: {why}");
            std::process::exit(1);
        }
    }
}
