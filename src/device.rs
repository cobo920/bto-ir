//! Convenient device API for applications using `bto-ir` as a Rust library.

use std::path::Path;

use crate::Result;
use crate::hidraw::{DeviceInfo, HidrawTransport};
use crate::protocol::{Controller, DEFAULT_FREQUENCY, IrFormat, RawSignal, TimingSignal};

/// An opened Bit Trade One USB IR Remote Controller Advance.
///
/// This is the recommended entry point for ordinary Rust applications. It
/// keeps the Linux device transport private and accepts device-independent
/// [`TimingSignal`] values. Use [`Controller`] directly when supplying a
/// custom transport, for example in a hardware-independent test.
///
/// Opening fails immediately if another cooperating process holds the
/// device lock. Drop the device when finished to let other users open it.
pub struct Device {
    controller: Controller<HidrawTransport>,
    info: DeviceInfo,
}

impl Device {
    /// Opens the only connected supported device.
    ///
    /// An error is returned when no supported device is connected or when
    /// more than one device is connected. Use [`Self::open_path`] to
    /// select one of multiple devices.
    pub fn open() -> Result<Self> {
        let transport = HidrawTransport::open()?;
        Ok(Self::from_transport(transport))
    }

    /// Opens a selected hidraw device or stable udev symlink.
    pub fn open_path(path: impl AsRef<Path>) -> Result<Self> {
        let transport = HidrawTransport::open_path(path)?;
        Ok(Self::from_transport(transport))
    }

    fn from_transport(transport: HidrawTransport) -> Self {
        let info = transport.info().clone();
        Self {
            controller: Controller::new(transport),
            info,
        }
    }

    /// Returns information about the opened USB device.
    pub const fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Encodes and sends a code in one of the supported IR formats.
    pub fn send_code(&mut self, format: IrFormat, code: &[u8], frequency_hz: u32) -> Result<()> {
        self.controller.send_code(format, code, frequency_hz)
    }

    /// Sends captured controller-count data.
    ///
    /// The signal's carrier frequency is used when present; otherwise
    /// [`DEFAULT_FREQUENCY`] is used.
    pub fn send_raw(&mut self, signal: &RawSignal) -> Result<()> {
        self.controller.send_raw(
            &signal.data,
            signal.frequency_hz.unwrap_or(DEFAULT_FREQUENCY),
        )
    }

    /// Sends device-independent MARK/SPACE timings in microseconds.
    ///
    /// The signal's carrier frequency is used when present; otherwise
    /// [`DEFAULT_FREQUENCY`] is used. Conversion to the controller's timer
    /// counts is performed inside this crate.
    pub fn send_timings(&mut self, signal: &TimingSignal) -> Result<()> {
        self.controller.send_timings(
            &signal.pulses_us,
            signal.frequency_hz.unwrap_or(DEFAULT_FREQUENCY),
        )
    }

    /// Starts IR capture at the specified carrier frequency.
    pub fn capture_start(&mut self, frequency_hz: u32) -> Result<()> {
        self.controller.capture_start(frequency_hz)
    }

    /// Stops IR capture.
    pub fn capture_stop(&mut self) -> Result<()> {
        self.controller.capture_stop()
    }

    /// Reads the last captured signal as controller-count bytes.
    pub fn capture_read(&mut self) -> Result<Vec<u8>> {
        self.controller.capture_read()
    }

    /// Reads the controller firmware version.
    pub fn firmware_version(&mut self) -> Result<String> {
        self.controller.firmware_version()
    }
}
