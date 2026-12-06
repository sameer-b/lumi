//! Connection and power lifecycle for the single panel owner.
//!
//! Media restoration and overlay operations are integrated separately; this
//! core is not yet an executor for the full service operation surface.

mod media_files;
pub mod owner;

use lumi_device::{PanelIo, RevCPanel, SubRevision};
use lumi_settings::state::StateStore;
use serde_json::{Value, json};
use std::io;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Ready,
    Recovering,
    PoweredOff,
}

impl ConnectionState {
    fn wire(self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Connecting => "connecting",
            Self::Ready => "ready",
            Self::Recovering => "recovering",
            Self::PoweredOff => "powered_off",
        }
    }
}

/// Minimal transport boundary that permits lifecycle tests without hardware.
pub trait PanelPower: Send {
    /// Set backlight percentage.
    ///
    /// # Errors
    /// Returns panel transport errors.
    fn brightness(&mut self, level: u8) -> io::Result<()>;
    /// Stop the decoder and turn off the physical panel.
    ///
    /// # Errors
    /// Returns panel transport errors.
    fn power_off(&mut self) -> io::Result<()>;
    fn dimensions(&self) -> (u16, u16);
    fn info(&self) -> String;
    #[allow(clippy::unnecessary_literal_bound)] // Real backends return their borrowed firmware identifier.
    fn display_id(&self) -> &str {
        "?"
    }
}

impl<T: PanelIo> PanelPower for RevCPanel<T> {
    fn display_id(&self) -> &str {
        &self.display_id
    }
    fn brightness(&mut self, level: u8) -> io::Result<()> {
        self.set_brightness(level).map_err(io::Error::other)
    }
    fn power_off(&mut self) -> io::Result<()> {
        self.screen_off()
    }
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }
    fn info(&self) -> String {
        let revision = match self.sub_revision {
            SubRevision::Unknown => "UNKNOWN",
            SubRevision::Rev2Inch => "REV_2INCH",
            SubRevision::Rev5Inch => "REV_5INCH",
            SubRevision::Rev8Inch => "REV_8INCH",
        };
        format!(
            "Connected: SubRevision.{revision} ROM {} {}x{}",
            self.rom_version, self.width, self.height
        )
    }
}

pub struct PanelSessionCore<P: PanelPower> {
    panel: Option<P>,
    state: ConnectionState,
    storage: StateStore,
    dimensions: (u16, u16),
    error: String,
    activity_error: String,
    next_connect: Option<Instant>,
}

impl<P: PanelPower> PanelSessionCore<P> {
    #[must_use]
    pub fn new(storage: StateStore, width: u16, height: u16) -> Self {
        Self {
            panel: None,
            state: ConnectionState::Disconnected,
            storage,
            dimensions: (width, height),
            error: String::new(),
            activity_error: String::new(),
            next_connect: None,
        }
    }

    /// Connect lazily after validating persisted brightness and playback.
    ///
    /// # Errors
    /// Returns storage, connection, or reconnect-delay errors.
    pub fn connect(
        &mut self,
        now: Instant,
        factory: impl FnOnce(u8) -> io::Result<P>,
    ) -> Result<(), String> {
        if self.panel.is_some() || self.state == ConnectionState::PoweredOff {
            return Ok(());
        }
        if self.next_connect.is_some_and(|deadline| now < deadline) {
            return Err(if self.error.is_empty() {
                "Panel reconnect is pending; try again shortly.".into()
            } else {
                self.error.clone()
            });
        }
        self.state = ConnectionState::Connecting;
        let result = (|| {
            let level = self
                .storage
                .brightness()
                .map_err(|error| error.to_string())?
                .value;
            // Reject unsupported future playback data before opening hardware.
            self.storage.playback().map_err(|error| error.to_string())?;
            let level = level
                .as_u64()
                .and_then(|value| u8::try_from(value).ok())
                .ok_or("Invalid saved brightness.")?;
            factory(level).map_err(|error| error.to_string())
        })();
        match result {
            Ok(panel) => {
                self.dimensions = panel.dimensions();
                self.panel = Some(panel);
                self.state = ConnectionState::Ready;
                self.error.clear();
                self.next_connect = None;
                Ok(())
            }
            Err(message) => {
                self.lost(&message, now);
                Err(message)
            }
        }
    }

    pub fn lost(&mut self, message: &str, now: Instant) {
        self.panel = None;
        self.state = ConnectionState::Recovering;
        message.clone_into(&mut self.error);
        self.next_connect = Some(now + Duration::from_secs(5));
    }

    /// Allow an explicit Screen On operation to reconnect a powered-off panel.
    pub fn request_screen_on(&mut self) {
        if self.state == ConnectionState::PoweredOff {
            self.state = ConnectionState::Disconnected;
            self.next_connect = None;
        }
    }

    /// Set and persist brightness after the transport accepts it.
    ///
    /// # Errors
    /// Returns validation, transport, or persistence errors.
    pub fn set_brightness(&mut self, level: u8) -> Result<(), String> {
        if level > 100 {
            return Err("Brightness must be an integer between 0 and 100.".into());
        }
        self.panel_mut()?
            .brightness(level)
            .map_err(|error| error.to_string())?;
        self.storage
            .save_brightness(&json!(level))
            .map_err(|error| error.to_string())
    }

    /// Turn off the backlight while retaining the panel owner and saved brightness.
    ///
    /// # Errors
    /// Returns a transport or disconnected-panel error.
    pub fn screen_off(&mut self) -> Result<(), String> {
        self.panel_mut()?
            .brightness(0)
            .map_err(|error| error.to_string())
    }

