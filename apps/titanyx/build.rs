//! Incrusta el icono de Titanyx (y los datos de producto) en el `.exe` de
//! Windows y enlaza SDL3 con carga diferida (la DLL va embebida en el
//! ejecutable: ver `src/sdl_runtime.rs`).
fn main() {
    let icon = "../../assets/brand/generated/titanyx.ico";
    println!("cargo::rerun-if-changed={icon}");
    println!("cargo::rerun-if-changed=../../vendor/SDL3/lib/x64/SDL3.dll");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Windows no busca SDL3.dll al arrancar, sino en la primera llamada a
        // SDL, cuando `sdl_runtime::prepare` ya la ha extraído.
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:SDL3.dll");
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(icon)
        .set("ProductName", "Titanyx")
        .set("FileDescription", "Titanyx")
        .set("CompanyName", "Auralix")
        .set("LegalCopyright", "Auralix · GPL-3.0-or-later");
    // Sin el SDK de Windows (rc.exe) se compila igual, solo que sin icono.
    if let Err(error) = resource.compile() {
        println!("cargo::warning=no se pudo incrustar el icono de Titanyx: {error}");
    }
}
