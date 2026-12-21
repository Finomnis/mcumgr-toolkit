use std::net::ToSocketAddrs;

use clap::{ArgGroup, Args, Parser};
use miette::IntoDiagnostic;

#[cfg(feature = "ble")]
use mcumgr_toolkit::transport::ble::BleIdentifier;

use crate::groups::Group;

const DEFAULT_SMP_UDP_PORT: u16 = 1337;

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

    /// Print progress messages as JSON lines to stdout instead of a progress bar
    #[arg(long, global = true, requires = "json")]
    pub json_progress: bool,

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
    use clap::{CommandFactory, error::ErrorKind};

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

    #[test]
    fn json_progress_requires_json() {
        let err = App::<()>::try_parse_from(["mcumgrctl", "--json-progress"]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::MissingRequiredArgument);

        App::<()>::try_parse_from(["mcumgrctl", "--json", "--json-progress"]).unwrap();
    }
}
