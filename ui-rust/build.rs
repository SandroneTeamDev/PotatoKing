use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=../ui-libraries/material");
    let libraries = HashMap::from([(
        "material".to_string(),
        PathBuf::from("../ui-libraries/material/material.slint"),
    )]);
    let config = slint_build::CompilerConfiguration::new().with_library_paths(libraries);
    slint_build::compile_with_config("ui/main.slint", config).expect("compile the slint interface");
}
