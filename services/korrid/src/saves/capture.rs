//! The files of one save location, as capture stores them. The layer
//! (`layer.rs`) also carries its deletions.
use super::{
    record::invalid,
    store::{io, is_stage_name, publish, NativeSaveStore},
    types::{SaveFile, SaveLocation},
    SaveError,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

/// Every file of `location`, each stored as an object, sorted by path.
pub(super) fn files(
    store: &NativeSaveStore,
    location: &SaveLocation,
) -> Result<Vec<SaveFile>, SaveError> {
    let root = Path::new(&location.path);
    // A persisted declaration is trusted, but its ancestors may have changed.
    for ancestor in root.ancestors() {
        if let Ok(m) = fs::symlink_metadata(ancestor) {
            if m.file_type().is_symlink() {
                return Err(invalid("symlink in save ancestors"));
            }
        }
    }
    let mut files = Vec::new();
    let mut deletions = super::layer::Deletions::default();
    let layer = (location.key == super::layer::KEY).then_some(&mut deletions);
    walk(store, root, root, &mut files, layer)?;
    if !deletions.is_empty() {
        let bytes = deletions.to_bytes();
        let hash = format!("sha256:{}", hex::encode(Sha256::digest(&bytes)));
        publish(
            &store.object_path(&hash, true)?,
            &mut &bytes[..],
            Some(&hash),
        )?;
        let (path, bytes) = (super::layer::MANIFEST.into(), bytes.len() as u64);
        files.push(SaveFile {
            path,
            sha256: hash,
            bytes,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn walk(
    store: &NativeSaveStore,
    root: &Path,
    path: &Path,
    files: &mut Vec<SaveFile>,
    mut deletions: Option<&mut super::layer::Deletions>,
) -> Result<(), SaveError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && path == root => return Ok(()),
        Err(e) => return Err(io(e)),
    };
    if metadata.file_type().is_symlink() {
        return Err(invalid("symlink in save location"));
    }
    if metadata.is_dir() {
        if let Some(deletions) = deletions.as_deref_mut() {
            deletions.folder(root, path)?;
        }
        for entry in fs::read_dir(path).map_err(io)? {
            let entry = entry.map_err(io)?;
            // An overlapping location can contain another location's
            // abandoned old tree. It is never snapshot content.
            if entry.file_name().to_str().is_some_and(is_stage_name) {
                continue;
            }
            walk(store, root, &entry.path(), files, deletions.as_deref_mut())?;
        }
    } else if metadata.is_file() {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(io)?;
        if !file.metadata().map_err(io)?.is_file() {
            return Err(invalid("save is not a regular file"));
        }
        let mut sha = Sha256::new();
        let mut bytes = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let n = file.read(&mut buffer).map_err(io)?;
            if n == 0 {
                break;
            }
            sha.update(&buffer[..n]);
            bytes += n as u64;
        }
        let hash = format!("sha256:{}", hex::encode(sha.finalize()));
        file.seek(SeekFrom::Start(0)).map_err(io)?;
        // A big file that did not change is stored once (the layer).
        if store.verified_object(&hash).is_err() {
            publish(&store.object_path(&hash, true)?, &mut file, Some(&hash))?;
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|_| invalid("save escaped location"))?
            .to_str()
            .ok_or_else(|| invalid("save filename is not UTF-8"))?
            .to_owned();
        files.push(SaveFile {
            path: relative,
            sha256: hash,
            bytes,
        });
    } else if let Some(deletions) = deletions {
        // Issue #698: a game leaves sockets, FIFOs and device nodes beside
        // its program or in its home folder. They are not save content and
        // the store cannot hold them, so the layer skips every special file
        // that is not a whiteout.
        deletions.whiteout(root, path, &metadata)?;
    } else {
        return Err(invalid("special file in save location"));
    }
    Ok(())
}
