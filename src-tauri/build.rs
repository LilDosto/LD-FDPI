fn main() {
    // `LD_FDPI_NO_ADMIN=1` builds an asInvoker variant for automated tests on
    // machines where a UAC prompt cannot be accepted. Release builds get their
    // final single `requireAdministrator` manifest via `scripts/patch-manifest.mjs`.
    println!("cargo:rerun-if-env-changed=LD_FDPI_NO_ADMIN");
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=resources/ld-fdpi.rc");

    let no_admin = std::env::var_os("LD_FDPI_NO_ADMIN").is_some();
    println!(
        "cargo:rustc-env=LD_FDPI_MANIFEST_LEVEL={}",
        if no_admin {
            "asInvoker"
        } else {
            "requireAdministrator"
        }
    );

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let _ = embed_resource::compile("resources/ld-fdpi.rc", embed_resource::NONE);
    }
}
