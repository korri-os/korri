// Build-side CLI. Metadata modes need no writable store or ambient Nix.
use korri_plugin_host::publisher;
use std::{env, path::Path, path::PathBuf, process::ExitCode};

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
    let (args, key, self_contained) = if matches!(
        args.first().map(String::as_str),
        Some("archive" | "repository")
    ) {
        archive_arguments(args)?
    } else {
        (args, None, false)
    };
    let (args, platform) = if matches!(
        args.first().map(String::as_str),
        Some("archive" | "repository")
    ) {
        platform_argument(args)?
    } else {
        (args, None)
    };
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["declaration", namespace, source_root, sources @ ..] => {
            // Build-side metadata from an explicit, closed source inventory.
            // This evaluates no native files and grants no installation authority.
            let sources = sources
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>();
            let snapshot = korri_plugin_host::script::source::SourceSnapshot::package_plugin(
                Path::new(source_root),
                "plugin.ts",
                &sources,
            )?;
            let declaration = korri_plugin_host::declaration::Declaration::evaluate_snapshot(
                namespace, &snapshot,
            )?;
            println!(
                "{}",
                serde_json::to_string(&declaration).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        ["archive", output, path] => {
            let nix = env::var("KORRI_PUBLISH_NIX").map_err(|_| "package must supply KORRI_PUBLISH_NIX")?;
            let platform = publisher::publication_platform(Path::new(&nix), Path::new(path), platform.as_deref())?;
            std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
            let result = publisher::publish_archive(&publisher::PublishArgs { nix: nix.into(), secret_key: key.clone(), self_contained, input_store_path: path.into(), release_version: "sideload".into(), platform, archive_url: String::new(), output_dir: output.into() })?;
            println!("{}", serde_json::json!({ "archive": result.archive_path, "sha256": result.archive_sha256, "platform": result.platform, "storePath": result.ca_store_path }));
            Ok(())
        }
        ["repository", "--release", release, "--base-url", base, output, paths @ ..] => {
            let nix = env::var("KORRI_PUBLISH_NIX").map_err(|_| "package must supply KORRI_PUBLISH_NIX")?;
            publisher::publish_repository(&publisher::RepositoryArgs { nix: Path::new(&nix), secret_key: key.as_deref(), release, base_url: base, output: Path::new(output), packages: &paths.iter().map(PathBuf::from).collect::<Vec<_>>(), platform: platform.as_deref(), self_contained })?;
            println!("{output}");
            Ok(())
        }
        // ADR 0107, plugin sources: the whole static source for FOLDER....
        ["repository", rest @ ..] if !rest.contains(&"--base-url") => {
            let options = source_arguments(rest).map_err(|error| {
                format!("{error}\nusage: korri-publish repository [--secret-key FILE] --namespace @NS --release LABEL [--system SYSTEM]... [--upstream-cache URL]... [--override-input NAME FLAKE]... OUTPUT_DIR FOLDER...")
            })?;
            let nix = env::var("KORRI_PUBLISH_NIX").map_err(|_| "package must supply KORRI_PUBLISH_NIX")?;
            let declaration = env::var_os("KORRI_PUBLISH_DECLARATION").map(PathBuf::from);
            let index = korri_plugin_host::source_publish::publish(&korri_plugin_host::source_publish::PublishArgs {
                nix: Path::new(&nix),
                declaration: declaration.as_deref(),
                secret_key: key.as_deref(),
                namespace: &options.namespace,
                release: &options.release,
                systems: &options.systems,
                upstream: &options.upstream,
                overrides: &options.overrides,
                output: Path::new(&options.output),
                folders: &options.folders,
            })?;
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
            let sources = sources.iter().map(|name| name.to_string()).collect::<Vec<_>>();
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
        _ => Err(concat!(
            "usage: korri-publish repository [--secret-key FILE] --namespace @NS --release LABEL [--system SYSTEM]... [--upstream-cache URL]... [--override-input NAME FLAKE]... OUTPUT_DIR FOLDER...\n",
            "       korri-publish repository [--secret-key FILE] --release LABEL --base-url URL [--platform SYSTEM] [--self-contained] OUTPUT_DIR STORE_PATH...\n",
            "       korri-publish archive [--secret-key FILE] [--platform SYSTEM] [--self-contained] OUTPUT_DIR STORE_PATH\n",
            "       korri-publish declaration NAMESPACE SOURCE_ROOT SOURCE...\n",
            "       korri-publish sources FOLDER\n",
            "       korri-publish dev-programs SOURCE_ROOT SOURCE..."
        )
        .into()),
    }
}

struct SourceArguments {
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
    while let Some(argument) = args.next() {
        match *argument {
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
                korri_plugin_host::catalog::validate_platform(system)?;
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

fn archive_arguments(args: Vec<String>) -> Result<(Vec<String>, Option<PathBuf>, bool), String> {
    let mut args = args.into_iter();
    let mut positional = Vec::new();
    let mut key = None;
    let mut self_contained = false;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--secret-key" => {
                if key.is_some() {
                    return Err("--secret-key may be supplied only once".into());
                }
                key = Some(PathBuf::from(
                    args.next().ok_or("--secret-key needs a file")?,
                ));
            }
            "--self-contained" => {
                if self_contained {
                    return Err("--self-contained may be supplied only once".into());
                }
                self_contained = true;
            }
            _ => positional.push(argument),
        }
    }
    Ok((positional, key, self_contained))
}

fn platform_argument(args: Vec<String>) -> Result<(Vec<String>, Option<String>), String> {
    let mut args = args.into_iter();
    let mut positional = Vec::new();
    let mut platform = None;
    while let Some(argument) = args.next() {
        if argument != "--platform" {
            positional.push(argument);
            continue;
        }
        if platform.is_some() {
            return Err("--platform may be supplied only once".into());
        }
        let value = args.next().ok_or("--platform needs a Nix system")?;
        korri_plugin_host::catalog::validate_platform(&value)?;
        platform = Some(value);
    }
    Ok((positional, platform))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_modes_accept_unsigned_and_self_contained_without_catalog_fields() {
        let args = |args: &[&str]| args.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            archive_arguments(args(&[
                "archive",
                "--self-contained",
                "--secret-key",
                "key",
                "out",
                "path"
            ]))
            .unwrap(),
            (
                args(&["archive", "out", "path"]),
                Some(PathBuf::from("key")),
                true
            )
        );
        assert_eq!(
            archive_arguments(args(&["archive", "out", "path"])).unwrap(),
            (args(&["archive", "out", "path"]), None, false)
        );
        for invalid in [
            vec!["archive", "--self-contained", "--self-contained"],
            vec!["archive", "--secret-key"],
            vec!["archive", "--secret-key", "one", "--secret-key", "two"],
        ] {
            assert!(archive_arguments(args(&invalid)).is_err());
        }
    }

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
    fn platform_argument_is_optional_validated_and_not_repeatable() {
        let input = |args: &[&str]| args.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            platform_argument(input(&[
                "archive",
                "--platform",
                "aarch64-linux",
                "output",
                "path"
            ]))
            .unwrap(),
            (
                input(&["archive", "output", "path"]),
                Some("aarch64-linux".into())
            )
        );
        for args in [
            vec!["--platform"],
            vec!["--platform", "invalid"],
            vec!["--platform", "x86_64-linux", "--platform", "aarch64-linux"],
        ] {
            assert!(platform_argument(input(&args)).is_err());
        }
    }
}
