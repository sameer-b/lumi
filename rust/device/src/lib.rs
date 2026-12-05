//! USB-serial connection and core lifecycle for Lumi's rev C panels.

pub mod recovery;

use lumi_protocol::{
    COMMAND_BYTES, EncodedOverlay, brightness_byte, bulk_packets, command_packet, hello_packet,
    orientation_options_packet,
};
use serialport::{ClearBuffer, FlowControl, SerialPort};
mod bounded_write;

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HELLO_RETRIES: usize = 5;
const SERIAL_TIMEOUT: Duration = Duration::from_secs(1);
const PANEL_USB_IDS: [(&str, &str); 3] = [("1d6b", "0121"), ("1d6b", "0106"), ("0525", "a4a7")];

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
    /// Read bytes already available without waiting for the configured serial timeout.
    ///
    /// # Errors
    /// Returns an I/O error when the transport read fails.
    fn read_available(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read(buffer)
    }
    /// Return bytes still waiting in the host output queue.
    ///
    /// # Errors
    /// Returns an I/O error when the transport cannot query its output queue.
    fn output_pending(&self) -> io::Result<u32> {
        Ok(0)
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

/// Return whether a serial transport error warrants a guarded USB reset.
/// Busy, permission, and invalid-configuration failures are deliberately excluded.
#[must_use]
pub fn is_recoverable_io(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::TimedOut
        || error.kind() == io::ErrorKind::BrokenPipe
        // Linux errno values used by the pyserial recovery policy: EIO, ENODEV, EPIPE.
        || matches!(error.raw_os_error(), Some(5 | 19 | 32))
}

/// Find the USB device node belonging to this serial port, rejecting unrelated USB IDs.
///
/// # Errors
/// Returns an I/O error if the serial path or sysfs ancestry cannot be resolved.
pub fn panel_usb_node(com_port: impl AsRef<Path>) -> io::Result<Option<PathBuf>> {
    panel_usb_node_under(
        com_port,
        Path::new("/sys/class/tty"),
        Path::new("/dev/bus/usb"),
    )
}

fn panel_usb_node_under(
    com_port: impl AsRef<Path>,
    sys_tty_root: &Path,
    usb_dev_root: &Path,
) -> io::Result<Option<PathBuf>> {
    let resolved_port = fs::canonicalize(com_port)?;
    let tty_name = resolved_port.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "serial path has no device name",
        )
    })?;
    let device = fs::canonicalize(sys_tty_root.join(tty_name).join("device"))?;
    for parent in device.ancestors() {
        let vendor_path = parent.join("idVendor");
        if !vendor_path.is_file() {
            continue;
        }
        let vendor = fs::read_to_string(vendor_path)?.trim().to_ascii_lowercase();
        let product = fs::read_to_string(parent.join("idProduct"))?
            .trim()
            .to_ascii_lowercase();
        if !PANEL_USB_IDS.contains(&(vendor.as_str(), product.as_str())) {
            return Ok(None);
        }
        let bus = parse_usb_number(&parent.join("busnum"))?;
        let device_number = parse_usb_number(&parent.join("devnum"))?;
        return Ok(Some(
            usb_dev_root.join(format!("{bus:03}/{device_number:03}")),
        ));
    }
    Ok(None)
}

