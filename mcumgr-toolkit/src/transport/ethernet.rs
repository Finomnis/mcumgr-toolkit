//! SMP over unicast Ethernet frames on a local link.
//!
//! The device must use the same EtherType as the client. Each SMP message
//! occupies one Ethernet frame and requires no IP configuration.

use std::{
    fmt,
    str::FromStr,
    thread,
    time::{Duration, Instant},
};

use miette::Diagnostic;
use pcap::{Active, Capture, Device, Linktype};
use thiserror::Error;

use super::{
    ReceiveError, SMP_HEADER_SIZE, SMP_TRANSFER_BUFFER_SIZE, SendError, SmpHeader, Transport,
};

const ETH_ALEN: usize = 6;

/// An Ethernet MAC address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MacAddress(
    /// The six address bytes, in transmission order.
    pub [u8; ETH_ALEN],
);

/// The error returned when parsing a [`MacAddress`] fails.
#[derive(Error, Debug, Diagnostic, Clone, PartialEq, Eq)]
#[error("Invalid MAC address '{0}', expected 'xx:xx:xx:xx:xx:xx'")]
#[diagnostic(code(mcumgr_toolkit::ethernet::invalid_mac_address))]
pub struct MacAddressParseError(String);

impl FromStr for MacAddress {
    type Err = MacAddressParseError;

    /// Parses six hex byte pairs separated by either `:` or `-`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || MacAddressParseError(s.to_string());

        let separator = if s.contains('-') { '-' } else { ':' };
        let mut parts = s.split(separator);

        let mut bytes = [0u8; ETH_ALEN];
        for byte in &mut bytes {
            let part = parts.next().ok_or_else(err)?;
            // from_str_radix alone would also accept a sign or a single digit
            if part.len() != 2 || !part.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(err());
            }
            *byte = u8::from_str_radix(part, 16).map_err(|_| err())?;
        }

        if parts.next().is_some() {
            return Err(err());
        }

        Ok(Self(bytes))
    }
}

impl fmt::Display for MacAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

const ETH_HEADER_SIZE: usize = 14;
const ETH_MTU: usize = 1500;

/// Failure to configure or open an Ethernet transport.
#[derive(Debug, Error, Diagnostic)]
pub enum EthernetError {
    /// The peer must have a nonzero individual address.
    #[error("Expected a nonzero unicast MAC address, got {0}")]
    InvalidMac(MacAddress),
    /// Values below 0x0600 are reserved for length fields.
    #[error("EtherType must be in 0x0600..=0xFFFF, got {0:#06x}")]
    InvalidEtherType(u16),
    /// The read timeout must be positive.
    #[error("Ethernet timeout must be greater than zero")]
    InvalidTimeout,
    /// The requested interface was not found.
    #[error("Unknown network interface '{0}'")]
    UnknownInterface(String),
    /// More than one adapter matched the name.
    #[error("Ambiguous interface '{0}', specify its GUID")]
    AmbiguousInterface(String),
    /// The interface has no usable hardware address.
    #[error("No Ethernet MAC address for interface '{0}'")]
    MissingMac(String),
    /// The interface does not provide Ethernet frames.
    #[error("Interface '{0}' does not provide Ethernet frames")]
    UnsupportedLink(String),
    /// Packet capture failed.
    #[error("Failed to open Ethernet capture on '{interface}'")]
    Capture {
        /// Name of the selected adapter.
        interface: String,
        /// Error reported by the packet capture library.
        #[source]
        source: pcap::Error,
    },
}

impl MacAddress {
    /// Whether this address identifies a single station.
    pub fn is_unicast(self) -> bool {
        self.0 != [0; ETH_ALEN] && self.0[0] & 1 == 0
    }
}

