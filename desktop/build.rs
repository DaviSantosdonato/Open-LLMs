//! Poe o icone e o nome dentro do executavel do Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/open-llms.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/open-llms.ico")
            .set("ProductName", "Open-LLMs")
            .set("FileDescription", "Open-LLMs")
            .set("CompanyName", "Open World");
        // sem o SDK do Windows, compila do mesmo jeito, so que sem icone
        if let Err(e) = res.compile() {
            println!("cargo:warning=executavel sem icone: {e}");
        }
    }
}
