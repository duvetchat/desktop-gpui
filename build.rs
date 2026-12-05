//! The Windows exe's resources (`resources/windows/duvet.rc`): the app's icon, which Explorer shows and GPUI gives its
//! windows (#348), and its version information, which names it Duvet (#350).
fn main() {
    println!("cargo:rerun-if-changed=resources/windows");
    #[cfg(target_os = "windows")]
    {
        let (major, minor, patch) = (env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"), env!("CARGO_PKG_VERSION_PATCH"));
        let version = [format!("VERSION={major},{minor},{patch},0"), format!("VERSION_TEXT=\"{}\"", env!("CARGO_PKG_VERSION"))];
        embed_resource::compile_for("resources/windows/duvet.rc", ["duvet-desktop"], version).manifest_required().unwrap();
    }
}