fn parse_usb_number(path: &Path) -> io::Result<u16> {
    fs::read_to_string(path)?
        .trim()
        .parse()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn is_awake_panel(port: &SerialDeviceInfo) -> bool {
    port.serial_number.as_deref() == Some("20080411")
        || matches!(
            (port.vendor_id, port.product_id),
            (Some(0x0525), Some(0xA4A7)) | (Some(0x1D6B), Some(0x0121 | 0x0106))
        )
}

/// Recognize supported awake or dormant identities without opening a port.
#[must_use]
pub fn is_known_panel(port: &SerialDeviceInfo) -> bool {
    is_awake_panel(port)
        || (port.vendor_id == Some(0x1A86) && port.product_id == Some(0xCA21))
        || matches!(port.serial_number.as_deref(), Some("CT21INCH" | "USB7INCH"))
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
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let timeout = self.port.timeout();
        let started = Instant::now();
        let result = bounded_write::all(
            bytes,
            Duration::from_secs(3),
            || started.elapsed(),
            |bytes, remaining| {
                self.port
                    .set_timeout(remaining)
                    .map_err(|error| io::Error::other(error.to_string()))?;
                self.port.write(bytes)
            },
        );
        let restored = self
            .port
            .set_timeout(timeout)
            .map_err(|error| io::Error::other(error.to_string()));
        result.and(restored)
    }
    fn flush(&mut self) -> io::Result<()> {
        // serialport's tcdrain can block in the kernel despite its configured
        // timeout. Use the same bounded output-queue polling as the reference.
        PanelIo::flush_output(self)
    }
}
impl PanelIo for SerialPanelIo {
    fn clear_input(&mut self) -> io::Result<()> {
        self.port
            .clear(ClearBuffer::Input)
            .map_err(|error| io::Error::other(error.to_string()))
    }
    fn read_available(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let available = self
            .port
            .bytes_to_read()
            .map_err(|error| io::Error::other(error.to_string()))? as usize;
        if available == 0 {
            return Ok(0);
        }
        let len = available.min(buffer.len());
        self.port.read(&mut buffer[..len])
    }
    fn output_pending(&self) -> io::Result<u32> {
        self.port
            .bytes_to_write()
            .map_err(|error| io::Error::other(error.to_string()))
    }
    fn flush_output(&mut self) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.output_pending()? > 0 {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Panel output buffer did not drain",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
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
    connect_configured(None, width, height, brightness, false)
}

/// Connect an explicit serial port or discover the panel, preserving the
/// bounded recovery attempt and optional reset before HELLO.
///
/// # Errors
/// Returns discovery, validation, opening, handshake, or initialization errors.
pub fn connect_configured(
    port: Option<&str>,
    width: u16,
    height: u16,
    brightness: u8,
    reset: bool,
) -> Result<RevCPanel<SerialPanelIo>, DeviceError> {
    if brightness > 100 {
        return Err(DeviceError::InvalidBrightness(brightness));
    }
    let mut path = match port {
        Some(path) => path.to_owned(),
        None => wake_and_find_panel()?.ok_or(DeviceError::NoPanel)?,
    };
    for attempt in 0..2 {
        let opened = (|| {
            let mut io = SerialPanelIo::open(&path)?;
            if reset {
                io.write_all(&command_packet(0x84, 1, &[], 0))?;
                drop(io);
                // The reference reset closes serial while USB disconnects and
                // re-enumerates. Never send HELLO through the stale descriptor.
                for _ in 0..15 {
                    if find_awake_panel()?.is_some() {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
                for _ in 0..15 {
                    if find_awake_panel()?.is_none() {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
                path = find_awake_panel()?.unwrap_or(path.clone());
                io = SerialPanelIo::open(&path)?;
            }
            let mut panel = RevCPanel::connect(io, width, height)?;
            panel.initialize(brightness)?;
            Ok(panel)
        })();
        match opened {
            Ok(panel) => return Ok(panel),
            Err(DeviceError::Io(error))
                if attempt == 0
                    && is_recoverable_io(&error)
                    && recovery::reset_panel_usb(&path).unwrap_or(false) =>
            {
                // The failed connection has been dropped before resetting.
                // Re-enumeration can assign a different tty path.
                path = wake_and_find_panel()?.unwrap_or(path);
            }
            Err(error) => return Err(error),
        }
    }
    Err(DeviceError::NoPanel)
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

    /// Drain a bounded UTF-8 text acknowledgment, retaining a quiet tail.
    ///
    /// # Errors
    /// Returns an I/O error for transport failure or replies larger than 64 KiB.
    pub fn read_text(&mut self, timeout: Duration, flush_input: bool) -> io::Result<String> {
        if timeout > Duration::from_secs(30) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reply window must not exceed 30 seconds",
            ));
        }
        if flush_input {
            self.io.clear_input()?;
        }
        let start = Instant::now();
        let mut deadline = start + timeout;
        let hard_end = deadline + Duration::from_secs(1);
        let mut raw = Vec::new();
        let mut buffer = [0_u8; 4096];
        while Instant::now() < deadline {
            let count = self.io.read_available(&mut buffer)?;
            if count > 0 {
                if raw.len() + count > 64 * 1024 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Panel reply exceeded 64 KiB",
                    ));
                }
                raw.extend_from_slice(&buffer[..count]);
                deadline = hard_end.min(deadline.max(Instant::now() + Duration::from_millis(300)));
            } else {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        if deadline == hard_end {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Panel replies did not settle within the bounded drain",
            ));
        }
        Ok(String::from_utf8_lossy(&raw)
            .trim_end_matches(['\0', ' '])
            .trim_end()
            .to_owned())
    }

    /// Stop video and media playback, polling for the firmware stop acknowledgment.
    ///
    /// # Errors
    /// Returns an I/O error when command writes or reply reads fail.
    pub fn stop_media(&mut self, max_tries: usize) -> io::Result<bool> {
        self.command(121, 1, &[], 0)?;
        for _ in 0..max_tries {
            self.command(150, 1, &[], 0)?;
            if self
                .read_text(Duration::from_millis(1500), true)?
                .contains("media_stop")
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Play a stored looping video from the panel's media filesystem.
    ///
    /// # Errors
    /// Returns an I/O error for an invalid path or serial protocol failure.
    pub fn play_video(&mut self, path: &str, stop_first: bool) -> io::Result<bool> {
        if stop_first {
            self.stop_media(20)?;
        }
        let bytes = ascii_path(path)?;
        self.command(
            120,
            u32::try_from(bytes.len()).map_err(|_| invalid_path())?,
            &bytes,
            1,
        )?;
        Ok(self
            .read_text(Duration::from_secs(5), true)?
            .contains("play_video_success"))
    }

    /// Show a stored image, allowing the decoder 500 ms to release after video stop.
    ///
    /// # Errors
    /// Returns an I/O error for an invalid path or serial protocol failure.
    pub fn play_image(&mut self, path: &str, stop_first: bool) -> io::Result<bool> {
        if stop_first {
            self.stop_media(20)?;
            std::thread::sleep(Duration::from_millis(500));
        }
        let bytes = ascii_path(path)?;
        self.command(
            140,
            u32::try_from(bytes.len()).map_err(|_| invalid_path())?,
            &bytes,
            0,
        )?;
        Ok(self
            .read_text(Duration::from_secs(5), true)?
            .contains("play_img_ok"))
    }

    /// Delete one stored media path. The panel firmware provides no delete acknowledgment.
    ///
    /// # Errors
    /// Returns an I/O error for an invalid path or serial protocol failure.
    pub fn delete_file(&mut self, path: &str) -> io::Result<()> {
        self.io.clear_input()?;
        let bytes = ascii_path(path)?;
        self.command(
            102,
            u32::try_from(bytes.len()).map_err(|_| invalid_path())?,
            &bytes,
            0,
        )?;
        let _ = self.read_text(Duration::from_secs(1), true)?;
        Ok(())
    }

    /// List panel directory entries from its bounded text listing response.
    ///
    /// # Errors
    /// Returns an I/O error for an invalid path or serial protocol failure.
    pub fn list_directory(&mut self, path: &str) -> io::Result<(Vec<String>, Vec<String>)> {
        let bytes = ascii_path(path)?;
        self.command(
            101,
            u32::try_from(bytes.len()).map_err(|_| invalid_path())?,
            &bytes,
            0,
        )?;
        let response = self.read_text(Duration::from_secs(2), true)?;
        let response = response.split('\0').next().unwrap_or_default();
        let Some(rest) = response.strip_prefix("result:") else {
            return Ok((Vec::new(), Vec::new()));
        };
        if rest.starts_with("nodir") {
            return Ok((Vec::new(), Vec::new()));
        }
        let Some(rest) = rest.strip_prefix("dir:") else {
            return Ok((Vec::new(), Vec::new()));
        };
        let (directories, files) = rest.split_once("file:").unwrap_or((rest, ""));
        Ok((split_listing(directories), split_listing(files)))
    }

    /// Query the panel's storage capacity response.
    ///
    /// # Errors
    /// Returns an I/O error when command or response I/O fails.
    pub fn capacity(&mut self) -> io::Result<Vec<Capacity>> {
        self.command(100, 1, &[], 0)?;
        let response = self.read_text(Duration::from_secs(2), true)?;
        let numbers: Vec<u64> = response
            .replace('\0', "")
            .split('-')
            .filter_map(|part| part.trim().parse().ok())
            .collect();
        Ok(numbers
            .as_chunks::<3>()
            .0
            .iter()
            .map(|values| Capacity {
                total_kb: values[0],
                used_kb: values[1],
                free_kb: values[2],
            })
            .collect())
    }

    /// Transfer overlay colors and visibility mask using the panel's persistent overlay layer.
    ///
    /// The default keeps the conservative three-second mask window used by
    /// the Python application. A caller that confirms the 2.1-inch model and
    /// ROM 89 can opt into the shorter acknowledgment-based settle profile.
    ///
    /// # Errors
    /// Returns an I/O error for dimension mismatch, transport failure, invalid
    /// panel acknowledgments, or replies that fail to settle within bounds.
    pub fn push_overlay(&mut self, frame: &EncodedOverlay) -> io::Result<OverlayTransfer> {
        self.push_overlay_with_timing(frame, OverlayTiming::Conservative)
    }

    /// Hide the persistent overlay using the nonempty corner-pixel mask.
    ///
    /// Empty masks can leave the panel ignoring subsequent overlay frames.
    ///
    /// # Errors
    /// Returns transport or reply-drain errors.
    pub fn clear_overlay(&mut self) -> io::Result<()> {
        let payload = [0, 0, 0, 0, 1, 0xEF, 0x69];
        self.command(0xD0, 7, &[], 0)?;
        for packet in bulk_packets(&payload) {
            self.io.write_all(&packet)?;
        }
        let _ = self.read_text(Duration::from_secs(1), true)?;
        Ok(())
    }

    /// Transfer with a caller-selected settle profile. Use `Rom89TwoInch` only
    /// when the selected device configuration confirms the 2.1-inch 480x480
    /// panel; resolution alone also matches other models.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::push_overlay`].
    pub fn push_overlay_with_timing(
        &mut self,
        frame: &EncodedOverlay,
        timing: OverlayTiming,
    ) -> io::Result<OverlayTransfer> {
        if frame.width != u32::from(self.width)
            || frame.height != u32::from(self.height)
            || frame.bgra.len() != usize::from(self.width) * usize::from(self.height) * 4
            || frame.mask.is_empty()
            || !frame.mask.len().is_multiple_of(5)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Encoded overlay dimensions or payloads do not match the panel.",
            ));
        }

        self.io.clear_input()?;
        self.command(
            0xCA,
            u32::try_from(frame.bgra.len()).map_err(|_| invalid_overlay())?,
            &[],
            0,
        )?;
        let init_reply = self.read_text(Duration::from_secs(2), false)?;
        reject_overlay_error(&init_reply)?;
        for packet in bulk_packets(&frame.bgra) {
            self.io.write_all(&packet)?;
        }
        self.io.flush_output()?;

        let responsive_model = timing == OverlayTiming::Rom89TwoInch
            && self.width == 480
            && self.height == 480
            && self.rom_version == 89;
        let (color_reply, recognized) = if responsive_model {
            self.read_overlay_ack(Duration::from_secs(2), Duration::from_millis(500))?
        } else {
            (self.read_text(Duration::from_secs(2), false)?, false)
        };
        reject_overlay_error(&color_reply)?;
        let responsive = responsive_model && recognized;

        let mut mask_packet = frame.mask.clone();
        mask_packet.extend_from_slice(&[0xEF, 0x69]);
        self.command(
            0xD0,
            u32::try_from(mask_packet.len()).map_err(|_| invalid_overlay())?,
            &[],
            0,
        )?;
        let mask_init_reply = self.read_text(Duration::from_millis(300), false)?;
        reject_overlay_error(&mask_init_reply)?;
        for packet in bulk_packets(&mask_packet) {
            self.io.write_all(&packet)?;
        }
        self.io.flush_output()?;
        let mask_reply = self.read_text(
            if responsive {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(3)
            },
            false,
        )?;
        reject_overlay_error(&mask_reply)?;

        Ok(OverlayTransfer {
            profile: if responsive {
                OverlayProfile::Responsive
            } else {
                OverlayProfile::Conservative
            },
            color_reply,
            mask_reply,
        })
    }

    /// Display one full panel-sized BGRA frame using the rev C bitmap commands.
    /// The frame must already be rotated into the panel's expected orientation.
    ///
    /// # Errors
    /// Returns an I/O error for unsupported dimensions, serial failures, or
    /// firmware status reads that fail.
    pub fn display_full_bgra(&mut self, bgra: &[u8]) -> io::Result<()> {
        let pixels = usize::from(self.width)
            .checked_mul(usize::from(self.height))
            .ok_or_else(invalid_bitmap)?;
        if !matches!(
            self.sub_revision,
            SubRevision::Rev2Inch | SubRevision::Rev5Inch | SubRevision::Rev8Inch
        ) || bgra.len() != pixels.checked_mul(4).ok_or_else(invalid_bitmap)?
        {
            return Err(invalid_bitmap());
        }
        let display_code = match self.sub_revision {
            SubRevision::Rev2Inch => [0x0E, 0x10],
            SubRevision::Rev5Inch => [0x17, 0x70],
            SubRevision::Rev8Inch => [0x38, 0x40],
            SubRevision::Unknown => return Err(invalid_bitmap()),
        };
        self.command(0x86, 1, &[], 0)?;
        self.io.write_all(&[0x2C; COMMAND_BYTES])?;

        let pixels_per_command = u32::from(self.width)
            .checked_mul(u32::from(self.width))
            .ok_or_else(invalid_bitmap)?
            / 64;
        let mut bitmap_command = [0_u8; COMMAND_BYTES];
        bitmap_command[..6].copy_from_slice(&[
            0xC8,
            0xEF,
            0x69,
            0,
            display_code[0],
            display_code[1],
        ]);
        bitmap_command[6..8].copy_from_slice(
            &u16::try_from(pixels_per_command)
                .map_err(|_| invalid_bitmap())?
                .to_be_bytes(),
        );
        self.io.write_all(&bitmap_command)?;
        for packet in bulk_packets(bgra) {
            self.io.write_all(&packet)?;
        }
        self.io.flush_output()?;
        let _ = read_up_to(&mut self.io, 1024, SERIAL_TIMEOUT)?;
        self.command(0xCF, 1, &[], 0)?;
        let _ = read_up_to(&mut self.io, 1024, SERIAL_TIMEOUT)?;
        Ok(())
    }

    fn read_overlay_ack(
        &mut self,
        timeout: Duration,
        settle: Duration,
    ) -> io::Result<(String, bool)> {
        if timeout < Duration::from_millis(100)
            || timeout > Duration::from_secs(30)
            || settle < Duration::from_millis(100)
            || settle > timeout
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Overlay acknowledgment windows are outside supported bounds.",
            ));
        }
        let start = Instant::now();
        let mut deadline = start + timeout;
        let hard_end = deadline + Duration::from_secs(1);
        let mut last_data = start;
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 4096];
        let mut recognized = false;
        while Instant::now() < deadline {
            let count = self.io.read_available(&mut buffer)?;
            if count > 0 {
                if bytes.len() + count > 64 * 1024 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Overlay reply exceeded 64 KiB",
                    ));
                }
                bytes.extend_from_slice(&buffer[..count]);
                last_data = Instant::now();
                let text = String::from_utf8_lossy(&bytes);
                reject_overlay_error(&text)?;
                recognized =
                    text.trim_end_matches(['\0', ' ', '\r', '\n']) == "seq_png_init_sucess";
                deadline = hard_end.min(deadline.max(last_data + settle));
            } else {
                let now = Instant::now();
                if recognized && now.duration_since(last_data) >= settle {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        if deadline == hard_end {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Overlay acknowledgment did not settle within the bounded drain",
            ));
        }
        Ok((
            String::from_utf8_lossy(&bytes)
                .trim_end_matches(['\0', ' ', '\r', '\n'])
                .to_owned(),
            recognized,
        ))
    }

    /// Create and stream a panel file in 254,976-byte blocks using 249-byte payload writes.
    ///
    /// # Errors
    /// Returns an I/O error for invalid panel paths, short input, oversized files,
    /// or failed panel communication.
    pub fn upload<R, F>(
        &mut self,
        path: &str,
        size: u64,
        mut input: R,
        play: bool,
        image: bool,
        mut progress: F,
    ) -> io::Result<Option<String>>
    where
        R: Read,
        F: FnMut(&str, f64),
    {
        if size > u64::from(u32::MAX) {
            return Err(invalid_path());
        }
        let path_bytes = ascii_path(path)?;
        if path_bytes.len() > 236 {
            return Err(invalid_path());
        }
        let mut payload = path_bytes.clone();
        payload.extend_from_slice(
            &u32::try_from(size)
                .map_err(|_| invalid_path())?
                .to_le_bytes(),
        );
        let _ = self.stop_media(20)?;
        progress("Uploading…", 0.0);
        self.command(
            111,
            u32::try_from(path_bytes.len()).map_err(|_| invalid_path())?,
            &payload,
            0,
        )?;
        if !self
            .read_text(Duration::from_secs(3), true)?
            .contains("create_success")
        {
            return Ok(None);
        }
        let mut remaining = size;
        let mut sent = 0_u64;
        let mut block = vec![0; 254_976];
        while remaining > 0 {
            let target =
                usize::try_from(remaining.min(block.len() as u64)).map_err(|_| invalid_path())?;
            input.read_exact(&mut block[..target])?;
            for packet in lumi_protocol::bulk_packets(&block[..target]) {
                self.io.write_all(&packet)?;
            }
            let target_u64 = u64::try_from(target).map_err(|_| invalid_path())?;
            sent += target_u64;
            remaining -= target_u64;
            let sent_progress = f64::from(u32::try_from(sent).map_err(|_| invalid_path())?);
            let total_progress = f64::from(u32::try_from(size).map_err(|_| invalid_path())?);
            progress("Uploading…", sent_progress / total_progress);
        }
        self.io.flush_output()?;
        let _ = self.read_text(Duration::from_secs(5), true)?;
        if play {
            progress("Starting playback…", -1.0);
            let command = if image { 140 } else { 120 };
            let sub = u8::from(!image);
            self.command(
                command,
                u32::try_from(path_bytes.len()).map_err(|_| invalid_path())?,
                &path_bytes,
                sub,
            )?;
            let _ = self.read_text(Duration::from_secs(5), true)?;
        }
        Ok(Some(path.to_owned()))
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub total_kb: u64,
    pub used_kb: u64,
    pub free_kb: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayProfile {
    Responsive,
    Conservative,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayTiming {
    #[default]
    Conservative,
    Rom89TwoInch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayTransfer {
    pub profile: OverlayProfile,
    pub color_reply: String,
    pub mask_reply: String,
}

fn invalid_overlay() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Overlay payload exceeds the panel protocol bounds.",
    )
}

fn invalid_bitmap() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Full panel image must be BGRA at a supported panel resolution.",
    )
}

