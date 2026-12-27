use std::net::ToSocketAddrs;

use clap::{ArgGroup, Args, Parser};
use miette::IntoDiagnostic;

#[cfg(feature = "ble")]
use mcumgr_toolkit::transport::ble::BleIdentifier;

#[cfg(feature = "ethernet")]
use mcumgr_toolkit::transport::ethernet::MacAddress;

use crate::groups::Group;

const DEFAULT_SMP_UDP_PORT: u16 = 1337;

#[cfg(feature = "ethernet")]
fn parse_ethertype(value: &str) -> Result<u16, String> {
    let parsed = match value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        Some(hex) => u16::from_str_radix(hex, 16),
        None => value.parse(),
    };
    match parsed {
        Ok(value @ 0x0600..=0xffff) => Ok(value),
        _ => Err("expected an EtherType in 0x0600..=0xffff (decimal or 0x-prefixed hex)".into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SocketAddrs(pub Vec<std::net::SocketAddr>);

fn parse_udp_addrs(s: &str) -> miette::Result<SocketAddrs> {
    let addrs: Vec<std::net::SocketAddr> = match s.to_socket_addrs() {
        Ok(iter) => iter.collect(),
        Err(err) if err.kind() == std::io::ErrorKind::InvalidInput => (s, DEFAULT_SMP_UDP_PORT)
            .to_socket_addrs()
            .into_diagnostic()?
            .collect(),
        Err(err) => return Err(err).into_diagnostic(),
    };

    if addrs.is_empty() {
        miette::bail!("Failed to resolve address");
    }

    Ok(SocketAddrs(addrs))
}

/// Settings relevant for all backends
#[derive(Debug, Args)]
pub struct CommonArgs {
    /// Hide progress bar for data transfer commands
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Increase the verbosity of some commands
    #[arg(long, global = true)]
    pub verbose: bool,

    /// Print command results as JSON, if possible
    #[arg(long, global = true)]
    pub json: bool,

    /// Communication timeout (in ms)
    #[arg(short, long, global = true, default_value_t = mcumgr_toolkit::DEFAULT_TIMEOUT_MS)]
    pub timeout: u64,

    /// Retry count
    #[arg(long, global = true, default_value_t = mcumgr_toolkit::DEFAULT_RETRIES)]
    pub retries: u8,

    /// SMP frame size limit (in bytes)
    ///
    /// If unset, try to fetch frame size from device.
    /// If that also fails, use default frame size.
    #[arg(long, global = true, verbatim_doc_comment)]
    pub smp_frame_size: Option<usize>,
}

/// Command line client for Zephyr's MCUmgr SMP protocol
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
#[command(disable_help_subcommand = true)]
#[command(group(
    ArgGroup::new("transport")
        .multiple(false)
))]
#[command(group(
    ArgGroup::new("serial_transport")
        .args(["serial", "usb_serial"])
        .multiple(true)
))]
pub struct App<CustomBackendArgs: clap::Args> {
    /// Use the given serial port as backend
    ///
    /// If no argument provided, list all available ports and exit.
    #[arg(short, long, verbatim_doc_comment, group="transport", num_args = 0..=1, default_missing_value = "")]
    pub serial: Option<String>,

    /// Use the given usb serial port as backend
    ///
    /// Must contain a regex that matches `vid:pid` or `vid:pid:iface`.
    /// If no argument provided, list all available ports and exit.
    #[arg(short, long, verbatim_doc_comment, group="transport", num_args = 0..=1, default_missing_value = "")]
    pub usb_serial: Option<String>,

    /// Serial port baud rate
    #[arg(short, long, default_value_t = 115200, requires = "serial_transport")]
    pub baud: u32,

    /// Use raw serial mode
    ///
    /// Requires the device to also be configured in raw mode.
    /// Only suitable for reliable connections like USB CDC ACM.
    #[arg(long, verbatim_doc_comment, requires = "serial_transport")]
    pub raw: bool,

