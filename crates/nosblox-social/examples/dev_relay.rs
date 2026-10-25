//! Temporary, in-memory LAN relay for the Slice 2 development proof only.
//! Run until Ctrl+C; no database, account, production service or game traffic.
use nostr_sdk::local_relay::LocalRelay;
use std::io::{self, Write};
use std::net::SocketAddrV4;

fn parse_bind(args: &[String]) -> Result<SocketAddrV4, &'static str> {
    let [flag, value] = args else {
        return Err("Usage: dev-relay --bind <RFC1918 IPv4:port>");
    };
    if flag != "--bind" {
        return Err("Usage: dev-relay --bind <RFC1918 IPv4:port>");
    }
    let bind: SocketAddrV4 = value
        .parse()
        .map_err(|_| "The bind must be an RFC1918 IPv4 literal and a port from 1 to 65535.")?;
    if !bind.ip().is_private() || bind.port() == 0 {
        return Err("The bind must be an RFC1918 IPv4 literal and a port from 1 to 65535.");
    }
    Ok(bind)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Validate before constructing or starting any listener. The relay builder
    // is already part of the locked SDK's dev-only `local-relay` feature.
    let bind =
        parse_bind(&std::env::args().skip(1).collect::<Vec<_>>()).map_err(io::Error::other)?;
    let relay = LocalRelay::builder()
        .addr((*bind.ip()).into())
        .port(bind.port())
        .build();
    relay.run().await?;
    println!("READY {}", relay.url().await);
    io::stdout().flush()?;
    std::future::pending::<()>().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    #[test]
    fn bind_is_required_and_no_other_arguments_are_accepted() {
        for values in [
            vec![],
            vec!["--bind"],
            vec!["192.168.1.20:7777"],
            vec!["--listen", "192.168.1.20:7777"],
            vec!["--bind", "192.168.1.20:7777", "extra"],
            vec!["--bind", "192.168.1.20:7777", "--bind", "10.0.0.1:7777"],
        ] {
            assert!(parse_bind(&args(&values)).is_err());
        }
    }

    #[test]
    fn rfc1918_ipv4_boundaries_and_nonzero_ports_are_accepted() {
        for ip in [
            "10.0.0.0",
            "10.255.255.255",
            "172.16.0.0",
            "172.31.255.255",
            "192.168.0.0",
            "192.168.255.255",
        ] {
            for port in [1, 7777, 65535] {
                let value = format!("{ip}:{port}");
                let bind = parse_bind(&args(&["--bind", &value])).unwrap();
                assert_eq!(bind.to_string(), value);
            }
        }
    }

    #[test]
    fn loopback_public_cgnat_link_local_ipv6_and_dns_binds_are_refused() {
        for value in [
            "127.0.0.1:7777",
            "127.255.255.255:7777",
            "0.0.0.0:7777",
            "8.8.8.8:7777",
            "100.64.0.1:7777",
            "100.127.255.255:7777",
            "169.254.1.2:7777",
            "9.255.255.255:7777",
            "11.0.0.0:7777",
            "172.15.255.255:7777",
            "172.32.0.0:7777",
            "192.167.255.255:7777",
            "192.169.0.0:7777",
            "255.255.255.255:7777",
            "224.0.0.1:7777",
            "[::1]:7777",
            "[::]:7777",
            "[fe80::1]:7777",
            "[fd00::1]:7777",
            "[::ffff:192.168.1.20]:7777",
            "localhost:7777",
            "host.local:7777",
            "192.168.001.20:7777",
        ] {
            assert!(parse_bind(&args(&["--bind", value])).is_err(), "{value}");
        }
    }

    #[test]
    fn missing_zero_overflow_and_malformed_ports_are_refused() {
        for value in [
            "192.168.1.20",
            "192.168.1.20:0",
            "192.168.1.20:65536",
            "192.168.1.20:-1",
            "192.168.1.20:1.5",
            "192.168.1.20:abc",
            "",
            "ws://192.168.1.20:7777",
            " 192.168.1.20:7777",
        ] {
            assert!(parse_bind(&args(&["--bind", value])).is_err(), "{value}");
        }
    }
}
