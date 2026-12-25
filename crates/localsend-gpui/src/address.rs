//! Reads the address a user types for a manual connection.

use localsend_core::model::discovery::ProtocolType;
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, PartialEq, Eq)]
pub struct Address {
    /// Without brackets, also for IPv6.
    pub host: String,
    pub port: u16,
    /// Set only when a scheme was typed.
    pub protocol: Option<ProtocolType>,
}

// Translation keys.
const INVALID: &str = "app.badAddress";
const BAD_PORT: &str = "app.badPort";

pub fn parse(input: &str, default_port: u16) -> Result<Address, &'static str> {
    let mut rest = input.trim();
    let mut protocol = None;
    for (scheme, value) in [
        ("https://", ProtocolType::Https),
        ("http://", ProtocolType::Http),
    ] {
        if let Some(head) = rest.get(..scheme.len())
            && head.eq_ignore_ascii_case(scheme)
        {
            protocol = Some(value);
            rest = &rest[scheme.len()..];
            break;
        }
    }
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let ipv6 = |host: &str| {
        // A zone, as in `fe80::1%eth0`, is not part of the address.
        let address = host.split_once('%').map_or(host, |(address, _)| address);
        address.parse::<Ipv6Addr>().is_ok()
    };

    let (host, port) = if let Some(bracketed) = rest.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or(INVALID)?;
        if !ipv6(host) {
            return Err(INVALID);
        }
        match after {
            "" => (host, None),
            _ => (host, Some(after.strip_prefix(':').ok_or(INVALID)?)),
        }
    } else if rest.matches(':').count() > 1 {
        if !ipv6(rest) {
            return Err(INVALID);
        }
        (rest, None)
    } else {
        let (host, port) = match rest.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        };
        let name = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
        // Only digits and dots can only be meant as IPv4.
        let numeric = host.chars().all(|c| c.is_ascii_digit() || c == '.');
        if host.is_empty()
            || !host.chars().all(name)
            || (numeric && host.parse::<Ipv4Addr>().is_err())
        {
            return Err(INVALID);
        }
        (host, port)
    };
    let port = match port {
        Some(port) => port.parse().ok().filter(|p| *p != 0).ok_or(BAD_PORT)?,
        None => default_port,
    };
    Ok(Address {
        host: host.to_string(),
        port,
        protocol,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(input: &str) -> (String, u16, Option<ProtocolType>) {
        let a = parse(input, 53317).unwrap();
        (a.host, a.port, a.protocol)
    }

    #[test]
    fn accepts_addresses_names_ports_and_schemes() {
        assert_eq!(ok(" 100.64.0.7 "), ("100.64.0.7".into(), 53317, None));
        assert_eq!(ok("nas.local:4000"), ("nas.local".into(), 4000, None));
        assert_eq!(
            ok("HTTP://10.0.0.2:80/"),
            ("10.0.0.2".into(), 80, Some(ProtocolType::Http))
        );
        assert_eq!(ok("fd7a::1"), ("fd7a::1".into(), 53317, None));
        assert_eq!(ok("[fe80::1%eth0]:9"), ("fe80::1%eth0".into(), 9, None));
    }

    #[test]
    fn rejects_nonsense() {
        for input in [
            "",
            "a b",
            "1.2.3",
            "192.168.1.300",
            "host:0",
            "host:70000",
            "host:",
            "[::1",
            "[host]:1",
            "a/b",
            "1:2:zz",
        ] {
            assert!(parse(input, 53317).is_err(), "{input:?}");
        }
    }
}