fn validate(mac: MacAddress, ethertype: u16, timeout: Duration) -> Result<(), EthernetError> {
    if !mac.is_unicast() {
        return Err(EthernetError::InvalidMac(mac));
    }
    if ethertype < 0x0600 {
        return Err(EthernetError::InvalidEtherType(ethertype));
    }
    if timeout.is_zero() {
        return Err(EthernetError::InvalidTimeout);
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn adapter_id(name: &str) -> &str {
    // Npcap uses \Device\NPF_{GUID}, whereas IP Helper returns {GUID}.
    name.rsplit('\\')
        .next()
        .unwrap_or(name)
        .trim_start_matches("NPF_")
        .trim_matches(['{', '}'])
}

fn find_interface(name: &str) -> Result<netdev::Interface, EthernetError> {
    let mut matches = netdev::get_interfaces().into_iter().filter(|iface| {
        #[cfg(windows)]
        {
            adapter_id(&iface.name).eq_ignore_ascii_case(adapter_id(name))
                || iface
                    .friendly_name
                    .as_deref()
                    .is_some_and(|alias| alias.eq_ignore_ascii_case(name))
        }
        #[cfg(not(windows))]
        {
            iface.name == name
        }
    });
    let iface = matches
        .next()
        .ok_or_else(|| EthernetError::UnknownInterface(name.into()))?;
    if matches.next().is_some() {
        return Err(EthernetError::AmbiguousInterface(name.into()));
    }
    Ok(iface)
}

fn open_capture(iface: &netdev::Interface, filter: &str) -> Result<Capture<Active>, EthernetError> {
    let error = |source| EthernetError::Capture {
        interface: iface.name.clone(),
        source,
    };
    let device = Device::list()
        .map_err(error)?
        .into_iter()
        .find(|device| {
            #[cfg(windows)]
            {
                adapter_id(&device.name).eq_ignore_ascii_case(adapter_id(&iface.name))
            }
            #[cfg(not(windows))]
            {
                device.name == iface.name
            }
        })
        .ok_or_else(|| EthernetError::UnknownInterface(iface.name.clone()))?;
    let mut capture = Capture::from_device(device)
        .and_then(|capture| {
            capture
                .promisc(false)
                .immediate_mode(true)
                .timeout(1)
                .open()
        })
        .map_err(error)?;
    if capture.get_datalink() != Linktype::ETHERNET {
        return Err(EthernetError::UnsupportedLink(iface.name.clone()));
    }
    capture.filter(filter, true).map_err(error)?;
    capture.setnonblock().map_err(error)
}

struct Link {
    local: MacAddress,
    remote: MacAddress,
    ethertype: u16,
    mtu: usize,
}

impl Link {
    fn filter(&self) -> String {
        format!(
            "ether proto {:#06x} and ether src {} and ether dst {}",
            self.ethertype, self.remote, self.local
        )
    }

    fn write_frame(
        &self,
        buffer: &mut Vec<u8>,
        header: [u8; SMP_HEADER_SIZE],
        data: &[u8],
    ) -> Result<(), SendError> {
        if data.len() > self.mtu - SMP_HEADER_SIZE {
            return Err(SendError::DataTooBig);
        }
        buffer.clear();
        buffer.extend_from_slice(&self.remote.0);
        buffer.extend_from_slice(&self.local.0);
        buffer.extend_from_slice(&self.ethertype.to_be_bytes());
        buffer.extend_from_slice(&header);
        buffer.extend_from_slice(data);
        Ok(())
    }

    fn extract<'a>(&self, frame: &'a [u8]) -> Result<Option<&'a [u8]>, ReceiveError> {
        let Some((header, payload)) = frame.split_at_checked(ETH_HEADER_SIZE) else {
            return Ok(None);
        };
        if header[..6] != self.local.0
            || header[6..12] != self.remote.0
            || header[12..] != self.ethertype.to_be_bytes()
        {
            return Ok(None);
        }
        let header = payload
            .first_chunk::<SMP_HEADER_SIZE>()
            .ok_or(ReceiveError::UnexpectedResponse)?;
        let len = SMP_HEADER_SIZE + usize::from(SmpHeader::from_bytes(*header).data_length);
        // Ethernet may pad short frames to 60 bytes. Only the declared SMP
        // message belongs in the shared transport's strict length check.
        let smp = payload.get(..len).ok_or(ReceiveError::UnexpectedResponse)?;
        if len > self.mtu {
            return Err(ReceiveError::FrameTooBig);
        }
        Ok(Some(smp))
    }
}

/// Transport for a single peer on a raw Ethernet link.
pub struct EthernetTransport {
    capture: Capture<Active>,
    link: Link,
    timeout: Duration,
    sent_at: Instant,
    send_buffer: Vec<u8>,
}