fn reject_overlay_error(reply: &str) -> io::Result<()> {
    if ["error", "fail", "invalid"]
        .iter()
        .any(|word| reply.to_ascii_lowercase().contains(word))
    {
        let preview: String = reply.chars().take(160).collect();
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Panel rejected overlay: {preview}"),
        ));
    }
    Ok(())
}

fn invalid_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Panel paths must be ASCII and fit the protocol packet.",
    )
}
fn ascii_path(path: &str) -> io::Result<Vec<u8>> {
    if !path.is_ascii() {
        return Err(invalid_path());
    }
    Ok(path.as_bytes().to_vec())
}
fn split_listing(text: &str) -> Vec<String> {
    text.split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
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
        active_read: Option<Vec<u8>>,
        response_ready: bool,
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
            if self.active_read.is_none() && self.response_ready {
                self.active_read = self.reads.pop_front();
                self.response_ready = false;
            }
            let Some(mut data) = self.active_read.take() else {
                return Ok(0);
            };
            let count = buffer.len().min(data.len());
            buffer[..count].copy_from_slice(&data[..count]);
            if count < data.len() {
                data.drain(..count);
                self.active_read = Some(data);
            }
            Ok(count)
        }
    }
    impl Write for FakeIo {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes.push(bytes.to_vec());
            self.response_ready = true;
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
            ..FakeIo::default()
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
            ..FakeIo::default()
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

    #[test]
    fn recovery_classifies_only_transport_failures() {
        assert!(is_recoverable_io(&io::Error::from(io::ErrorKind::TimedOut)));
        assert!(is_recoverable_io(&io::Error::from(
            io::ErrorKind::BrokenPipe
        )));
        assert!(is_recoverable_io(&io::Error::from_raw_os_error(5)));
        assert!(is_recoverable_io(&io::Error::from_raw_os_error(19)));
        assert!(!is_recoverable_io(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        assert!(!is_recoverable_io(&io::Error::from(
            io::ErrorKind::AddrInUse
        )));
    }

    #[test]
    fn usb_node_lookup_is_bound_to_serial_ancestry_and_supported_ids() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("lumi-device-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sys = root.join("sys");
        let tty_root = sys.join("class/tty");
        let usb = sys.join("devices/usb1/1-2");
        let interface = usb.join("1-2:1.0/ttyACM0/device");
        fs::create_dir_all(&interface).unwrap();
        fs::write(usb.join("idVendor"), "1d6b\n").unwrap();
        fs::write(usb.join("idProduct"), "0121\n").unwrap();
        fs::write(usb.join("busnum"), "1\n").unwrap();
        fs::write(usb.join("devnum"), "3\n").unwrap();
        fs::create_dir_all(tty_root.join("ttyACM0")).unwrap();
        symlink(&interface, tty_root.join("ttyACM0/device")).unwrap();
        let port = root.join("dev/ttyACM0");
        fs::create_dir_all(port.parent().unwrap()).unwrap();
        fs::write(&port, "").unwrap();
        let dev_root = root.join("dev/bus/usb");

        assert_eq!(
            panel_usb_node_under(&port, &tty_root, &dev_root).unwrap(),
            Some(dev_root.join("001/003"))
        );
        fs::write(usb.join("idProduct"), "0001\n").unwrap();
        assert_eq!(
            panel_usb_node_under(&port, &tty_root, &dev_root).unwrap(),
            None
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn media_stop_then_video_play_uses_confirmed_commands_and_acknowledgments() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                b"media_stop".to_vec(),
                b"play_video_success".to_vec(),
            ]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        assert!(
            panel
                .play_video("/mnt/SDCARD/video/clip.mp4", true)
                .unwrap()
        );
        let fake = panel.into_inner();
        assert_eq!(fake.writes[1], command_packet(121, 1, &[], 0));
        assert_eq!(fake.writes[2], command_packet(150, 1, &[], 0));
        assert_eq!(
            fake.writes[3],
            command_packet(120, 26, b"/mnt/SDCARD/video/clip.mp4", 1)
        );
    }

    #[test]
    fn panel_listing_and_capacity_responses_keep_the_python_data_shapes() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                b"result:dir:themes/cache/file:loop.mp4/clock.mp4/".to_vec(),
                b"1024-512-512-2048-1024-1024".to_vec(),
            ]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        let (directories, files) = panel.list_directory("/mnt/SDCARD/video").unwrap();
        assert_eq!(directories, ["themes", "cache"]);
        assert_eq!(files, ["loop.mp4", "clock.mp4"]);
        assert_eq!(
            panel.capacity().unwrap(),
            [
                Capacity {
                    total_kb: 1024,
                    used_kb: 512,
                    free_kb: 512
                },
                Capacity {
                    total_kb: 2048,
                    used_kb: 1024,
                    free_kb: 1024
                },
            ]
        );
    }

    #[test]
    fn upload_streams_249_byte_payload_packets_and_reports_progress() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                b"media_stop".to_vec(),
                b"create_success".to_vec(),
                b"file_rev_done".to_vec(),
                b"play_video_success".to_vec(),
            ]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        let mut progress = Vec::new();
        assert_eq!(
            panel
                .upload(
                    "/mnt/SDCARD/video/x.mp4",
                    3,
                    &b"abc"[..],
                    true,
                    false,
                    |stage, value| progress.push((stage.to_owned(), value))
                )
                .unwrap()
                .as_deref(),
            Some("/mnt/SDCARD/video/x.mp4")
        );
        let fake = panel.into_inner();
        assert_eq!(fake.writes[1], command_packet(121, 1, &[], 0));
        assert_eq!(fake.writes[2], command_packet(150, 1, &[], 0));
        assert_eq!(
            fake.writes[3],
            command_packet(111, 23, b"/mnt/SDCARD/video/x.mp4\x03\x00\x00\x00", 0)
        );
        assert_eq!(&fake.writes[4][..3], b"abc");
        assert_eq!(
            fake.writes[5],
            command_packet(120, 23, b"/mnt/SDCARD/video/x.mp4", 1)
        );
        assert_eq!(progress.first().unwrap().1, 0.0);
        assert_eq!(progress.last().unwrap().1, -1.0);
    }

    #[test]
    fn overlay_transfer_uses_color_then_mask_protocol_and_ack_profile() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                b"color_init".to_vec(),
                b"seq_png_init_sucess".to_vec(),
                b"mask_init".to_vec(),
                b"mask_success".to_vec(),
            ]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        let frame = EncodedOverlay {
            width: 480,
            height: 480,
            bgra: vec![0; 480 * 480 * 4],
            mask: vec![0, 0, 0, 0, 1],
        };
        let transfer = panel
            .push_overlay_with_timing(&frame, OverlayTiming::Rom89TwoInch)
            .unwrap();
        assert_eq!(transfer.profile, OverlayProfile::Responsive);
        assert_eq!(transfer.color_reply, "seq_png_init_sucess");
        assert_eq!(transfer.mask_reply, "mask_success");

        let fake = panel.into_inner();
        let mask_command = 2 + frame.bgra.len().div_ceil(249);
        assert_eq!(fake.writes[1], command_packet(0xCA, 480 * 480 * 4, &[], 0));
        assert_eq!(fake.writes[mask_command], command_packet(0xD0, 7, &[], 0));
        assert_eq!(
            &fake.writes[mask_command + 1][..7],
            &[0, 0, 0, 0, 1, 0xEF, 0x69]
        );
    }

    #[test]
    fn full_bitmap_transfer_matches_rev_c_command_order_and_chunking() {
        let fake = FakeIo {
            reads: VecDeque::from([
                padded_reply(b"chs_2.1.89", 23),
                b"bitmap_done".to_vec(),
                b"status".to_vec(),
            ]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        let frame = vec![0x5A; 480 * 480 * 4];
        panel.display_full_bgra(&frame).unwrap();
        let fake = panel.into_inner();
        let packets = frame.len().div_ceil(249);
        assert_eq!(fake.writes[1], command_packet(0x86, 1, &[], 0));
        assert_eq!(fake.writes[2], [0x2C; COMMAND_BYTES]);
        assert_eq!(
            &fake.writes[3][..8],
            &[0xC8, 0xEF, 0x69, 0, 0x0E, 0x10, 0x0E, 0x10]
        );
        assert_eq!(&fake.writes[4][..249], &frame[..249]);
        assert_eq!(fake.writes[4][249], 0);
        assert_eq!(fake.writes[4 + packets], command_packet(0xCF, 1, &[], 0));
    }

    #[test]
    fn clearing_overlay_preserves_nonempty_mask_workaround() {
        let fake = FakeIo {
            reads: VecDeque::from([padded_reply(b"chs_2.1.89", 23)]),
            ..FakeIo::default()
        };
        let mut panel = RevCPanel::connect(fake, 480, 480).unwrap();
        panel.clear_overlay().unwrap();
        let fake = panel.into_inner();
        assert_eq!(fake.writes[1], command_packet(0xD0, 7, &[], 0));
        assert_eq!(&fake.writes[2][..7], &[0, 0, 0, 0, 1, 0xEF, 0x69]);
        assert!(fake.writes[2][7..].iter().all(|byte| *byte == 0));
    }
}