    /// Stop the panel and release its connection until explicitly woken.
    ///
    /// # Errors
    /// Returns a transport or disconnected-panel error.
    pub fn power_off(&mut self) -> Result<(), String> {
        self.panel_mut()?
            .power_off()
            .map_err(|error| error.to_string())?;
        self.panel = None;
        self.state = ConnectionState::PoweredOff;
        Ok(())
    }

    /// Release the panel, optionally turning it off, honoring shutdown policy.
    ///
    /// # Errors
    /// Returns a power-off transport error after releasing the connection.
    pub fn close(&mut self, power_off: bool) -> io::Result<()> {
        let result =
            self.panel.as_mut().map_or(
                Ok(()),
                |panel| {
                    if power_off { panel.power_off() } else { Ok(()) }
                },
            );
        self.panel = None;
        self.state = ConnectionState::Disconnected;
        result
    }

    /// Read status without device I/O.
    ///
    /// # Errors
    /// Returns persisted brightness errors.
    pub fn status(&mut self) -> Result<Value, String> {
        let application = match self.storage.application() {
            Ok(record) => record.value,
            Err(error) => {
                self.activity_error = error.to_string().chars().take(320).collect();
                Value::Null
            }
        };
        let brightness = self
            .storage
            .brightness()
            .map_err(|error| error.to_string())?
            .value;
        Ok(json!({
            "state": self.state.wire(), "error": self.error,
            "face_id": null, "last_applied": application,
            "activity_error": self.activity_error, "playing": null,
            "brightness": brightness, "width": self.dimensions.0,
            "height": self.dimensions.1,
            "info": self.panel.as_ref().map_or_else(|| {
                let text = self.state.wire().replace('_', " ");
                let mut chars = text.chars();
                chars.next().map_or(String::new(), |first| first.to_uppercase().collect::<String>() + chars.as_str())
            }, PanelPower::info),
            "display_id": self.panel.as_ref().map(PanelPower::display_id),
        }))
    }

    fn panel_mut(&mut self) -> Result<&mut P, String> {
        self.panel.as_mut().ok_or_else(|| {
            if self.state == ConnectionState::PoweredOff {
                "Panel is powered off. Use Screen On or lumi on to wake it.".into()
            } else {
                "Panel is not connected.".into()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::{Arc, Mutex};

    struct FakePanel(Arc<Mutex<Vec<u8>>>);
    impl PanelPower for FakePanel {
        fn brightness(&mut self, level: u8) -> io::Result<()> {
            self.0.lock().unwrap().push(level);
            Ok(())
        }
        fn power_off(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().push(255);
            Ok(())
        }
        fn dimensions(&self) -> (u16, u16) {
            (480, 480)
        }
        fn info(&self) -> String {
            "Fake connected panel".into()
        }
    }

    fn test_store(label: &str) -> (StateStore, std::path::PathBuf) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-session-{label}-{unique}"));
        (StateStore::new(&root), root)
    }

    #[test]
    fn backlight_off_keeps_owner_and_power_off_requires_explicit_wake() {
        let (store, root) = test_store("power");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut session = PanelSessionCore::new(store, 480, 480);
        let now = Instant::now();
        session
            .connect(now, |brightness| {
                assert_eq!(brightness, 100);
                Ok(FakePanel(Arc::clone(&calls)))
            })
            .unwrap();
        session.set_brightness(75).unwrap();
        session.screen_off().unwrap();
        assert_eq!(session.status().unwrap()["brightness"], 75);
        assert_eq!(session.status().unwrap()["state"], "ready");
        session
            .connect(now, |_| panic!("connected owner reopened"))
            .unwrap();
        session.power_off().unwrap();
        assert_eq!(session.status().unwrap()["state"], "powered_off");
        session
            .connect(now, |_| panic!("powered off panel woke implicitly"))
            .unwrap();
        assert!(session.set_brightness(50).is_err());
        session.request_screen_on();
        session
            .connect(now, |brightness| {
                assert_eq!(brightness, 75);
                Ok(FakePanel(Arc::clone(&calls)))
            })
            .unwrap();
        session.close(false).unwrap();
        assert_eq!(*calls.lock().unwrap(), [75, 0, 255]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_connection_enforces_five_second_retry_delay() {
        let (store, _) = test_store("retry");
        let mut session = PanelSessionCore::<FakePanel>::new(store, 480, 480);
        let now = Instant::now();
        assert!(
            session
                .connect(now, |_| Err(io::Error::from(io::ErrorKind::BrokenPipe)))
                .is_err()
        );
        assert_eq!(session.status().unwrap()["state"], "recovering");
        assert!(
            session
                .connect(now + Duration::from_secs(4), |_| panic!(
                    "retry attempted early"
                ))
                .is_err()
        );
        session
            .connect(now + Duration::from_secs(5), |_| {
                Ok(FakePanel(Arc::default()))
            })
            .unwrap();
        assert_eq!(session.status().unwrap()["state"], "ready");
    }

    #[test]
    fn future_playback_schema_is_rejected_before_panel_open() {
        let (store, root) = test_store("future");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("state.json"),
            r#"{"schema_version":999,"kind":"video","path":"clip.mp4"}"#,
        )
        .unwrap();
        let mut session = PanelSessionCore::<FakePanel>::new(store, 480, 480);
        assert!(
            session
                .connect(Instant::now(), |_| panic!(
                    "future settings touched hardware"
                ))
                .is_err()
        );
        assert_eq!(session.status().unwrap()["state"], "recovering");
        fs::remove_dir_all(root).unwrap();
    }
}
