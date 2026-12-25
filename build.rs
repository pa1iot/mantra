//! Gives mantra.exe its icon.
fn main() {
    println!("cargo:rerun-if-changed=assets/mantra.ico");
    winresource::WindowsResource::new().set_icon("assets/mantra.ico").compile().expect("the Windows SDK's rc.exe");
}
