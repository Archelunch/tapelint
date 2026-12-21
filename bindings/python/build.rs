fn main() {
    #[cfg(feature = "node")]
    {
        napi_build::setup();
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
            println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/tapelint.node");
        }
    }
    #[cfg(feature = "python")]
    pyo3_build_config::add_extension_module_link_args();
}
