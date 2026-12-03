fn main() {
    #[cfg(feature = "esp-idf")]
    {
        cc::Build::new()
            .file("native/ble_nimble_shim.c")
            .warnings(false)
            .compile("dragontrace_ble_shim");
        println!("cargo:rerun-if-changed=native/ble_nimble_shim.c");
    }
}
