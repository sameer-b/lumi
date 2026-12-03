//! USB-serial connection and core lifecycle for Lumi's rev C panels.

use lumi_protocol::{
    COMMAND_BYTES, brightness_byte, command_packet, hello_packet, orientation_options_packet,
};
use serialport::{ClearBuffer, FlowControl, SerialPort};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const HELLO_RETRIES: usize = 5;
const SERIAL_TIMEOUT: Duration = Duration::from_secs(1);

pub trait PanelIo: Read + Write + Send {
    /// Discard pending input bytes before a protocol handshake.
    ///
    /// # Errors
    /// Returns an I/O error when the transport cannot clear its input buffer.
    fn clear_input(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// Wait for queued output bytes to finish transmitting.
    ///
    /// # Errors
    /// Returns an I/O error when output flushing fails.
    fn flush_output(&mut self) -> io::Result<()> {
        self.flush()
    }
}

pub struct SerialPanelIo {
    port: Box<dyn SerialPort>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerialDeviceInfo {
    pub path: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub serial_number: Option<String>,
    pub product: Option<String>,
}

/// Enumerate serial ports and USB identities without opening or waking devices.
///
/// # Errors
/// Returns an I/O error when the platform cannot enumerate serial ports.
pub fn enumerate_serial_devices() -> io::Result<Vec<SerialDeviceInfo>> {
    serialport::available_ports()
        .map(|ports| {
            ports
                .into_iter()
                .map(|port| {
                    let (vendor_id, product_id, serial_number, product) = match port.port_type {
                        serialport::SerialPortType::UsbPort(info) => (
                            Some(info.vid),
                            Some(info.pid),
                            info.serial_number,
                            info.product,
                        ),
                        _ => (None, None, None, None),
                    };
                    SerialDeviceInfo {
                        path: port.port_name,
                        vendor_id,
                        product_id,
                        serial_number,
                        product,
                    }
                })
                .collect()
        })
        .map_err(|error| io::Error::other(error.to_string()))
}

/// Find an already-awake supported rev C panel using the Python driver's IDs.
///
/// # Errors
/// Returns an I/O error when serial ports cannot be enumerated.
pub fn find_awake_panel() -> io::Result<Option<String>> {
    Ok(enumerate_serial_devices()?
        .into_iter()
        .find(is_awake_panel)
        .map(|port| port.path))
}

fn is_awake_panel(port: &SerialDeviceInfo) -> bool {
    port.serial_number.as_deref() == Some("20080411")
        || matches!(
            (port.vendor_id, port.product_id),
            (Some(0x0525), Some(0xA4A7)) | (Some(0x1D6B), Some(0x0121 | 0x0106))
        )
}

/// Wake a dormant WCH USB monitor and poll for its awake interface.
///
/// # Errors
/// Returns an I/O error if port enumeration fails. Individual wake-port open
/// failures are ignored like the Python driver.
pub fn wake_and_find_panel() -> io::Result<Option<String>> {
    if let Some(path) = find_awake_panel()? {
        return Ok(Some(path));
    }
    let ports = enumerate_serial_devices()?;
    let dormant = ports.into_iter().find(|port| {
        (port.vendor_id == Some(0x1A86) && port.product_id == Some(0xCA21))
            || port
                .product
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("usbmonitor"))
    });
    let Some(dormant) = dormant else {
        return Ok(None);
    };
    for _ in 0..15 {
        if let Ok(port) = serialport::new(&dormant.path, 115_200)
            .flow_control(FlowControl::Hardware)
            .timeout(SERIAL_TIMEOUT)
            .open()
        {
            drop(port);
        }
        std::thread::sleep(Duration::from_secs(1));
        if let Some(awake) = find_awake_panel()? {
            std::thread::sleep(Duration::from_secs(1));
            return Ok(Some(awake));
        }
    }
    Ok(None)
}

impl SerialPanelIo {
    /// Open a 115200 baud RTS/CTS serial connection to the selected awake panel.
    ///
    /// # Errors
    /// Returns an I/O error when the port cannot be opened or configured.
    pub fn open(path: &str) -> io::Result<Self> {
        let port = serialport::new(path, 115_200)
            .flow_control(FlowControl::Hardware)
            .timeout(SERIAL_TIMEOUT)
            .open()
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self { port })
    }
}

