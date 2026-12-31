fn main() {
    // The console does not redirect descriptors 1 and 2: the program's writes pass by it.
    println!("cargo:rustc-link-arg=--wrap=write");
    println!("cargo:rustc-link-arg=--wrap=writev");
}
