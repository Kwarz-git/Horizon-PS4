//! Runs the parts of `std` the game depends on and records each result in
//! `/data/horizon_std_probe.txt`, one line at a time so a crash shows where. A notification
//! on screen says when it starts and what failed.
#![no_main]

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const REPORT: &str = "/data/horizon_std_probe.txt";

fn report(line: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(REPORT) {
        let _ = writeln!(file, "{line}");
        let _ = file.sync_all();
    }
}

/// Shows a system notification: the one way to say something without drawing.
fn notify(text: &str) {
    // OrbisNotificationRequest: eleven integers, a flag, then the message at byte 45.
    const SIZE: usize = 0xC30;
    const MESSAGE: std::ops::Range<usize> = 45..45 + 1023;
    #[link(name = "kernel")]
    unsafe extern "C" {
        fn sceKernelSendNotificationRequest(device: i32, request: *const u8, size: usize, blocking: i32) -> i32;
    }
    let mut request = [0u8; SIZE];
    request[16..20].copy_from_slice(&(-1i32).to_ne_bytes()); // targetId: whoever is there
    let length = text.len().min(MESSAGE.len());
    request[MESSAGE.start..MESSAGE.start + length].copy_from_slice(&text.as_bytes()[..length]);
    // SAFETY: the request is a whole, zero-terminated structure that outlives the call.
    unsafe { sceKernelSendNotificationRequest(0, request.as_ptr(), SIZE, 0) };
}

fn check(name: &str, test: fn() -> Result<String, String>) -> bool {
    report(&format!("run  {name}"));
    match test() {
        Ok(detail) => {
            report(&format!("ok   {name}: {detail}"));
            true
        }
        Err(error) => {
            report(&format!("FAIL {name}: {error}"));
            notify(&format!("Horizon : {name} a echoue : {error}"));
            false
        }
    }
}

fn threads() -> Result<String, String> {
    let total = Arc::new(Mutex::new(0u64));
    let (send, receive) = mpsc::channel();
    let workers: Vec<_> = (0..6u64)
        .map(|n| {
            let (total, send) = (total.clone(), send.clone());
            std::thread::spawn(move || {
                *total.lock().unwrap() += n;
                send.send(n).unwrap();
            })
        })
        .collect();
    drop(send);
    for worker in workers {
        worker.join().map_err(|_| "join")?;
    }
    let received = receive.iter().count();
    let total = *total.lock().unwrap();
    let cpus = std::thread::available_parallelism().map_err(|e| e.to_string())?;
    (received == 6 && total == 15)
        .then(|| format!("6 threads, {cpus} cpus"))
        .ok_or(format!("received {received}, total {total}"))
}

fn time() -> Result<String, String> {
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let slept = start.elapsed().as_millis();
    (45..500)
        .contains(&slept)
        .then(|| format!("slept {slept} ms"))
        .ok_or(format!("slept {slept} ms"))
}

/// Every operation on its own line: a console may refuse some and not others.
fn files() -> Result<String, String> {
    let dir = "/data/horizon_probe_dir";
    let (a, b) = (format!("{dir}/a"), format!("{dir}/b"));
    // What an earlier run may have left.
    let _ = fs::remove_file(&a);
    let _ = fs::remove_file(&b);
    let _ = fs::remove_dir(dir);

    let mut failed = Vec::new();
    let mut step = |name: &str, result: std::io::Result<String>| match result {
        Ok(detail) => report(&format!("     files/{name}: ok {detail}")),
        Err(error) => {
            report(&format!("     files/{name}: {error}"));
            failed.push(format!("{name} ({error})"));
        }
    };
    let done = |()| String::new();
    step("mkdir", fs::create_dir(dir).map(done));
    step("write", fs::write(&a, b"horizon").map(done));
    step("stat", fs::metadata(&a).map(|m| format!("length {}", m.len())));
    step("read", fs::read(&a).map(|bytes| format!("{} bytes", bytes.len())));
    step("rename", fs::rename(&a, &b).map(done));
    step("list", fs::read_dir(dir).and_then(|entries| {
        entries
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()
            .map(|names| format!("{names:?}"))
    }));
    // Whichever name the file has now.
    let left = if fs::metadata(&b).is_ok() { &b } else { &a };
    step("remove_file", fs::remove_file(left).map(done));
    step("remove_dir", fs::remove_dir(dir).map(done));
    step("symlink_metadata", fs::create_dir(dir)
        .and_then(|()| fs::symlink_metadata(dir))
        .and_then(|m| fs::remove_dir(dir).map(|()| format!("is_dir {}", m.is_dir()))));
    step("remove_dir_all", fs::create_dir(dir)
        .and_then(|()| fs::write(&a, b"x"))
        .and_then(|()| fs::remove_dir_all(dir))
        .map(done));

    if failed.is_empty() {
        Ok("every operation".to_owned())
    } else {
        Err(failed.join(", "))
    }
}

fn hashing() -> Result<String, String> {
    let map: HashMap<u32, u32> = (0..10_000).map(|n| (n, n * 2)).collect();
    (map[&777] == 1554).then(|| "10000 entries".to_owned()).ok_or("lookup".to_owned())
}

