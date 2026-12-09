//! URL admission is repeated before every request, including DNS results.
use std::net::IpAddr;
use url::Url;

use super::Failure;

#[derive(Clone, Copy)]
pub(super) enum AddressPolicy {
    Public,
    /// Public, private and tailnet (CGNAT) addresses: listening turns of a
    /// `@dev` plugin (ADR 0113). Never loopback, link-local or unspecified.
    PrivateNetwork,
    #[cfg(test)]
    AllowLoopback,
}

impl AddressPolicy {
    pub(super) fn allows(self, ip: IpAddr) -> bool {
        #[cfg(test)]
        if matches!(self, Self::AllowLoopback) && ip.is_loopback() {
            return true;
        }
        public_address(ip) || (matches!(self, Self::PrivateNetwork) && private_address(ip))
    }

    /// The resolved addresses a request may use. Public: every one must be
    /// allowed. PrivateNetwork: a link-local address is dropped, because an
    /// mDNS `.local` name always carries one (the Thor, 2026-12-09); any
    /// loopback or unspecified address still refuses the whole name.
    pub(super) fn admit(
        self,
        addresses: Vec<std::net::SocketAddr>,
    ) -> Result<Vec<std::net::SocketAddr>, Failure> {
        let kept: Vec<_> = match self {
            Self::PrivateNetwork => addresses
                .into_iter()
                .filter(|address| !link_local(address.ip()))
                .collect(),
            _ => addresses,
        };
        if kept.is_empty() || kept.iter().any(|address| !self.allows(address.ip())) {
            return Err(Failure::UnsafeUrl);
        }
        Ok(kept)
    }

    /// An artwork image comes over HTTPS. Tests reach a loopback server
    /// over plain HTTP.
    pub(super) fn requires_https(self) -> bool {
        #[cfg(test)]
        if matches!(self, Self::AllowLoopback) {
            return false;
        }
        true
    }
}

pub(super) fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            !matches!(a, 0 | 10 | 127)
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 169 && b == 254)
                && !(a == 172 && (16..=31).contains(&b))
                && !(a == 192 && b == 168)
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            !ip.is_loopback()
                && !ip.is_unspecified()
                && s[0] & 0xffc0 != 0xfe80
                && s[0] & 0xfe00 != 0xfc00
                && s[..6] != [0x64, 0xff9b, 0, 0, 0, 0]
                && s[..6] != [0, 0, 0, 0, 0, 0xffff]
        }
    }
}

/// A private or tailnet address: 10/8, 172.16/12, 192.168/16, 100.64/10,
/// and IPv6 unique local fc00::/7.
fn link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.segments()[0] & 0xffc0 == 0xfe80,
    }
}

fn private_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            a == 10
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 168)
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(ip) => ip.segments()[0] & 0xfe00 == 0xfc00,
    }
}

pub(super) fn validate(url: &Url, addresses: AddressPolicy) -> Result<(), Failure> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Failure::UnsafeUrl);
    }
    match url.host().ok_or(Failure::UnsafeUrl)? {
        url::Host::Domain(host)
            if host.eq_ignore_ascii_case("localhost")
                || host.eq_ignore_ascii_case("localhost.") =>
        {
            Err(Failure::UnsafeUrl)
        }
        url::Host::Ipv4(ip) if !addresses.allows(ip.into()) => Err(Failure::UnsafeUrl),
        url::Host::Ipv6(ip) if !addresses.allows(ip.into()) => Err(Failure::UnsafeUrl),
        _ => Ok(()),
    }
}

/// Which hosts a request may reach. Pinned ADR 0012 artifacts carry their own
/// hash and use `Any`; provider traffic is limited to the plugin's `hosts`.
#[derive(Clone, Copy)]
pub(super) enum Hosts<'a> {
    Any,
    Only(&'a [String]),
}

