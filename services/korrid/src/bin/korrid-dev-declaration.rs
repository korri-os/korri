//! `korrid-dev-declaration [--namespace NS] SOURCE_ROOT SOURCE...`, the build-side
//! check `korri-plugin-dev` runs before it builds programs
//! (`dev_plugins::check_declaration`). Prints the plugin id. It never ships
//! to a device: korrid's package builds it apart (package.nix,
//! `devDeclaration`).
use std::path::PathBuf;

fn main() {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    // The product route (`korri-plugin-dev --install NS`) checks under the
    // namespace the plugin loads in; the dev route under `@dev`.
    let namespace = match arguments.first().map(String::as_str) {
        Some("--namespace") if arguments.len() > 1 => {
            let namespace = arguments[1].clone();
            arguments.drain(..2);
            namespace
        }
        _ => korrid::dev_plugins::NAMESPACE.to_owned(),
    };
    let [source_root, sources @ ..] = arguments.as_slice() else {
        eprintln!("usage: korrid-dev-declaration [--namespace NS] SOURCE_ROOT SOURCE...");
        std::process::exit(2)
    };
    // A folder path as a person types it: a trailing `/` names the same folder.
    let source_root: PathBuf = PathBuf::from(source_root).components().collect();
    match korrid::dev_plugins::check_declaration(&source_root, sources, &namespace) {
        Ok(id) => println!("{id}"),
        Err(error) => {
            // The line korrid logs on the device for the same failure.
            eprintln!("korrid plugins: left out: {error}");
            std::process::exit(1)
        }
    }
}