impl EthernetTransport {
    /// Opens a local interface and selects a remote unicast MAC address.
    ///
    /// On Windows, use the adapter's friendly name or GUID. The EtherType
    /// must match the device's `CONFIG_MCUMGR_TRANSPORT_ETHERNET_ETHERTYPE`.
    pub fn new(
        iface: &str,
        mac: MacAddress,
        ethertype: u16,
        timeout: Duration,
    ) -> Result<Self, EthernetError> {
        validate(mac, ethertype, timeout)?;
        let interface = find_interface(iface)?;
        let local = interface
            .mac_addr
            .map(|addr| MacAddress(addr.octets()))
            .filter(|addr| addr.is_unicast())
            .ok_or_else(|| EthernetError::MissingMac(iface.into()))?;
        let mtu = interface
            .mtu
            .map_or(ETH_MTU, |mtu| (mtu as usize).min(ETH_MTU));
        if mtu < SMP_HEADER_SIZE {
            return Err(EthernetError::UnsupportedLink(iface.into()));
        }
        let link = Link {
            local,
            remote: mac,
            ethertype,
            mtu,
        };
        let capture = open_capture(&interface, &link.filter())?;
        Ok(Self {
            capture,
            link,
            timeout,
            sent_at: Instant::now(),
            send_buffer: Vec::with_capacity(ETH_HEADER_SIZE + mtu),
        })
    }
}

// The shared SMP layer can read again after a mismatched sequence number.
// Use the original send time so unrelated traffic cannot extend the deadline.
fn receive_until(
    sent_at: Instant,
    timeout: Duration,
    mut read: impl FnMut() -> Result<Option<usize>, ReceiveError>,
) -> Result<usize, ReceiveError> {
    loop {
        if sent_at.elapsed() >= timeout {
            return Err(ReceiveError::Timeout);
        }
        if let Some(len) = read()? {
            return Ok(len);
        }
        thread::sleep(
            timeout
                .saturating_sub(sent_at.elapsed())
                .min(Duration::from_millis(1)),
        );
    }
}

impl Transport for EthernetTransport {
    fn send_raw_frame(
        &mut self,
        header: [u8; SMP_HEADER_SIZE],
        data: &[u8],
    ) -> Result<(), SendError> {
        self.link.write_frame(&mut self.send_buffer, header, data)?;
        self.sent_at = Instant::now();
        self.capture
            .sendpacket(self.send_buffer.as_slice())
            .map_err(|error| SendError::TransportError(error.into()))
    }

