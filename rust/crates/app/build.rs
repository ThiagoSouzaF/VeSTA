//! Põe o ícone e a versão do VeSTA no executável.

fn main() {
    let icon = "../../../assets/vesta.ico";
    println!("cargo:rerun-if-changed={icon}");
    winresource::WindowsResource::new()
        .set_icon_with_id(icon, "1")
        .set("ProductName", "VeSTA")
        .set("FileDescription", "VeSTA")
        .compile()
        .expect("o compilador de recursos do Windows vem com as ferramentas do Rust para MSVC");
}
