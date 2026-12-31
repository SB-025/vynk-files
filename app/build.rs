//! Puts the translations into the program, as a list of language and text, and its icon and version.
use std::fmt::Write;

fn main() {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("languages");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut out = String::from("pub static FILES: &[(&str, &str)] = &[\n");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        writeln!(out, "({:?}, include_str!({:?})),", f.file_stem().unwrap().to_str().unwrap(), f.to_str().unwrap()).unwrap();
    }
    out.push_str("];\n");
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("languages.rs"), out).unwrap();

    println!("cargo:rerun-if-changed=res/icon.ico");
    let mut r = winresource::WindowsResource::new();
    // the manifest comes with GPUI
    r.set_icon("res/icon.ico").set("ProductName", "VynK Files").set("FileDescription", "VynK Files");
    r.compile().unwrap();
}