fn errors() -> Result<String, String> {
    let Err(error) = fs::read("/data/horizon_probe_missing") else {
        return Err("reading a missing file succeeded".to_owned());
    };
    (error.kind() == std::io::ErrorKind::NotFound)
        .then(|| error.to_string())
        .ok_or_else(|| format!("{:?}: {error}", error.kind()))
}

fn memory() -> Result<String, String> {
    let blocks: Vec<Vec<u8>> = (0..512).map(|n| vec![n as u8; 1 << 20]).collect();
    blocks
        .iter()
        .enumerate()
        .all(|(n, block)| block[block.len() - 1] == n as u8)
        .then(|| "512 MiB".to_owned())
        .ok_or("contents".to_owned())
}

/// The kernel's own answers, without `std` or the shim in between: what explains a failure above.
fn kernel() -> Result<String, String> {
    unsafe extern "C" {
        fn lstat(path: *const u8, out: *mut u8) -> i32;
        fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
        fn bind(fd: i32, address: *const u8, length: u32) -> i32;
        fn listen(fd: i32, backlog: i32) -> i32;
        fn close(fd: i32) -> i32;
        fn fcntl(fd: i32, command: i32, ...) -> i32;
        fn setsockopt(fd: i32, level: i32, name: i32, value: *const i32, length: u32) -> i32;
    }
    let outcome = |result: i32| match result {
        0 => "ok".to_owned(),
        _ => std::io::Error::last_os_error().to_string(),
    };
    let mut status = [0u8; 256];
    // SAFETY: the path ends in a zero and the buffer is larger than the kernel's stat structure.
    let linked = outcome(unsafe { lstat(c"/data".as_ptr().cast(), status.as_mut_ptr()) });
    report(&format!("     kernel/lstat: {linked}"));
    // sockaddr_in: length, AF_INET, port, 127.0.0.1, padding.
    for (length_byte, port) in [(0u8, 27322u16), (16, 27323)] {
        let [high, low] = port.to_be_bytes();
        let address = [length_byte, 2, high, low, 127, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        // SAFETY: a whole sockaddr_in that outlives the calls, on a socket closed here.
        let (bound, listening) = unsafe {
            let fd = socket(2, 1, 0);
            let bound = outcome(bind(fd, address.as_ptr(), 16));
            let listening = outcome(listen(fd, 128));
            close(fd);
            (bound, listening)
        };
        report(&format!("     kernel/bind with length {length_byte}: {bound}, listen: {listening}"));
    }
    // What `std` may do to a socket besides bind and listen.
    // SAFETY: a socket closed here, and an option value that outlives the call.
    let (flags, reuse) = unsafe {
        let fd = socket(2, 1, 0);
        let flags = outcome(fcntl(fd, 2 /* F_SETFD */, 1 /* FD_CLOEXEC */));
        let reuse = outcome(setsockopt(fd, 0xffff /* SOL_SOCKET */, 4 /* SO_REUSEADDR */, &1, 4));
        close(fd);
        (flags, reuse)
    };
    report(&format!("     kernel/fcntl F_SETFD: {flags}"));
    report(&format!("     kernel/setsockopt SO_REUSEADDR: {reuse}"));
    Ok("answers above".to_owned())
}

fn network() -> Result<String, String> {
    let at = |step: &'static str| move |e: std::io::Error| format!("{step}: {e}");
    // A fixed port: shadPS4 does not implement getsockname.
    let address = "127.0.0.1:27321";
    let listener = TcpListener::bind(address).map_err(at("bind"))?;
    let client = std::thread::spawn(move || {
        TcpStream::connect(address)
            .map_err(at("connect"))?
            .write_all(b"ping")
            .map_err(at("write"))
    });
    let mut stream = listener.accept().map_err(at("accept"))?.0;
    client.join().map_err(|_| "join")??;
    let mut text = [0; 4];
    stream.read_exact(&mut text).map_err(at("read"))?;
    (&text == b"ping")
        .then(|| format!("loopback on {address}"))
        .ok_or_else(|| format!("received {text:?}"))
}

#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let _ = fs::remove_file(REPORT);
    notify("Horizon : test en cours...");
    report("Horizon PS4 std probe");
    let tests: [(&str, fn() -> Result<String, String>); 8] = [
        ("errors", errors),
        ("memory", memory),
        ("threads", threads),
        ("time", time),
        ("files", files),
        ("hashing", hashing),
        ("kernel", kernel),
        ("network", network),
    ];
    let mut passed = 0;
    for (name, test) in tests {
        // Said before running, so that a crash shows which test it was.
        notify(&format!("Horizon : test {name}"));
        std::thread::sleep(Duration::from_secs(1));
        passed += usize::from(check(name, test));
    }
    let written = fs::metadata(REPORT).is_ok();
    notify(&format!(
        "Horizon : {passed}/{} tests OK{}",
        tests.len(),
        if written { "" } else { " (rapport non ecrit)" }
    ));
    report("done");
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
