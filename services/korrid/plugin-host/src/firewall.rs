//! The host owns filter/korri-plugins in both IP families. Ports use the
//! existing NixOS firewall option names; native programs never receive a
//! firewall command contribution. The host lock serializes reconciliation.
//!
//! Every command names Korri's chain or Korri's INPUT jump. iptables-nft
//! parses each rule it lists, and it cannot parse rules that other programs
//! write with native nftables (Tailscale's `ts-input` and `ts-forward`), so
//! the host never lists the whole `filter` table.
use crate::{process, unit::unit_name};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Duration,
};

const CHAIN: &str = "korri-plugins";
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ports {
    #[serde(default, rename = "allowedTCPPorts")]
    pub allowed_tcp_ports: Vec<u16>,
    #[serde(default, rename = "allowedUDPPorts")]
    pub allowed_udp_ports: Vec<u16>,
}

impl Ports {
    pub fn validate(&self) -> Result<(), String> {
        for ports in [&self.allowed_tcp_ports, &self.allowed_udp_ports] {
            if ports.len() > 128
                || ports.contains(&0)
                || ports.iter().collect::<BTreeSet<_>>().len() != ports.len()
            {
                return Err(
                    "ports must contain at most 128 distinct ports from 1 to 65535 per protocol"
                        .into(),
                );
            }
        }
        Ok(())
    }
    pub fn is_empty(&self) -> bool {
        self.allowed_tcp_ports.is_empty() && self.allowed_udp_ports.is_empty()
    }
}

pub struct Firewall {
    pub ipv4: PathBuf,
    pub ipv6: PathBuf,
}

