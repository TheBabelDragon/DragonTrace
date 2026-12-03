fn main() {
    #[cfg(feature = "esp-idf")]
    {
        embuild::espidf::sysenv::output();
        cc::Build::new()
            .file("native/nimble_host.c")
            .compile("dragontrace_nimble_host");
        println!("cargo:rerun-if-changed=native/nimble_host.c");
    }
}
