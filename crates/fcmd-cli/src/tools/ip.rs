//! `fcmd ip`：IP 地址解析、子网计算与格式校验。
//!
//! 只使用标准库 `std::net`，按 IPv4 / IPv6 的固定网段位运算判定属性；
//! `private` 对 IPv4 指 RFC 1918 私网，对 IPv6 指 ULA（`fc00::/7`），不含回环与链路本地。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "ip";

#[derive(Debug, Args)]
pub struct IpArgs {
    #[command(subcommand)]
    pub command: IpCommand,
}

#[derive(Debug, Subcommand)]
pub enum IpCommand {
    /// 解析 IP 地址并输出版本与属性
    Parse {
        /// IPv4 或 IPv6 地址
        #[arg(value_name = "IP")]
        ip: String,
    },
    /// 计算子网信息（按前缀长度归整网络地址）
    Subnet {
        /// IPv4 或 IPv6 地址
        #[arg(value_name = "IP")]
        ip: String,
        /// 前缀长度：IPv4 为 0..=32，IPv6 为 0..=128
        #[arg(value_name = "PREFIX")]
        prefix: String,
    },
    /// 校验 IP 地址格式是否有效
    Validate {
        /// 待校验的地址字符串
        #[arg(value_name = "IP")]
        ip: String,
    },
}

#[derive(Debug, Serialize)]
struct ParseReport {
    action: &'static str,
    ip: String,
    version: u8,
    is_private: bool,
    is_loopback: bool,
    is_multicast: bool,
    is_link_local: bool,
    compressed: String,
    exploded: String,
}

#[derive(Debug, Serialize)]
struct SubnetReport {
    action: &'static str,
    ip: String,
    prefix: u8,
    network: String,
    netmask: String,
    broadcast: Option<String>,
    prefixlen: u8,
    num_addresses: String,
    host_range: String,
}

pub fn run(ctx: &Ctx, args: &IpArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        IpCommand::Parse { ip } => {
            let report = parse_report(ip)?;
            if printer.is_json() {
                printer.data(&report);
            } else {
                printer.line(format!("version: {}", report.version));
                printer.line(format!("is_private: {}", report.is_private));
                printer.line(format!("is_loopback: {}", report.is_loopback));
                printer.line(format!("is_multicast: {}", report.is_multicast));
                printer.line(format!("is_link_local: {}", report.is_link_local));
                printer.line(format!("compressed: {}", report.compressed));
                printer.line(format!("exploded: {}", report.exploded));
            }
        }
        IpCommand::Subnet { ip, prefix } => {
            let report = subnet_report(ip, prefix)?;
            if printer.is_json() {
                printer.data(&report);
            } else {
                printer.line(format!("network: {}", report.network));
                printer.line(format!("netmask: {}", report.netmask));
                match &report.broadcast {
                    Some(value) => printer.line(format!("broadcast: {value}")),
                    None => printer.line("broadcast: null"),
                }
                printer.line(format!("prefixlen: {}", report.prefixlen));
                printer.line(format!("num_addresses: {}", report.num_addresses));
                printer.line(format!("host_range: {}", report.host_range));
            }
        }
        IpCommand::Validate { ip } => {
            let valid = parse_ip(ip).is_ok();
            if printer.is_json() {
                printer.data(&serde_json::json!({
                    "action": "validate",
                    "ip": ip,
                    "valid": valid,
                }));
            } else if valid {
                printer.line(format!("有效: {ip}"));
            } else {
                printer.line(format!("无效: {ip}"));
            }
        }
    }

    Ok(())
}

fn parse_ip(raw: &str) -> Result<IpAddr, FcmdError> {
    raw.parse::<IpAddr>().map_err(|_| invalid_ip(raw))
}

fn invalid_ip(raw: &str) -> FcmdError {
    FcmdError::data(format!("无效的 IP 地址: {raw}"))
        .with_code("ip.invalid-ip")
        .with_hint("IPv4 示例 192.168.1.10，IPv6 示例 2001:db8::1")
}

fn invalid_prefix(raw: &str, max: u8) -> FcmdError {
    FcmdError::data(format!("无效的前缀长度: {raw}（范围 0..={max}）"))
        .with_code("ip.invalid-prefix")
        .with_hint(format!("传入 0 到 {max} 之间的十进制整数"))
}

