fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    // Only affects what this package links, i.e. its tests on the host,
    // and not the kernel, which places the section itself.
    println!("cargo::rustc-link-arg=-T{dir}/tests.ld");
    println!("cargo::rerun-if-changed=tests.ld");
}