/// Exact match against declared lowercase DNS names. `url` lower-cases
/// domains; an IP literal can never match a declared name.
pub(super) fn declared(url: &Url, hosts: Hosts<'_>) -> Result<(), Failure> {
    match hosts {
        Hosts::Any => Ok(()),
        Hosts::Only(hosts) => match url.host() {
            Some(url::Host::Domain(host)) if hosts.iter().any(|declared| declared == host) => {
                Ok(())
            }
            _ => Err(Failure::UndeclaredHost),
        },
    }
}

pub(super) fn redirect(
    from: &Url,
    location: &str,
    hops: usize,
    addresses: AddressPolicy,
) -> Result<Url, Failure> {
    if hops >= 5 {
        return Err(Failure::Redirect);
    }
    let to = from.join(location).map_err(|_| Failure::UnsafeUrl)?;
    validate(from, addresses)?;
    validate(&to, addresses)?;
    if from.scheme() == "https" && to.scheme() != "https" {
        return Err(Failure::UnsafeUrl);
    }
    Ok(to)
}

/// The URL's last segment, decoded. A store download is named by
/// `FinalDownload.filename` first and this second (ADR 0030 Q3a); an ADR 0012
/// artifact file by this alone. Neither name comes from a server-controlled
/// redirect or header.
pub(super) fn basename(value: &str) -> Result<String, Failure> {
    let url = Url::parse(value).map_err(|_| Failure::UnsafeUrl)?;
    let encoded = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .ok_or(Failure::UnsafePath)?;
    let mut bytes = Vec::new();
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        bytes.push(if byte == b'%' {
            let a = input
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or(Failure::UnsafePath)?;
            let b = input
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or(Failure::UnsafePath)?;
            (a * 16 + b) as u8
        } else {
            byte
        });
    }
    let name = String::from_utf8(bytes).map_err(|_| Failure::UnsafePath)?;
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.chars().any(char::is_control)
    {
        return Err(Failure::UnsafePath);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_name_drops_its_link_local_address_only_for_listening() {
        let at = |ip: &str| std::net::SocketAddr::new(ip.parse().unwrap(), 4388);
        let mdns = vec![at("fe80::7b13:5d2c:4a31:154d"), at("192.168.1.236")];
        assert_eq!(
            AddressPolicy::PrivateNetwork.admit(mdns.clone()).unwrap(),
            vec![at("192.168.1.236")]
        );
        assert!(AddressPolicy::Public.admit(mdns).is_err());
        assert!(AddressPolicy::PrivateNetwork
            .admit(vec![at("fe80::1")])
            .is_err());
        assert!(AddressPolicy::PrivateNetwork
            .admit(vec![at("192.168.1.236"), at("127.0.0.1")])
            .is_err());
    }

    #[test]
    fn listening_reaches_private_and_tailnet_addresses_but_never_loopback() {
        let private = AddressPolicy::PrivateNetwork;
        for allowed in [
            "10.1.2.3",
            "172.16.0.9",
            "192.168.1.20",
            "100.101.102.103",
            "fd7a:115c:a1e0::1",
            "8.8.8.8",
        ] {
            assert!(private.allows(allowed.parse().unwrap()), "{allowed}");
        }
        for refused in [
            "127.0.0.1",
            "::1",
            "169.254.169.254",
            "0.0.0.0",
            "::",
            "fe80::1",
        ] {
            assert!(!private.allows(refused.parse().unwrap()), "{refused}");
        }
        for host in ["localhost", "localhost."] {
            let url = Url::parse(&format!("http://{host}/x")).unwrap();
            assert!(validate(&url, private).is_err());
        }
        // Acquisition's own rule does not change.
        assert!(!AddressPolicy::Public.allows("10.1.2.3".parse().unwrap()));
        assert!(!AddressPolicy::Public.allows("100.101.102.103".parse().unwrap()));
    }
    #[test]
    fn legacy_public_url_policy() {
        for value in [
            "http://example.com/game",
            "https://example.com/game",
            "https://8.8.8.8/game",
            "https://[2606:4700:4700::1111]/game",
        ] {
            assert!(
                validate(&Url::parse(value).unwrap(), AddressPolicy::Public).is_ok(),
                "{value}"
            );
        }
        for host in [
            "localhost",
            "localhost.",
            "127.0.0.1",
            "0.1.2.3",
            "10.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "169.254.1.2",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.1",
            "[::1]",
            "[::]",
            "[fe80::1]",
            "[febf::1]",
            "[fc00::1]",
            "[fdff::1]",
            "[64:ff9b::808:808]",
            "[::ffff:127.0.0.1]",
            "[::ffff:10.0.0.1]",
            "[::ffff:8.8.8.8]",
        ] {
            assert!(
                validate(
                    &Url::parse(&format!("https://{host}/file")).unwrap(),
                    AddressPolicy::Public
                )
                .is_err(),
                "{host}"
            );
        }
        for value in [
            "file:///tmp/game.zip",
            "ftp://example.com/file",
            "https://user:pass@example.com/file",
        ] {
            assert!(validate(&Url::parse(value).unwrap(), AddressPolicy::Public).is_err());
        }
    }
    #[test]
    fn redirects_revalidate_every_hop_and_refuse_downgrade_or_sixth_hop() {
        let from = Url::parse("https://example.com/start").unwrap();
        assert_eq!(
            redirect(&from, "/next", 4, AddressPolicy::Public)
                .unwrap()
                .as_str(),
            "https://example.com/next"
        );
        assert!(redirect(&from, "/next", 5, AddressPolicy::Public).is_err());
        assert!(redirect(&from, "http://example.com/file", 0, AddressPolicy::Public).is_err());
        assert!(redirect(&from, "https://127.0.0.1/file", 0, AddressPolicy::Public).is_err());
    }
    #[test]
    fn loopback_admission_preserves_redirect_limits_and_security_checks() {
        let from = Url::parse("https://127.0.0.1/start").unwrap();
        assert!(redirect(&from, "/next", 4, AddressPolicy::AllowLoopback).is_ok());
        assert!(redirect(&from, "/next", 5, AddressPolicy::AllowLoopback).is_err());
        for location in [
            "http://127.0.0.1/next",
            "https://user:pass@127.0.0.1/next",
            "https://10.0.0.1/next",
            "file:///tmp/file",
        ] {
            assert!(
                redirect(&from, location, 0, AddressPolicy::AllowLoopback).is_err(),
                "{location}"
            );
        }
        assert!(redirect(&from, "/next", 0, AddressPolicy::Public).is_err());
    }

    #[test]
    fn declared_hosts_match_exactly() {
        let hosts = ["www.lexaloffle.com".to_owned()];
        let only = Hosts::Only(&hosts);
        for allowed in [
            "https://www.lexaloffle.com/bbs/",
            "https://WWW.Lexaloffle.com/bbs/",
            "http://www.lexaloffle.com:8080/x",
        ] {
            assert!(
                declared(&Url::parse(allowed).unwrap(), only).is_ok(),
                "{allowed}"
            );
        }
        for refused in [
            "https://lexaloffle.com/",
            "https://evil.www.lexaloffle.com/",
            "https://www.lexaloffle.com.evil.com/",
            "https://8.8.8.8/",
            "https://[2606:4700::1111]/",
        ] {
            assert_eq!(
                declared(&Url::parse(refused).unwrap(), only),
                Err(Failure::UndeclaredHost),
                "{refused}"
            );
        }
        assert!(declared(&Url::parse("https://a.example/").unwrap(), Hosts::Only(&[])).is_err());
        assert!(declared(&Url::parse("https://a.example/").unwrap(), Hosts::Any).is_ok());
    }

    #[test]
    fn decoded_basenames_cannot_escape_the_work_directory() {
        assert_eq!(
            basename("https://example.com/a%20b.tar?token=secret").unwrap(),
            "a b.tar"
        );
        for name in ["", "%2fetc%2fpasswd", "%2e%2e", "bad%00file", "%ff"] {
            assert!(basename(&format!("https://example.com/{name}")).is_err());
        }
    }
}