fn parse_report(raw: &str) -> Result<ParseReport, FcmdError> {
    let addr = parse_ip(raw)?;
    let (version, is_private, is_loopback, is_multicast, is_link_local, compressed, exploded) =
        match addr {
            IpAddr::V4(addr) => {
                let octets = addr.octets();
                let private = octets[0] == 10
                    || (octets[0] == 172 && (16..=31).contains(&octets[1]))
                    || (octets[0] == 192 && octets[1] == 168);
                let loopback = octets[0] == 127;
                let multicast = (224..=239).contains(&octets[0]);
                let link_local = octets[0] == 169 && octets[1] == 254;
                let text = addr.to_string();
                (
                    4,
                    private,
                    loopback,
                    multicast,
                    link_local,
                    text.clone(),
                    text,
                )
            }
            IpAddr::V6(addr) => {
                let first = addr.segments()[0];
                let private = (first & 0xfe00) == 0xfc00;
                let loopback = addr == Ipv6Addr::LOCALHOST;
                let multicast = (first & 0xff00) == 0xff00;
                let link_local = (first & 0xffc0) == 0xfe80;
                let exploded = addr
                    .segments()
                    .iter()
                    .map(|segment| format!("{segment:04x}"))
                    .collect::<Vec<_>>()
                    .join(":");
                (
                    6,
                    private,
                    loopback,
                    multicast,
                    link_local,
                    addr.to_string(),
                    exploded,
                )
            }
        };

    Ok(ParseReport {
        action: "parse",
        ip: raw.to_string(),
        version,
        is_private,
        is_loopback,
        is_multicast,
        is_link_local,
        compressed,
        exploded,
    })
}

fn subnet_report(raw: &str, raw_prefix: &str) -> Result<SubnetReport, FcmdError> {
    let addr = parse_ip(raw)?;
    let max = match addr {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    };
    if raw_prefix.is_empty() || !raw_prefix.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_prefix(raw_prefix, max));
    }
    let prefix: u16 = raw_prefix
        .parse()
        .map_err(|_| invalid_prefix(raw_prefix, max))?;
    if prefix > u16::from(max) {
        return Err(invalid_prefix(raw_prefix, max));
    }
    let prefix = prefix as u8;

    let (network, netmask, broadcast, num_addresses, host_range) = match addr {
        IpAddr::V4(addr) => subnet_v4(addr, prefix),
        IpAddr::V6(addr) => subnet_v6(addr, prefix),
    };

    Ok(SubnetReport {
        action: "subnet",
        ip: raw.to_string(),
        prefix,
        network,
        netmask,
        broadcast,
        prefixlen: prefix,
        num_addresses,
        host_range,
    })
}

fn subnet_v4(addr: Ipv4Addr, prefix: u8) -> (String, String, Option<String>, String, String) {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    };
    let network = u32::from(addr) & mask;
    let last = network | !mask;
    let num_addresses = 1_u64 << (32 - u32::from(prefix));

    let network_addr = Ipv4Addr::from(network);
    let last_addr = Ipv4Addr::from(last);
    let host_range = if num_addresses == 1 {
        network_addr.to_string()
    } else if num_addresses == 2 {
        format!("{network_addr} - {last_addr}")
    } else {
        let first_host = Ipv4Addr::from(network + 1);
        let last_host = Ipv4Addr::from(last - 1);
        if first_host == last_host {
            first_host.to_string()
        } else {
            format!("{first_host} - {last_host}")
        }
    };

    (
        network_addr.to_string(),
        Ipv4Addr::from(mask).to_string(),
        Some(last_addr.to_string()),
        num_addresses.to_string(),
        host_range,
    )
}

