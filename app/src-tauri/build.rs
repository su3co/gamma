use std::{fs, path::Path};

fn main() {
    // Stage only the distributed inputs. A source checkout can also hold
    // simulation runs, Python environments and downloaded pseudopotentials.
    let examples = Path::new("../../examples");
    let resources = Path::new("bundled-examples");
    println!("cargo:rerun-if-changed=../../examples/files.txt");
    if resources.exists() {
        fs::remove_dir_all(resources).expect("clear staged examples");
    }
    for file in include_str!("../../examples/files.txt").lines() {
        let source = examples.join(file);
        println!("cargo:rerun-if-changed={}", source.display());
        let dest = resources.join(file);
        fs::create_dir_all(dest.parent().unwrap()).expect("create resource directory");
        fs::copy(source, dest).expect("stage example input");
    }
    tauri_build::build()
}
