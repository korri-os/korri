// Build-side CLI (ADR 0107, plugin sources). Needs no device and no ambient Nix.
use std::{env, path::Path, path::PathBuf, process::ExitCode};

const USAGE: &str = concat!(
    "usage: korri-publish repository [--secret-key FILE] --namespace @NS --release LABEL [--system SYSTEM]... [--upstream-cache URL]... [--override-input NAME FLAKE]... OUTPUT_DIR FOLDER...\n",
    "       korri-publish sources FOLDER\n",
    "       korri-publish dev-programs SOURCE_ROOT SOURCE..."
);

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("korri-publish: {}", error.escape_default());
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        // The whole static source for FOLDER....
        ["repository", rest @ ..] => {
            let options = source_arguments(rest).map_err(|error| format!("{error}\n{USAGE}"))?;
            let nix = env::var("KORRI_PUBLISH_NIX")
                .map_err(|_| "package must supply KORRI_PUBLISH_NIX")?;
            let declaration = env::var_os("KORRI_PUBLISH_DECLARATION").map(PathBuf::from);
            let index = korri_plugin_host::source_publish::publish(
                &korri_plugin_host::source_publish::PublishArgs {
                    nix: Path::new(&nix),
                    declaration: declaration.as_deref(),
                    secret_key: options.secret_key.as_deref(),
                    namespace: &options.namespace,
                    release: &options.release,
                    systems: &options.systems,
                    upstream: &options.upstream,
                    overrides: &options.overrides,
                    output: Path::new(&options.output),
                    folders: &options.folders,
                },
            )?;
            for record in &index.records {
                println!("{} {}", record.plugin_id, record.release_version);
            }
            Ok(())
        }
        // ADR 0107: the files a plugin folder ships, one per line, as
        // `repository` archives them: plugin.ts and what it imports.
        ["sources", folder] => {
            for name in korri_plugin_host::source_publish::inventory(&folder_path(folder))? {
                println!("{name}");
            }
            Ok(())
        }
        ["dev-programs", source_root, sources @ ..] => {
            // Plugin folders (korrid dev_plugins, `nix run .#korri-plugin-dev`): the
            // raw `name` and `programs` exports (ADR 0107), which installed
            // plugin admission refuses. korrid checks their shape on the device.
            // `kinds` lists each program's kinds in declared order: a device
            // uses the first one it can run, and this crate's serde_json sorts
            // the keys of `programs`.
            let sources = sources
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>();
            let snapshot = korri_plugin_host::script::source::SourceSnapshot::package_plugin(
                &folder_path(source_root),
                "plugin.ts",
                &sources,
            )?;
            let json = korri_plugin_host::script::eval_plugin_snapshot(&snapshot)?;
            let mut declaration: serde_json::Value =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            let programs = declaration
                .get_mut("programs")
                .map(serde_json::Value::take)
                .unwrap_or_else(|| serde_json::json!({}));
            let kinds: serde_json::Value = serde_json::from_str(
                &korri_plugin_host::script::eval_dev_program_kinds(&snapshot)?,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::json!({ "name": declaration["name"], "programs": programs, "kinds": kinds })
            );
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

struct SourceArguments {
    secret_key: Option<PathBuf>,
    namespace: String,
    release: String,
    systems: Vec<String>,
    upstream: Vec<String>,
    overrides: Vec<(String, String)>,
    output: String,
    folders: Vec<PathBuf>,
}

/// `--namespace @NS --release LABEL [--system SYSTEM]... OUTPUT_DIR FOLDER...`;
/// without `--system`, both of Korri's systems.
fn source_arguments(args: &[&str]) -> Result<SourceArguments, String> {
    let mut args = args.iter();
    let (mut namespace, mut release, mut systems, mut upstream, mut positional) =
        (None, None, Vec::new(), Vec::new(), Vec::new());
    let mut overrides = Vec::new();
    let mut secret_key = None;
    while let Some(argument) = args.next() {
        match *argument {
            "--secret-key" => {
                if secret_key.is_some() {
                    return Err("--secret-key may be supplied only once".into());
                }
                secret_key = Some(PathBuf::from(
                    args.next().ok_or("--secret-key needs a file")?,
                ));
            }
            "--namespace" => {
                namespace = Some(
                    args.next()
                        .ok_or("--namespace needs a namespace")?
                        .to_string(),
                )
            }
            "--release" => {
                release = Some(args.next().ok_or("--release needs a label")?.to_string())
            }
            "--system" => {
                let system = args.next().ok_or("--system needs a Nix system")?;
                if !matches!(*system, "x86_64-linux" | "aarch64-linux") {
                    return Err(format!(
                        "--system must be x86_64-linux or aarch64-linux, not {system}"
                    ));
                }
                systems.push(system.to_string());
            }
            "--upstream-cache" => upstream.push(
                args.next()
                    .ok_or("--upstream-cache needs a URL")?
                    .to_string(),
            ),
            "--override-input" => {
                let name = args.next().ok_or("--override-input needs an input name")?;
                let reference = args
                    .next()
                    .ok_or("--override-input needs a flake reference")?;
                overrides.push((name.to_string(), reference.to_string()));
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if systems.is_empty() {
        systems = vec!["x86_64-linux".into(), "aarch64-linux".into()];
    }
    let mut positional = positional.into_iter();
    let output = positional.next().ok_or("repository needs OUTPUT_DIR")?;
    let folders: Vec<PathBuf> = positional.map(|folder| folder_path(&folder)).collect();
    if folders.is_empty() {
        return Err("repository needs at least one FOLDER".into());
    }
    Ok(SourceArguments {
        secret_key,
        namespace: namespace.ok_or("repository needs --namespace @NS")?,
        release: release.ok_or("repository needs --release LABEL")?,
        systems,
        upstream,
        overrides,
        output,
        folders,
    })
}

/// A folder path as a person types it: a trailing `/` names the same folder.
fn folder_path(path: &str) -> PathBuf {
    Path::new(path).components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_programs_accepts_a_folder_with_a_trailing_slash() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("plugin.ts"),
            "export const name = 'game'\nexport const programs = { play: { nix: { flake: 'x' } } }",
        )
        .unwrap();
        assert_eq!(folder_path("/a/b/"), PathBuf::from("/a/b"));
        assert_eq!(folder_path("/"), PathBuf::from("/"));
        let root = format!("{}/", folder.path().display());
        run(vec!["dev-programs".into(), root, "plugin.ts".into()]).expect("trailing slash");
    }

    #[test]
    fn repository_arguments_need_namespace_release_output_and_folders() {
        let options = source_arguments(&[
            "--secret-key",
            "key",
            "--namespace",
            "@a",
            "--release",
            "r1",
            "out",
            "f/",
        ])
        .unwrap();
        assert_eq!(options.secret_key, Some(PathBuf::from("key")));
        assert_eq!(options.systems, ["x86_64-linux", "aarch64-linux"]);
        assert_eq!(options.folders, [PathBuf::from("f")]);
        for bad in [
            vec!["--namespace", "@a", "out", "f"],
            vec!["--release", "r1", "out", "f"],
            vec!["--namespace", "@a", "--release", "r1", "out"],
            vec![
                "--system",
                "riscv64-linux",
                "--namespace",
                "@a",
                "--release",
                "r",
                "o",
                "f",
            ],
        ] {
            assert!(source_arguments(&bad).is_err(), "{bad:?}");
        }
    }
}
