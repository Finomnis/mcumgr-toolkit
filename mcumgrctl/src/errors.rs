use miette::Diagnostic;
use thiserror::Error;

use mcumgr_toolkit::{
    Errno,
    client::{FirmwareUpdateError, MCUmgrClientError, UdpError, UsbSerialError},
    mcuboot::ImageParseError,
};

#[cfg(feature = "ble")]
use mcumgr_toolkit::client::BleError;

/// Possible CLI errors.
#[derive(Error, Debug, Diagnostic)]
pub enum CliError {
    #[error("Failed to list serial ports")]
    #[diagnostic(code(mcumgrctl::list_serial_ports_failed))]
    ListSerialPortsFailed(#[source] serialport::Error),
    #[error("Failed to open serial port")]
    #[diagnostic(code(mcumgrctl::open_serial_failed))]
    OpenSerialFailed(#[source] serialport::Error),
    #[error("No backend selected")]
    #[diagnostic(code(mcumgrctl::no_backend))]
    NoBackendSelected,
    // #[error("Setting the timeout failed")]
    // #[diagnostic(code(mcumgrctl::set_timeout_failed))]
    // SetTimeoutFailed(#[source] Box<dyn miette::Diagnostic + Send + Sync + 'static>),
    #[error("MCUmgr client error")]
    #[diagnostic(code(mcumgrctl::client_error))]
    MCUmgrClientError(#[from] MCUmgrClientError),
    #[error("Json encode failed")]
    #[diagnostic(code(mcumgrctl::json_encode))]
    JsonEncodeError(#[source] serde_json::Error),
    #[error("Shell command returned error exit code: {}", Errno::errno_to_string(*.0))]
    #[diagnostic(code(mcumgrctl::shell_exit_code))]
    ShellExitCode(i32),
    #[error("Failed to read the input data")]
    #[diagnostic(code(mcumgrctl::input))]
    InputReadFailed(#[source] std::io::Error),
    #[error("Failed to write the output data")]
    #[diagnostic(code(mcumgrctl::output))]
    OutputWriteFailed(#[source] std::io::Error),
    #[error("Unable to determine output file name")]
    #[diagnostic(code(mcumgrctl::destination_unknown))]
    DestinationFilenameUnknown,
    #[error("Failed to parse datetime string")]
    #[diagnostic(code(mcumgrctl::chrono_parse))]
    ChronoParseFailed(#[from] chrono::ParseError),
    #[error("Failed to open USB serial port")]
    #[diagnostic(code(mcumgrctl::usb_serial))]
    UsbSerialOpenFailed(#[from] UsbSerialError),
    #[cfg(feature = "ble")]
    #[error("Failed to connect to BLE device")]
    #[diagnostic(code(mcumgrctl::ble))]
    BleOpenFailed(#[from] BleError),
    #[error("Failed to open UDP socket")]
    #[diagnostic(code(mcumgrctl::udp))]
    UdpOpenFailed(#[from] UdpError),
    #[cfg(feature = "ethernet")]
    #[error(transparent)]
    #[diagnostic(transparent)]
    EthernetOpenFailed(#[from] mcumgr_toolkit::transport::ethernet::EthernetError),
    #[error(transparent)]
    #[diagnostic(transparent)]
    CustomBackendError(Box<dyn miette::Diagnostic + Send + Sync>),
    #[error("Failed to parse MCUboot image")]
    #[diagnostic(code(mcumgrctl::image_parse))]
    ImageParseFailed(#[from] ImageParseError),
    #[error(transparent)]
    #[diagnostic(transparent)]
    FirmwareUpdateFailed(#[from] FirmwareUpdateError),
}