impl Read for SerialPanelIo {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.port.read(buffer)
    }
}
impl Write for SerialPanelIo {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.port.write(buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.port.flush()
    }
}
impl PanelIo for SerialPanelIo {
    fn clear_input(&mut self) -> io::Result<()> {
        self.port
            .clear(ClearBuffer::Input)
            .map_err(|error| io::Error::other(error.to_string()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubRevision {
    Unknown,
    Rev2Inch,
    Rev5Inch,
    Rev8Inch,
}

#[derive(Debug)]
pub enum DeviceError {
    Io(io::Error),
    NoHandshake(String),
    NoPanel,
    InvalidBrightness(u8),
}
impl std::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::NoHandshake(reply) => write!(
                f,
                "Display did not return a valid ID (HELLO handshake failed): {reply}"
            ),
            Self::NoPanel => f.write_str("No awake rev C panel was found."),
            Self::InvalidBrightness(level) => {
                write!(f, "Brightness must be between 0 and 100; got {level}.")
            }
        }
    }
}
impl std::error::Error for DeviceError {}
impl From<io::Error> for DeviceError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct RevCPanel<T: PanelIo> {
    io: T,
    pub width: u16,
    pub height: u16,
    pub rom_version: u8,
    pub sub_revision: SubRevision,
    pub display_id: String,
}

/// Discover or wake a panel, open its serial port, handshake, and initialize it.
///
/// # Errors
/// Returns an error when discovery, wake-up, the handshake, serial I/O, or
/// requested brightness setup fails.
pub fn connect_auto(
    width: u16,
    height: u16,
    brightness: u8,
) -> Result<RevCPanel<SerialPanelIo>, DeviceError> {
    let path = wake_and_find_panel()?.ok_or(DeviceError::NoPanel)?;
    let io = SerialPanelIo::open(&path)?;
    let mut panel = RevCPanel::connect(io, width, height)?;
    panel.initialize(brightness)?;
    Ok(panel)
}

impl<T: PanelIo> RevCPanel<T> {
    /// Perform the bounded rev C HELLO handshake and identify firmware/display size.
    ///
    /// # Errors
    /// Returns an I/O error or `NoHandshake` after five invalid replies.
    pub fn connect(mut io: T, width: u16, height: u16) -> Result<Self, DeviceError> {
        let mut valid = None;
        let mut last_reply = String::new();
        for attempt in 0..HELLO_RETRIES {
            io.clear_input()?;
            io.write_all(&hello_packet())?;
            let reply = read_up_to(&mut io, 23, SERIAL_TIMEOUT)?;
            io.clear_input()?;
            let display_id: String = String::from_utf8_lossy(&reply)
                .chars()
                .filter(|ch| ch.is_ascii_graphic() || *ch == ' ')
                .collect();
            last_reply.clone_from(&display_id);
            if display_id.starts_with("chs_") {
                valid = Some(display_id);
                break;
            }
            if attempt + 1 < HELLO_RETRIES {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        let display_id = valid.ok_or(DeviceError::NoHandshake(last_reply))?;
        let rom = display_id
            .split('.')
            .nth(2)
            .and_then(|part| part.parse::<u8>().ok())
            .filter(|rom| (80..=100).contains(rom))
            .unwrap_or(87);
        let sub_revision = match (width, height) {
            (480, 480) => SubRevision::Rev2Inch,
            (480, 800) => SubRevision::Rev5Inch,
            (480, 1920) => SubRevision::Rev8Inch,
            _ => SubRevision::Unknown,
        };
        Ok(Self {
            io,
            width,
            height,
            rom_version: rom,
            sub_revision,
            display_id,
        })
    }

    /// Apply the production startup sequence after HELLO.
    ///
    /// # Errors
    /// Returns an I/O error if a command write fails or brightness is invalid.
    pub fn initialize(&mut self, brightness: u8) -> Result<(), DeviceError> {
        self.screen_on()?;
        self.set_brightness(brightness)?;
        self.set_portrait()?;
        Ok(())
    }

    /// Stop current playback and leave the panel awake.
    ///
    /// # Errors
    /// Returns an I/O error if a serial command or reply read fails.
    pub fn screen_on(&mut self) -> io::Result<()> {
        self.command(0x79, 1, &[], 0)?;
        self.command(0x96, 1, &[], 0)?;
        let _ = read_up_to(&mut self.io, 1024, SERIAL_TIMEOUT)?;
        Ok(())
    }

    /// Stop current playback and turn off the panel backlight/display.
    ///
    /// # Errors
    /// Returns an I/O error if a serial command or reply read fails.
    pub fn screen_off(&mut self) -> io::Result<()> {
        self.command(0x79, 1, &[], 0)?;
        self.command(0x96, 1, &[], 0)?;
        let _ = read_up_to(&mut self.io, 1024, SERIAL_TIMEOUT)?;
        self.command(0x83, 1, &[], 0)
    }

    /// Set backlight brightness as an integer percentage.
    ///
    /// # Errors
    /// Returns `InvalidBrightness` above 100 or a serial I/O error.
    pub fn set_brightness(&mut self, level: u8) -> Result<(), DeviceError> {
        let byte = brightness_byte(level).ok_or(DeviceError::InvalidBrightness(level))?;
        self.command(0x7B, 1, &[byte], 0)?;
        Ok(())
    }

    /// Set the protocol's default portrait orientation and no-flip mode.
    ///
    /// # Errors
    /// Returns an I/O error if the options packet cannot be written.
    pub fn set_portrait(&mut self) -> io::Result<()> {
        self.io.write_all(&orientation_options_packet())
    }

    /// Send the rev C restart command.
    ///
    /// # Errors
    /// Returns an I/O error if the command cannot be written.
    pub fn reset(&mut self) -> io::Result<()> {
        self.command(0x84, 1, &[], 0)
    }

    pub fn into_inner(self) -> T {
        self.io
    }

    fn command(
        &mut self,
        command: u8,
        argument: u32,
        payload: &[u8],
        subcommand: u8,
    ) -> io::Result<()> {
        let packet = command_packet(command, argument, payload, subcommand);
        debug_assert_eq!(packet.len(), COMMAND_BYTES);
        self.io.write_all(&packet)
    }
}

fn read_up_to<T: Read>(reader: &mut T, max_bytes: usize, timeout: Duration) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut output = vec![0; max_bytes];
    let mut used = 0;
    while used < max_bytes && Instant::now() < deadline {
        match reader.read(&mut output[used..]) {
            Ok(0) => std::thread::sleep(Duration::from_millis(10)),
            Ok(count) => used += count,
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut
                    || error.kind() == io::ErrorKind::WouldBlock =>
            {
                break;
            }
            Err(error) => return Err(error),
        }
    }
    output.truncate(used);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct FakeIo {
        reads: VecDeque<Vec<u8>>,
        writes: Vec<Vec<u8>>,
    }

    fn padded_reply(text: &[u8], len: usize) -> Vec<u8> {
        let mut reply = vec![0; len];
        let count = text.len().min(len);
        reply[..count].copy_from_slice(&text[..count]);
        reply
    }
    impl Read for FakeIo {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some(mut data) = self.reads.pop_front() else {
                return Ok(0);
            };
            let count = buffer.len().min(data.len());
            buffer[..count].copy_from_slice(&data[..count]);
            if count < data.len() {
                data.drain(..count);
                self.reads.push_front(data);
            }
            Ok(count)
        }
    }
    impl Write for FakeIo {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes.push(bytes.to_vec());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl PanelIo for FakeIo {}