impl Firewall {
    pub fn apply(&self, id: &str, ports: &Ports) -> Result<(), String> {
        ports.validate()?;
        if ports.is_empty() {
            return self.remove(id);
        }
        let result = (|| {
            for tool in [&self.ipv4, &self.ipv6] {
                self.prepare(tool)?;
                self.remove_from(tool, id)?;
                for (protocol, ports) in [
                    ("tcp", &ports.allowed_tcp_ports),
                    ("udp", &ports.allowed_udp_ports),
                ] {
                    for port in ports {
                        checked(
                            tool,
                            &[
                                "-A",
                                CHAIN,
                                "-p",
                                protocol,
                                "--dport",
                                &port.to_string(),
                                "-m",
                                "comment",
                                "--comment",
                                &unit_name(id),
                                "-j",
                                "ACCEPT",
                            ],
                        )?;
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            return match self.remove(id) {
                Ok(()) => Err(error),
                Err(cleanup) => Err(format!("{error}; firewall cleanup failed: {cleanup}")),
            };
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut errors = Vec::new();
        for tool in [&self.ipv4, &self.ipv6] {
            if let Err(error) = self.remove_from(tool, id) {
                if !is_unsupported(&error) {
                    errors.push(error);
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn prepare(&self, tool: &Path) -> Result<(), String> {
        // An unavailable IPv6/backend fails `-N`: it is an error, not an
        // excuse to leave only one family protected.
        if !run(tool, &["-S", CHAIN])?.success {
            checked(tool, &["-N", CHAIN])?;
        }
        // Our jump must be first even if a firewall reload moved it. Delete
        // every old copy so repeated restore never accumulates INPUT rules.
        loop {
            let output = run(tool, &["-D", "INPUT", "-j", CHAIN])?;
            if output.success {
                continue;
            }
            if is_no_match(&output.stderr) {
                break;
            }
            return Err(format!(
                "{} failed: {}{}",
                tool.display(),
                output.stdout,
                output.stderr
            ));
        }
        checked(tool, &["-I", "INPUT", "1", "-j", CHAIN])?;
        Ok(())
    }

    fn remove_from(&self, tool: &Path, id: &str) -> Result<(), String> {
        let rules = match checked(tool, &["-S", CHAIN]) {
            Ok(rules) => rules,
            Err(error) if is_unsupported(&error) || is_no_chain(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        let marker = unit_name(id);
        let indices: Vec<_> = rules
            .lines()
            .filter(|line| line.starts_with(&format!("-A {CHAIN} ")))
            .enumerate()
            .filter_map(|(index, line)| {
                let words: Vec<_> = line.split_whitespace().collect();
                words
                    .windows(2)
                    .any(|pair| pair[0] == "--comment" && pair[1].trim_matches('"') == marker)
                    .then_some(index + 1)
            })
            .collect();
        for index in indices.into_iter().rev() {
            checked(tool, &["-D", CHAIN, &index.to_string()])?;
        }
        Ok(())
    }
}

fn run(tool: &Path, args: &[&str]) -> Result<process::Output, String> {
    process::run(
        tool,
        ["-w", "10"].into_iter().chain(args.iter().copied()),
        TIMEOUT,
    )
}
fn checked(tool: &Path, args: &[&str]) -> Result<String, String> {
    process::checked(
        tool,
        ["-w", "10"].into_iter().chain(args.iter().copied()),
        TIMEOUT,
    )
}

/// `-D` found no rule like ours: iptables reports a bad rule.
fn is_no_match(error: &str) -> bool {
    error.contains("Bad rule (does a matching rule exist in that chain?)")
}

/// Korri's chain does not exist, so it holds no rule to remove.
fn is_no_chain(error: &str) -> bool {
    error.contains("No chain/target/match by that name")
}

fn is_unsupported(error: &str) -> bool {
    error.contains("Protocol not supported")
        || error.contains("Failed to initialize nft")
        || error.contains("Table does not exist")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    /// A real helper with iptables-nft's command contract on a host whose
    /// `filter` table also holds native nftables rules it cannot parse
    /// (Tailscale's `ts-forward` mark rule). Any command outside Korri's own
    /// chain and INPUT jump meets the foreign rules and fails like 1.8.13.
    const FOREIGN_RULES: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$*" >> "$d/log"
[ "$1 $2" = "-w 10" ] && shift 2
foreign() {
    echo 'Error: meta sreg is not an immediate' >&2
    echo 'iptables v1.8.13 (nf_tables): Parsing nftables rule failed' >&2
    exit 3
}
case "$*" in
"-S korri-plugins")
    [ -e "$d/chain" ] || { echo 'iptables: No chain/target/match by that name.' >&2; exit 1; }
    echo '-N korri-plugins'
    while IFS= read -r line; do printf '%s\n' "$line"; done < "$d/chain" ;;
"-N korri-plugins") : > "$d/chain" ;;
"-D INPUT -j korri-plugins")
    [ -s "$d/jump" ] || { echo 'iptables: Bad rule (does a matching rule exist in that chain?).' >&2; exit 1; }
    : > "$d/jump" ;;
"-I INPUT 1 -j korri-plugins") echo jump > "$d/jump" ;;
"-A korri-plugins "*)
    # iptables -S prints the comment in quotes.
    line=; previous=
    for word in "$@"; do
        [ "$previous" = --comment ] && word="\"$word\""
        line="$line${line:+ }$word"
        previous=$word
    done
    printf '%s\n' "$line" >> "$d/chain" ;;
"-D korri-plugins "*)
    out=; i=0
    while IFS= read -r line; do
        i=$((i + 1))
        [ "$i" -eq "$3" ] || out="$out$line
"
    done < "$d/chain"
    printf '%s' "$out" > "$d/chain" ;;
*) foreign ;;
esac
"#;

    fn family(root: &Path, name: &str) -> PathBuf {
        let directory = root.join(name);
        fs::create_dir(&directory).unwrap();
        let tool = directory.join("iptables");
        fs::write(&tool, FOREIGN_RULES).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        tool
    }

    fn read(tool: &Path, file: &str) -> String {
        fs::read_to_string(tool.with_file_name(file)).unwrap_or_default()
    }

    #[test]
    fn a_plugin_without_ports_lists_only_korri_chain() {
        let root = tempfile::tempdir().unwrap();
        let firewall = Firewall {
            ipv4: family(root.path(), "ipv4"),
            ipv6: family(root.path(), "ipv6"),
        };
        firewall.apply("@korri:viewer", &Ports::default()).unwrap();
        firewall.remove("@korri:native").unwrap();
        for tool in [&firewall.ipv4, &firewall.ipv6] {
            // Nothing to open: no chain, no jump, no whole-table listing.
            assert_eq!(read(tool, "log"), "-w 10 -S korri-plugins\n".repeat(2));
            assert!(!tool.with_file_name("chain").exists());
        }
    }

    #[test]
    fn foreign_native_rules_do_not_break_korri_chain() {
        let root = tempfile::tempdir().unwrap();
        let firewall = Firewall {
            ipv4: family(root.path(), "ipv4"),
            ipv6: family(root.path(), "ipv6"),
        };
        let ports = |tcp: Vec<u16>, udp: Vec<u16>| Ports {
            allowed_tcp_ports: tcp,
            allowed_udp_ports: udp,
        };
        firewall
            .apply("@korri:ssh", &ports(vec![2222], vec![]))
            .unwrap();
        firewall
            .apply("@korri:sunshine", &ports(vec![47984], vec![47998]))
            .unwrap();
        // A restore replaces only this plugin's rules and keeps one jump.
        firewall
            .apply("@korri:sunshine", &ports(vec![47989], vec![]))
            .unwrap();
        let ssh = unit_name("@korri:ssh");
        let sunshine = unit_name("@korri:sunshine");
        for tool in [&firewall.ipv4, &firewall.ipv6] {
            assert_eq!(read(tool, "jump"), "jump\n");
            assert_eq!(
                read(tool, "chain"),
                format!(
                    "-A korri-plugins -p tcp --dport 2222 -m comment --comment \"{ssh}\" -j ACCEPT\n\
                     -A korri-plugins -p tcp --dport 47989 -m comment --comment \"{sunshine}\" -j ACCEPT\n"
                )
            );
        }
        firewall.remove("@korri:sunshine").unwrap();
        firewall.remove("@korri:ssh").unwrap();
        for tool in [&firewall.ipv4, &firewall.ipv6] {
            assert_eq!(read(tool, "chain"), "");
            assert!(read(tool, "log")
                .lines()
                .all(|line| line.contains("korri-plugins")));
        }
    }
    #[test]
    fn ports_use_nixos_protocol_lists_without_ranges_or_permission_dsl() {
        let ports: Ports =
            serde_json::from_str(r#"{"allowedUDPPorts":[41641],"allowedTCPPorts":[443]}"#).unwrap();
        ports.validate().unwrap();
        for value in [
            r#"{"allowedUDPPorts":[0]}"#,
            r#"{"allowedTCPPorts":[443,443]}"#,
        ] {
            assert!(serde_json::from_str::<Ports>(value)
                .unwrap()
                .validate()
                .is_err());
        }
        for value in [
            r#"{"udp":[41641]}"#,
            r#"{"allowedUDPPorts":[65536]}"#,
            r#"{"allowedTCPPorts":null}"#,
        ] {
            assert!(serde_json::from_str::<Ports>(value).is_err());
        }
    }

    #[test]
    fn unsupported_netfilter_errors_are_detected() {
        assert!(is_unsupported(
            "iptables: Failed to initialize nft: Protocol not supported"
        ));
        assert!(is_unsupported(
            "ip6tables: Failed to initialize nft: Protocol not supported"
        ));
        assert!(is_unsupported(
            "iptables v1.8.11: can't initialize iptables 'filter': Table does not exist"
        ));
        assert!(!is_unsupported(
            "iptables: Resource temporarily unavailable"
        ));
        assert!(!is_unsupported(
            "iptables: Bad rule (does a matching rule exist in that chain?)"
        ));
    }
}
