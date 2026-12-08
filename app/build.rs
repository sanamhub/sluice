//! Compiles the `.slint` markup into Rust before the crate compiles, so a mistake in the markup is a
//! compile error with its file and line. On Windows it also links the icon and the manifest.

fn main() {
    // Element ids and accessible metadata in debug builds only: the window tests find elements by
    // their accessible labels, and a release keeps its generated code smaller.
    let debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("the window's markup compiles");

    #[cfg(windows)]
    {
        use embed_manifest::manifest::SupportedOS::{Windows8, Windows10};
        use embed_manifest::{embed_manifest, new_manifest};
        embed_manifest(new_manifest("Sluice").supported_os(Windows8..=Windows10))
            .expect("the manifest embeds");
        let mut resources = winres::WindowsResource::new();
        resources.set_icon("icons/icon.ico");
        resources.compile().expect("the icon embeds");
    }
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-env-changed=PROFILE");
}