fn subnet_v6(addr: Ipv6Addr, prefix: u8) -> (String, String, Option<String>, String, String) {
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - u32::from(prefix))
    };
    let network = u128::from(addr) & mask;
    let last = network | !mask;
    let num_addresses = if prefix == 0 {
        // 2^128 放不进 u128，直接给出十进制展开。
        "340282366920938463463374607431768211456".to_string()
    } else {
        (1_u128 << (128 - u32::from(prefix))).to_string()
    };

    let network_addr = Ipv6Addr::from(network);
    let last_addr = Ipv6Addr::from(last);
    let host_range = if prefix == 128 {
        network_addr.to_string()
    } else if prefix == 127 {
        format!("{network_addr} - {last_addr}")
    } else {
        let first_host = Ipv6Addr::from(network + 1);
        let last_host = Ipv6Addr::from(last - 1);
        if first_host == last_host {
            first_host.to_string()
        } else {
            format!("{first_host} - {last_host}")
        }
    };

    (
        network_addr.to_string(),
        Ipv6Addr::from(mask).to_string(),
        None,
        num_addresses,
        host_range,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ipv4_attributes() {
        let report = parse_report("192.168.1.10").unwrap();
        assert_eq!(report.version, 4);
        assert!(report.is_private);
        assert!(!report.is_loopback);
        assert!(!report.is_multicast);
        assert!(!report.is_link_local);
        assert_eq!(report.compressed, "192.168.1.10");
        assert_eq!(report.exploded, "192.168.1.10");

        let loopback = parse_report("127.0.0.1").unwrap();
        assert!(loopback.is_loopback);
        assert!(!loopback.is_private);

        let link_local = parse_report("169.254.1.1").unwrap();
        assert!(link_local.is_link_local);
        let multicast = parse_report("224.0.0.1").unwrap();
        assert!(multicast.is_multicast);
    }

    #[test]
    fn parse_ipv6_compressed_exploded_and_flags() {
        let report = parse_report("2001:0db8:0000:0000:0000:0000:0000:0001").unwrap();
        assert_eq!(report.version, 6);
        assert_eq!(report.compressed, "2001:db8::1");
        assert_eq!(report.exploded, "2001:0db8:0000:0000:0000:0000:0000:0001");
        assert!(!report.is_private);
        assert!(!report.is_loopback);

        assert!(parse_report("::1").unwrap().is_loopback);
        assert!(parse_report("fc00::1").unwrap().is_private);
        assert!(parse_report("fe80::1").unwrap().is_link_local);
        assert!(parse_report("ff02::1").unwrap().is_multicast);
    }

    #[test]
    fn subnet_ipv4_24() {
        let report = subnet_report("192.168.1.10", "24").unwrap();
        assert_eq!(report.prefix, 24);
        assert_eq!(report.network, "192.168.1.0");
        assert_eq!(report.netmask, "255.255.255.0");
        assert_eq!(report.broadcast.as_deref(), Some("192.168.1.255"));
        assert_eq!(report.prefixlen, 24);
        assert_eq!(report.num_addresses, "256");
        assert_eq!(report.host_range, "192.168.1.1 - 192.168.1.254");
    }

    #[test]
    fn subnet_ipv4_31_and_32() {
        let point_to_point = subnet_report("192.168.1.1", "31").unwrap();
        assert_eq!(point_to_point.network, "192.168.1.0");
        assert_eq!(point_to_point.broadcast.as_deref(), Some("192.168.1.1"));
        assert_eq!(point_to_point.num_addresses, "2");
        assert_eq!(point_to_point.host_range, "192.168.1.0 - 192.168.1.1");

        let single = subnet_report("192.168.1.1", "32").unwrap();
        assert_eq!(single.network, "192.168.1.1");
        assert_eq!(single.broadcast.as_deref(), Some("192.168.1.1"));
        assert_eq!(single.num_addresses, "1");
        assert_eq!(single.host_range, "192.168.1.1");
    }

    #[test]
    fn subnet_ipv6_64_and_zero_prefix() {
        let report = subnet_report("2001:db8::1", "64").unwrap();
        assert_eq!(report.network, "2001:db8::");
        assert_eq!(report.netmask, "ffff:ffff:ffff:ffff::");
        assert_eq!(report.broadcast, None);
        assert_eq!(report.num_addresses, "18446744073709551616");
        assert_eq!(
            report.host_range,
            "2001:db8::1 - 2001:db8::ffff:ffff:ffff:fffe"
        );

        let all = subnet_report("2001:db8::1", "0").unwrap();
        assert_eq!(all.network, "::");
        assert_eq!(all.netmask, "::");
        assert_eq!(all.num_addresses, "340282366920938463463374607431768211456");
        assert_eq!(
            all.host_range,
            "::1 - ffff:ffff:ffff:ffff:ffff:ffff:ffff:fffe"
        );
    }

    #[test]
    fn invalid_ip_and_prefix_are_data_errors() {
        let bad_ip = subnet_report("999.1.1.1", "24").unwrap_err();
        assert_eq!(bad_ip.kind(), "data");
        assert_eq!(bad_ip.code(), Some("ip.invalid-ip"));

        let bad_prefix = subnet_report("192.168.1.1", "33").unwrap_err();
        assert_eq!(bad_prefix.kind(), "data");
        assert_eq!(bad_prefix.code(), Some("ip.invalid-prefix"));

        let bad_ipv6_prefix = subnet_report("2001:db8::1", "129").unwrap_err();
        assert_eq!(bad_ipv6_prefix.code(), Some("ip.invalid-prefix"));
    }
}
