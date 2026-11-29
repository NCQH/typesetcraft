fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    match craft_i18n_build::Catalogs::new("typesetcraft").app_dir("i18n").write("craft_i18n.rs") {
        Ok(_) => {}
        Err(error) => println!("cargo::error={error}"),
    }
}
