fn main() {
    // The Xtensa target links with GCC, whose start files define `_start` and
    // expect `main`. The probe supplies its own entry point.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("xtensa") {
        println!("cargo:rustc-link-arg=-nostartfiles");
    }
}