    #[test]
    fn handshake_and_startup_bytes_match_rev_c_commands() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                padded_reply(b"media_stop", 1024),
            ]),
            writes: Vec::new(),
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        assert_eq!(panel.rom_version, 89);
        assert_eq!(panel.sub_revision, SubRevision::Rev2Inch);
        panel.initialize(50).unwrap();
        let fake = panel.into_inner();
        assert_eq!(fake.writes[0], hello_packet());
        assert_eq!(fake.writes[1], command_packet(0x79, 1, &[], 0));
        assert_eq!(fake.writes[2], command_packet(0x96, 1, &[], 0));
        assert_eq!(fake.writes[3], command_packet(0x7B, 1, &[127], 0));
        assert_eq!(fake.writes[4], orientation_options_packet());
    }

    #[test]
    fn brightness_limits_and_screen_off_sequence_match_reference() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                padded_reply(b"media_stop", 1024),
            ]),
            writes: Vec::new(),
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        assert!(matches!(
            panel.set_brightness(101),
            Err(DeviceError::InvalidBrightness(101))
        ));
        panel.screen_off().unwrap();
        let fake = panel.into_inner();
        assert_eq!(fake.writes[1], command_packet(0x79, 1, &[], 0));
        assert_eq!(fake.writes[2], command_packet(0x96, 1, &[], 0));
        assert_eq!(fake.writes[3], command_packet(0x83, 1, &[], 0));
    }

    #[test]
    fn awake_panel_detection_uses_supported_serial_and_usb_identities() {
        let port = |vendor_id: Option<u16>,
                    product_id: Option<u16>,
                    serial_number: Option<&str>| SerialDeviceInfo {
            path: "/dev/ttyACM0".into(),
            vendor_id,
            product_id,
            serial_number: serial_number.map(str::to_owned),
            product: None,
        };
        assert!(is_awake_panel(&port(None, None, Some("20080411"))));
        assert!(is_awake_panel(&port(Some(0x1D6B), Some(0x0106), None)));
        assert!(is_awake_panel(&port(Some(0x0525), Some(0xA4A7), None)));
        assert!(!is_awake_panel(&port(Some(0x1A86), Some(0xCA21), None)));
    }
}
