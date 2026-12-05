//! The Windows exe's resources (`resources/windows/duvet.rc`): the app's icon, which Explorer shows and GPUI gives its
//! windows (#348).
fn main() {
    println!("cargo:rerun-if-changed=resources/windows");
    #[cfg(target_os = "windows")]
    embed_resource::compile_for("resources/windows/duvet.rc", ["duvet-desktop"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
