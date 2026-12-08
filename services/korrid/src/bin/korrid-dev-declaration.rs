//! DEV-ONLY: `korrid-dev-declaration SOURCE_ROOT SOURCE...`, the build-side
//! check `korri-plugin-dev` runs before it builds programs
//! (`dev_plugins::check_declaration`). Prints the plugin id. It never ships
//! to a device: korrid's package builds it apart (package.nix,
//! `devDeclaration`).
use std::path::PathBuf;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [source_root, sources @ ..] = arguments.as_slice() else {
        eprintln!("usage: korrid-dev-declaration SOURCE_ROOT SOURCE...");
        std::process::exit(2)
    };
    // A folder path as a person types it: a trailing `/` names the same folder.
    let source_root: PathBuf = PathBuf::from(source_root).components().collect();
    match korrid::dev_plugins::check_declaration(&source_root, sources) {
        Ok(id) => println!("{id}"),
        Err(error) => {
            // The line korrid logs on the device for the same failure.
            eprintln!("korrid dev plugins: left out: {error}");
            std::process::exit(1)
        }
    }
}
