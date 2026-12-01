fn main() {
    // embute ícone e versão no .exe (GNU usa windres, MSVC usa rc.exe)
    println!("cargo:rerun-if-changed=icon.rc");
    println!("cargo:rerun-if-changed=icon.ico");
    let _ = embed_resource::compile("icon.rc", embed_resource::NONE);
}