    /// Use the given UDP endpoint as backend
    ///
    /// Accepts a hostname or IP address with an optional port.
    /// Port defaults to 1337 if omitted (e.g. "mydevice.local" or "192.168.1.1:1337").
    #[arg(long, verbatim_doc_comment, group="transport", value_parser = parse_udp_addrs, value_name = "ADDR")]
    pub udp: Option<SocketAddrs>,

    /// Use raw Ethernet to reach the given unicast MAC address
    #[cfg(feature = "ethernet")]
    #[arg(long, group = "transport", requires_all = ["iface", "ethertype"], value_name = "MAC")]
    pub ethernet: Option<MacAddress>,

    /// Local interface name or, on Windows, adapter name or GUID
    #[cfg(feature = "ethernet")]
    #[arg(long, requires = "ethernet", value_name = "IFACE")]
    pub iface: Option<String>,

    /// EtherType configured on the device (decimal or 0x-prefixed hex)
    #[cfg(feature = "ethernet")]
    #[arg(long, requires = "ethernet", value_parser = parse_ethertype, value_name = "VALUE")]
    pub ethertype: Option<u16>,

    /// Use the given BLE device as backend
    ///
    /// Accepts an OS dependent BLE device identifier.
    /// If no argument provided, list all available BLE devices and exit.
    #[cfg(feature = "ble")]
    #[arg(long, verbatim_doc_comment, group="transport", num_args = 0..=1, default_missing_value = None, value_name = BleIdentifier::help_name())]
    pub ble: Option<Option<BleIdentifier>>,

    /// Settings that customize runtime behaviour
    #[command(flatten)]
    pub common: CommonArgs,

    /// Arguments for custom backends
    #[command(flatten)]
    pub custom_backends: CustomBackendArgs,

    /// Command group
    ///
    /// If missing, run a connection test
    #[command(subcommand)]
    pub group: Option<Group>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn generates_valid_man_page() {
        let man = clap_mangen::Man::new(App::<()>::command());

        let mut buffer = vec![];
        man.render(&mut buffer).unwrap();
    }

    #[test]
    fn check_cli() {
        App::<()>::command().debug_assert();
    }

    #[cfg(feature = "ethernet")]
    #[test]
    fn ethernet_arguments() {
        let args = [
            "test",
            "--ethernet",
            "02:00:00:00:00:01",
            "--iface",
            "eth0",
            "--ethertype",
            "0x88b5",
        ];
        let cli = App::<()>::try_parse_from(args).unwrap();
        assert_eq!(cli.ethertype, Some(0x88b5));
        assert_eq!(cli.iface.as_deref(), Some("eth0"));
        assert!(App::<()>::try_parse_from(&args[..5]).is_err());
        assert!(App::<()>::try_parse_from(args[..3].iter().chain(&args[5..])).is_err());
        assert!(App::<()>::try_parse_from(["test", "--iface", "eth0"]).is_err());
        assert!(App::<()>::try_parse_from(["test", "--ethertype", "0x88b5"]).is_err());
        assert!(App::<()>::try_parse_from(args.into_iter().chain(["--udp", "127.0.0.1"])).is_err());
        let help = App::<()>::command().render_long_help().to_string();
        for flag in ["--ethernet", "--iface", "--ethertype"] {
            assert!(help.contains(flag));
        }
    }

    #[cfg(not(feature = "ethernet"))]
    #[test]
    fn no_ethernet_arguments_without_feature() {
        let help = App::<()>::command().render_long_help().to_string();
        for flag in ["--ethernet", "--iface", "--ethertype"] {
            assert!(!help.contains(flag));
        }
    }

    #[cfg(feature = "ethernet")]
    #[test]
    fn ethertype_range() {
        assert_eq!(parse_ethertype("1536"), Ok(0x0600));
        assert_eq!(parse_ethertype("0XFFFF"), Ok(0xffff));
        for value in ["0x05ff", "65536", "0x", "invalid"] {
            assert!(parse_ethertype(value).is_err());
        }
    }
}