    fn recv_raw_frame<'a>(
        &mut self,
        buffer: &'a mut [u8; SMP_TRANSFER_BUFFER_SIZE],
    ) -> Result<&'a [u8], ReceiveError> {
        let len = receive_until(self.sent_at, self.timeout, || {
            let packet = match self.capture.next_packet() {
                Ok(packet) => packet,
                Err(pcap::Error::TimeoutExpired) => return Ok(None),
                Err(error) => return Err(ReceiveError::TransportError(error.into())),
            };
            let Some(frame) = self.link.extract(packet.data)? else {
                return Ok(None);
            };
            buffer[..frame.len()].copy_from_slice(frame);
            Ok(Some(frame.len()))
        })?;
        Ok(&buffer[..len])
    }

    fn set_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if timeout.is_zero() {
            return Err(EthernetError::InvalidTimeout.into());
        }
        self.timeout = timeout;
        Ok(())
    }

    fn max_smp_frame_size(&self) -> usize {
        self.link.mtu
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const DEVICE: MacAddress = MacAddress([2, 0, 0, 0, 0, 1]);
    const HOST: MacAddress = MacAddress([2, 0, 0, 0, 0, 2]);
    const LINK: Link = Link {
        local: HOST,
        remote: DEVICE,
        ethertype: 0x88b6,
        mtu: ETH_MTU,
    };

    fn response() -> Vec<u8> {
        let mut frame = HOST.0.to_vec();
        frame.extend_from_slice(&DEVICE.0);
        frame.extend_from_slice(&[0x88, 0xb6, 9, 0, 0, 3, 0, 0, 42, 0, 1, 2, 3]);
        frame
    }

    #[test]
    fn validates_before_opening_adapter() {
        let timeout = Duration::from_secs(1);
        for address in [[0; 6], [0xff; 6], [1, 0, 0, 0, 0, 1]] {
            assert!(matches!(
                EthernetTransport::new("", MacAddress(address), 0x88b5, timeout),
                Err(EthernetError::InvalidMac(_))
            ));
        }
        assert!(validate(DEVICE, 0x05ff, timeout).is_err());
        assert!(validate(DEVICE, 0x0600, timeout).is_ok());
        assert!(validate(DEVICE, 0xffff, timeout).is_ok());
        assert!(validate(DEVICE, 0x88b5, Duration::ZERO).is_err());
    }

    #[test]
    fn frame_layout_and_limits() {
        let mut frame = Vec::new();
        LINK.write_frame(&mut frame, [0; 8], &[1, 2]).unwrap();
        assert_eq!(frame[..6], DEVICE.0);
        assert_eq!(frame[6..12], HOST.0);
        assert_eq!(frame[12..14], [0x88, 0xb6]);
        assert_eq!(frame[14..22], [0; 8]);
        assert_eq!(frame[22..], [1, 2]);
        for mtu in [128, ETH_MTU] {
            let link = Link { mtu, ..LINK };
            link.write_frame(&mut frame, [0; 8], &vec![0; mtu - 8])
                .unwrap();
            assert_eq!(frame.len(), ETH_HEADER_SIZE + mtu);
            assert!(matches!(
                link.write_frame(&mut frame, [0; 8], &vec![0; mtu - 7]),
                Err(SendError::DataTooBig)
            ));
        }
    }

    #[test]
    fn accepts_exact_and_padded_frames() {
        let mut frame = response();
        let expected = frame[14..].to_vec();
        assert_eq!(LINK.extract(&frame).unwrap(), Some(expected.as_slice()));
        frame.resize(60, 0);
        assert_eq!(LINK.extract(&frame).unwrap(), Some(expected.as_slice()));
    }

    #[test]
    fn rejects_truncated_frames() {
        let frame = response();
        for len in ETH_HEADER_SIZE..frame.len() {
            assert!(matches!(
                LINK.extract(&frame[..len]),
                Err(ReceiveError::UnexpectedResponse)
            ));
        }
    }

    #[test]
    fn ignores_unrelated_frames() {
        let frame = response();
        let capture = Capture::dead(Linktype::ETHERNET).unwrap();
        let filter = capture.compile(&LINK.filter(), true).unwrap();
        assert!(filter.filter(&frame));
        assert_eq!(LINK.extract(&frame[..13]).unwrap(), None);
        for index in [0, 6, 12] {
            let mut other = frame.clone();
            other[index] ^= 1;
            assert!(!filter.filter(&other));
            assert_eq!(LINK.extract(&other).unwrap(), None);
        }
    }

    #[test]
    fn timeout_with_or_without_unrelated_traffic() {
        let mut other = response();
        other[6] ^= 1;
        for traffic in [false, true] {
            let result = receive_until(Instant::now(), Duration::from_millis(5), || {
                if traffic {
                    Ok(LINK.extract(&other)?.map(<[u8]>::len))
                } else {
                    Ok(None)
                }
            });
            assert!(matches!(result, Err(ReceiveError::Timeout)));
        }
    }

    #[test]
    fn npcap_adapter_guid() {
        assert_eq!(adapter_id(r"\Device\NPF_{1234}"), adapter_id("{1234}"));
    }

    #[test]
    fn parse_valid() {
        let expected = MacAddress([0x00, 0x1a, 0x2B, 0x3c, 0x4D, 0xff]);
        assert_eq!("00:1a:2B:3c:4D:ff".parse(), Ok(expected));
        assert_eq!("00-1a-2B-3c-4D-ff".parse(), Ok(expected));
    }

    #[test]
    fn parse_invalid() {
        for s in [
            "",
            "00:11:22:33:44",
            "00:11:22:33:44:55:66",
            "0:1:2:3:4:5",
            "+0:11:22:33:44:55",
            "00:11:22:33:44:5g",
            "00:11-22:33:44:55",
            "001122334455",
            "00:11:22:33:44:55:",
        ] {
            assert!(s.parse::<MacAddress>().is_err(), "{s:?}");
        }
    }

    #[test]
    fn display() {
        let mac = MacAddress([0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0xff]);
        assert_eq!(mac.to_string(), "00:1a:2b:3c:4d:ff");
    }

    proptest! {
        #[test]
        fn display_parse_roundtrip(bytes: [u8; ETH_ALEN]) {
            let mac = MacAddress(bytes);
            prop_assert_eq!(mac.to_string().parse(), Ok(mac));
        }
    }
}
