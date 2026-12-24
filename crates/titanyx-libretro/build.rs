fn main() {
    println!("cargo::rerun-if-changed=src/log_shim.c");
    cc::Build::new()
        .file("src/log_shim.c")
        .warnings(true)
        .compile("titanyx_log_shim");
}
