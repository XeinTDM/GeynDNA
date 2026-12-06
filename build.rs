fn main() {
    println!("cargo:rerun-if-changed=resources/geyn.rc");
    println!("cargo:rerun-if-changed=resources/geyn.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // GPUI's Windows backend imports TaskDialogIndirect from Common Controls v6.
        embed_resource::compile_for_everything(
            "resources/geyn.rc",
            embed_resource::ParamsIncludeDirs(["resources"]),
        )
        .manifest_required()
        .expect("could not embed the Windows application manifest");
    }
}
