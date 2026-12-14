//! `korri-plugin serve-admin`: the root side of korrid's plugin admin socket.
//!
//! systemd owns the socket (root, korrid's group, 0660) and passes it in.
//! This server also checks the peer with SO_PEERCRED and serves only korrid's
//! uid. Each accepted request maps 1:1 to the `Host` method that the CLI
//! command named on its `PluginAdminRequest` variant already calls (ADR
//! 0107, plugin sources). Switch and restore are not reachable from here.
pub use crate::plugin_admin::*;
use crate::{
    host::Host,
    repository::{Configuration, SourceUrl},
    source_store::{AddOutcome, RemoveOutcome},
};
use std::{
    io::{Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

/// A connection must deliver its whole request within this time. It bounds
/// only the read; the host's own transfer bounds cover the work.
pub const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The kernel's record of the connecting process's uid.
pub fn peer_uid(stream: &UnixStream) -> Result<u32, String> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    if result != 0 || length as usize != std::mem::size_of::<libc::ucred>() {
        return Err("cannot read admin socket peer credentials".into());
    }
    Ok(credentials.uid)
}

/// Serve one connection. A peer other than `expected_uid` gets no response
/// and its request is never read or parsed. A request that does not parse as
/// one of the known requests is refused without calling `handle`.
pub fn serve_connection(
    mut stream: UnixStream,
    expected_uid: u32,
    handle: impl FnOnce(PluginAdminRequest) -> PluginAdminResponse,
) -> Result<(), String> {
    if peer_uid(&stream)? != expected_uid {
        return Err("admin socket peer is not the korrid account".into());
    }
    stream
        .set_read_timeout(Some(REQUEST_READ_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    (&mut stream)
        .take(MAX_MESSAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read admin request: {e}"))?;
    let response = if bytes.len() > MAX_MESSAGE_BYTES {
        refused(CODE_REFUSED, "admin request is too large".into())
    } else {
        match serde_json::from_slice::<PluginAdminRequest>(&bytes) {
            Ok(request) => handle(request),
            Err(_) => refused(CODE_REFUSED, "unknown or invalid admin request".into()),
        }
    };
    let bytes = serde_json::to_vec(&response).map_err(|e| e.to_string())?;
    let bytes = if bytes.len() > MAX_MESSAGE_BYTES {
        serde_json::to_vec(&refused(
            CODE_REFUSED,
            "admin response exceeds its size limit".into(),
        ))
        .map_err(|e| e.to_string())?
    } else {
        bytes
    };
    stream.write_all(&bytes).map_err(|e| e.to_string())
}

fn failure(code: &str, message: String) -> PluginAdminFailure {
    PluginAdminFailure {
        code: code.into(),
        message,
    }
}

fn refused(code: &str, message: String) -> PluginAdminResponse {
    PluginAdminResponse::Refused(failure(code, message))
}

fn source(raw: &str) -> Result<SourceUrl, PluginAdminFailure> {
    SourceUrl::parse(raw).map_err(|error| failure(CODE_URL_INVALID, error))
}

fn host_failure(error: PluginRefusal) -> PluginAdminFailure {
    error.into_failure()
}

pub fn host_refused(error: PluginRefusal) -> PluginAdminResponse {
    PluginAdminResponse::Refused(host_failure(error))
}

/// ADR 0117: a credential request, served without the host lock so that a
/// request header waits for no install. `None` for every other request.
pub fn credential(
    credentials: &crate::credentials::Credentials,
    request: &PluginAdminRequest,
) -> Option<PluginAdminResponse> {
    let refused = |error: String| PluginAdminResponse::Refused(failure(CODE_REFUSED, error));
    Some(match request {
        PluginAdminRequest::CredentialSet(request) => credentials
            .set(&request.plugin_id, &request.name, &request.value)
            .map(|()| PluginAdminResponse::Applied(PluginChangeApplied {}))
            .unwrap_or_else(refused),
        PluginAdminRequest::CredentialClear(request) => credentials
            .clear(&request.plugin_id, &request.name)
            .map(|()| PluginAdminResponse::Applied(PluginChangeApplied {}))
            .unwrap_or_else(refused),
        PluginAdminRequest::CredentialNames(request) => request
            .plugin_ids
            .iter()
            .map(|id| credentials.names(id).map(|names| (id.clone(), names)))
            .collect::<Result<_, _>>()
            .map(|names| PluginAdminResponse::CredentialNames(PluginCredentialNames { names }))
            .unwrap_or_else(refused),
        PluginAdminRequest::CredentialValue(request) => credentials
            .value(&request.plugin_id, &request.name)
            .map(|value| PluginAdminResponse::CredentialValue(PluginCredentialValue { value }))
            .unwrap_or_else(refused),
        _ => return None,
    })
}

/// Run one request through the existing host boundary.
pub fn handle(
    host: &Host,
    config: &Configuration,
    request: PluginAdminRequest,
) -> PluginAdminResponse {
    let result = match request {
        PluginAdminRequest::Repositories(PluginRepositoriesRequest {}) => {
            repositories(host, config).map_err(host_failure)
        }
        PluginAdminRequest::RepositoryAdd(PluginRepositoryRequest { url }) => source(&url)
            .and_then(|url| host.add_source(config, &url).map_err(host_failure))
            .map(|outcome| {
                PluginAdminResponse::RepositoryAdded(match outcome {
                    AddOutcome::Added => PluginRepositoryAddResult::Added,
                    AddOutcome::AlreadyPresent => PluginRepositoryAddResult::AlreadyPresent,
                })
            }),
        PluginAdminRequest::RepositoryRemove(PluginRepositoryRequest { url }) => source(&url)
            .and_then(|url| host.remove_source(config, &url).map_err(host_failure))
            .map(|outcome| {
                PluginAdminResponse::RepositoryRemoved(match outcome {
                    RemoveOutcome::Removed => PluginRepositoryRemoveResult::Removed,
                    RemoveOutcome::NotFound => PluginRepositoryRemoveResult::NotFound,
                })
            }),
        // ADR 0107, plugin sources: a source's `catalog.json`, read as the
        // `korri-plugin repository` commands read it.
        PluginAdminRequest::Catalog(PluginRepositoryRequest { url }) => {
            configured_source(host, config, &url).and_then(|url| {
                host.source_catalog(&config.curl, &url)
                    .map(PluginAdminResponse::Catalog)
                    .map_err(host_failure)
            })
        }
        PluginAdminRequest::Inspect(request) => configured_source(host, config, &request.url)
            .and_then(|url| {
                host.source_inspection(
                    &config.curl,
                    &url,
                    &request.plugin_id,
                    &request.release_version,
                )
                .map(PluginAdminResponse::Inspection)
                .map_err(host_failure)
            }),
        PluginAdminRequest::Install(request) => configured_source(host, config, &request.url)
            .and_then(|url| {
                host.source_install_release(
                    &config.curl,
                    &url,
                    &request.plugin_id,
                    &request.release_version,
                )
                .map(|()| PluginAdminResponse::Applied(PluginChangeApplied {}))
                .map_err(host_failure)
            }),
        // `repository update ID`: the latest record from the folder's source.
        PluginAdminRequest::Update(request) => host
            .source_update_release(&config.curl, &request.plugin_id, &request.release_version)
            .map(|()| PluginAdminResponse::Applied(PluginChangeApplied {}))
            .map_err(host_failure),
        PluginAdminRequest::CredentialSet(_)
        | PluginAdminRequest::CredentialClear(_)
        | PluginAdminRequest::CredentialNames(_)
        | PluginAdminRequest::CredentialValue(_) => Err(failure(
            CODE_REFUSED,
            "credential requests do not open the plugin host".into(),
        )),
    };
    result.unwrap_or_else(PluginAdminResponse::Refused)
}

fn repositories(host: &Host, config: &Configuration) -> Result<PluginAdminResponse, PluginRefusal> {
    let user_added = host
        .sources()?
        .into_iter()
        .filter(|source| config.official.as_ref() != Some(source))
        .map(|source| source.to_string())
        .collect();
    let folders = host.folder_installs()?;
    Ok(PluginAdminResponse::Repositories(PluginRepositories {
        official: config.official.as_ref().map(ToString::to_string),
        user_added,
        repository_installs: folders.from_sources,
        other_installs: folders.others,
    }))
}

/// A source the device lists: the official one or one the person added.
fn configured_source(
    host: &Host,
    config: &Configuration,
    raw: &str,
) -> Result<url::Url, PluginAdminFailure> {
    let url = source(raw)?;
    let listed = config.official.as_ref() == Some(&url)
        || host.sources().map_err(host_failure)?.contains(&url);
    if !listed {
        return Err(failure(
            CODE_REFUSED,
            format!("repository not configured: {url}"),
        ));
    }
    crate::sources::parse_source(url.as_str()).map_err(|error| failure(CODE_URL_INVALID, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(
        expected_uid: u32,
        request: &[u8],
        handle: impl FnOnce(PluginAdminRequest) -> PluginAdminResponse + Send + 'static,
    ) -> (Result<(), String>, Vec<u8>) {
        let (server, mut client) = UnixStream::pair().unwrap();
        client.write_all(request).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let served = std::thread::spawn(move || serve_connection(server, expected_uid, handle))
            .join()
            .unwrap();
        let mut response = Vec::new();
        // A refused peer sees the connection close, possibly as a reset.
        if client.read_to_end(&mut response).is_err() {
            response.clear();
        }
        (served, response)
    }

    fn applied(_: PluginAdminRequest) -> PluginAdminResponse {
        PluginAdminResponse::Applied(PluginChangeApplied {})
    }

    #[test]
    fn a_peer_with_another_uid_is_refused_before_its_request_is_read() {
        let own = unsafe { libc::geteuid() };
        let request = br#"{"_tag":"Repositories","payload":{}}"#;
        let (served, response) = exchange(own.wrapping_add(1), request, |_| {
            panic!("a refused peer must never reach the host")
        });
        assert!(served.unwrap_err().contains("not the korrid account"));
        assert!(response.is_empty());
        let (served, response) = exchange(own, request, applied);
        served.unwrap();
        assert_eq!(
            serde_json::from_slice::<PluginAdminResponse>(&response).unwrap(),
            PluginAdminResponse::Applied(PluginChangeApplied {})
        );
    }

    #[test]
    fn unknown_and_unexposed_requests_are_refused_without_reaching_the_host() {
        let own = unsafe { libc::geteuid() };
        for request in [
            br#"{"_tag":"Remove","payload":{"id":"@test:a"}}"#.as_slice(),
            br#"{"_tag":"Update","payload":{"id":"@test:a"}}"#,
            br#"{"_tag":"RawInstall","payload":{"cache":"file:///c","package":"/nix/store/x"}}"#,
            br#"{"_tag":"EnabledPackages","payload":{}}"#,
            br#"{"_tag":"SetEnabled","payload":{"id":"@test:a","enabled":true}}"#,
            br#"{"_tag":"TrustPublisher","payload":{"namespace":"@a","publicKey":"k"}}"#,
            b"not json",
            b"",
        ] {
            let (served, response) = exchange(own, request, |_| {
                panic!("an unknown request must never reach the host")
            });
            served.unwrap();
            match serde_json::from_slice::<PluginAdminResponse>(&response).unwrap() {
                PluginAdminResponse::Refused(failure) => assert_eq!(failure.code, CODE_REFUSED),
                other => panic!("unexpected response {other:?}"),
            }
        }
    }

    #[test]
    fn all_admin_requests_parse() {
        for request in [
            r#"{"_tag":"Repositories","payload":{}}"#,
            r#"{"_tag":"RepositoryAdd","payload":{"url":"https://a.example/"}}"#,
            r#"{"_tag":"RepositoryRemove","payload":{"url":"https://a.example/"}}"#,
            r#"{"_tag":"Catalog","payload":{"url":"https://a.example/"}}"#,
            r#"{"_tag":"Inspect","payload":{"url":"https://a.example/","pluginId":"@a:b","releaseVersion":"1"}}"#,
            r#"{"_tag":"Install","payload":{"url":"https://a.example/","pluginId":"@a:b","releaseVersion":"1"}}"#,
            r#"{"_tag":"Update","payload":{"pluginId":"@a:b","releaseVersion":"2"}}"#,
        ] {
            serde_json::from_str::<PluginAdminRequest>(request).unwrap();
        }
    }
}
