//! Linux hidraw transport for the controller's vendor-specific HID interface.

#[cfg(not(target_os = "linux"))]
compile_error!("the bto-ir hidraw transport currently supports Linux only");

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::{Error, Result};
use crate::protocol::{HID_INTERFACE, PACKET_SIZE, PRODUCT_ID, Transport, VENDOR_ID};

const HIDRAW_CLASS: &str = "/sys/class/hidraw";
const DEVICE_ROOT: &str = "/dev";
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const REPORT_ID_NONE: u8 = 0;
const OUTPUT_BUFFER_SIZE: usize = PACKET_SIZE + 1;
const HID_MAX_DESCRIPTOR_SIZE: usize = 4096;
const BUS_USB: u32 = 0x03;

// Interface 3 exposes one unnumbered 64-byte input report and one unnumbered
// 64-byte output report on vendor usage page 0xff00. Requiring this exact
// descriptor prevents another HID interface with the same VID/PID from being
// opened accidentally.
const EXPECTED_REPORT_DESCRIPTOR: &[u8] = &[
    0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x19, 0x01, 0x29, 0x40, 0x15, 0x00, 0x26, 0xff, 0x00,
    0x75, 0x08, 0x95, 0x40, 0x81, 0x00, 0x19, 0x01, 0x29, 0x40, 0x91, 0x00, 0xc0,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub path: PathBuf,
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface_number: u8,
}

impl DeviceInfo {
    pub fn display_path(&self) -> String {
        self.path.display().to_string()
    }
}

pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    list_devices_from(Path::new(HIDRAW_CLASS), Path::new(DEVICE_ROOT))
}

fn list_devices_from(class_root: &Path, device_root: &Path) -> Result<Vec<DeviceInfo>> {
    let entries = match fs::read_dir(class_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(Error::Device(format!(
                "{}を列挙できません: {error}",
                class_root.display()
            )));
        }
    };

    let mut devices = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| device_info_from_sysfs(&entry.path(), device_root))
        .collect::<Vec<_>>();
    devices.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(devices)
}

fn device_info_from_sysfs(class_entry: &Path, device_root: &Path) -> Option<DeviceInfo> {
    let name = class_entry.file_name()?;
    if !name.to_string_lossy().starts_with("hidraw") {
        return None;
    }

    let device_path = fs::canonicalize(class_entry.join("device")).ok()?;
    let interface_number =
        u8::try_from(find_hex_attribute(&device_path, "bInterfaceNumber")?).ok()?;
    let vendor_id = find_hex_attribute(&device_path, "idVendor")?;
    let product_id = find_hex_attribute(&device_path, "idProduct")?;
    if interface_number != HID_INTERFACE || vendor_id != VENDOR_ID || product_id != PRODUCT_ID {
        return None;
    }

    let path = device_root.join(name);
    if !path.exists() {
        return None;
    }
    Some(DeviceInfo {
        path,
        vendor_id,
        product_id,
        interface_number,
    })
}

fn find_hex_attribute(start: &Path, attribute: &str) -> Option<u16> {
    start.ancestors().find_map(|ancestor| {
        let value = fs::read_to_string(ancestor.join(attribute)).ok()?;
        u16::from_str_radix(value.trim(), 16).ok()
    })
}

/// Holds an advisory, exclusive lock on the opened device until drop.
/// Other cooperating openers fail immediately, including through symlinks.
pub struct HidrawTransport {
    io: HidrawIo,
    info: DeviceInfo,
}

impl HidrawTransport {
    /// Opens the only connected supported hidraw interface.
    pub fn open() -> Result<Self> {
        let devices = list_devices()?;
        match devices.as_slice() {
            [] => Err(Error::Device(
                "USB IR Remote Controller Advanceのhidraw interfaceが見つかりません".into(),
            )),
            [device] => Self::open_path(&device.path),
            _ => {
                let choices = devices
                    .iter()
                    .map(DeviceInfo::display_path)
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(Error::Device(format!(
                    "複数のデバイスがあります。--device PATHで選択してください: {choices}"
                )))
            }
        }
    }

    /// Opens and validates a selected hidraw device or a stable udev symlink.
    pub fn open_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if !path.is_absolute() {
            return Err(Error::Device(format!(
                "hidraw deviceは絶対pathで指定してください: {}",
                path.display()
            )));
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| {
                Error::Device(format!(
                    "{}をread/writeで開けません（udevルールと接続状態を確認してください）: {error}",
                    path.display()
                ))
            })?;
        lock_device(&file, path)?;
        validate_open_device(&file, path)?;

        Ok(Self {
            io: HidrawIo { file },
            info: DeviceInfo {
                path: path.to_path_buf(),
                vendor_id: VENDOR_ID,
                product_id: PRODUCT_ID,
                interface_number: HID_INTERFACE,
            },
        })
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }
}

// Lock the descriptor used for I/O, not the user-supplied pathname. The
// kernel releases the lock on last close, including on validation failure.
fn lock_device(file: &File, path: &Path) -> Result<()> {
    // SAFETY: file owns a live fd and both flags are valid for flock(2).
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock {
        Err(Error::Device(format!("{}は使用中です", path.display())))
    } else {
        Err(Error::Device(format!(
            "{}の排他ロックを取得できません: {error}",
            path.display()
        )))
    }
}

impl Transport for HidrawTransport {
    fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        exchange_report(&mut self.io, request)
    }
}

trait ReportIo {
    fn write_report(&mut self, report: &[u8]) -> Result<usize>;
    fn read_report(&mut self, response: &mut [u8], timeout: Duration) -> Result<usize>;
}

struct HidrawIo {
    file: File,
}

impl ReportIo for HidrawIo {
    fn write_report(&mut self, report: &[u8]) -> Result<usize> {
        loop {
            match self.file.write(report) {
                Ok(written) => return Ok(written),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(Error::Device(format!(
                        "hidraw output reportを書き込めません: {error}"
                    )));
                }
            }
        }
    }

    fn read_report(&mut self, response: &mut [u8], timeout: Duration) -> Result<usize> {
        wait_until_readable(&self.file, timeout)?;
        loop {
            match self.file.read(response) {
                Ok(0) => return Err(Error::Device("hidrawが応答前に閉じられました".into())),
                Ok(read) => return Ok(read),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(Error::Device(format!(
                        "hidraw input reportを読み出せません: {error}"
                    )));
                }
            }
        }
    }
}

fn exchange_report(io: &mut impl ReportIo, request: &[u8]) -> Result<Vec<u8>> {
    if request.is_empty() || request.len() > PACKET_SIZE {
        return Err(Error::Device(format!(
            "hidraw requestは1〜{PACKET_SIZE}バイトで指定してください（{}バイト）",
            request.len()
        )));
    }

    // The descriptor has no Report ID. hidraw still requires byte zero to be
    // the report number, followed by the complete fixed-size output report.
    let mut output = [0_u8; OUTPUT_BUFFER_SIZE];
    output[0] = REPORT_ID_NONE;
    output[1..1 + request.len()].copy_from_slice(request);
    let written = io.write_report(&output)?;
    if written != output.len() {
        return Err(Error::ShortWrite {
            expected: output.len(),
            actual: written,
        });
    }

    let mut response = [0_u8; PACKET_SIZE];
    let read = io.read_report(&mut response, IO_TIMEOUT)?;
    Ok(response[..read].to_vec())
}

fn wait_until_readable(file: &File, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timeout_error(timeout));
        }
        let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as i32;
        let mut descriptor = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: descriptor points to one initialized pollfd and remains valid
        // for the duration of this call.
        let result = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
        if result == 0 {
            return Err(timeout_error(timeout));
        }
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(Error::Device(format!(
                "hidraw応答を待機できません: {error}"
            )));
        }
        if descriptor.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Err(Error::Device(format!(
                "hidrawの接続が失われました（poll revents=0x{:x}）",
                descriptor.revents
            )));
        }
        if descriptor.revents & libc::POLLIN != 0 {
            return Ok(());
        }
    }
}

fn timeout_error(timeout: Duration) -> Error {
    Error::Device(format!(
        "hidraw応答が{}秒以内に到着しませんでした",
        timeout.as_secs()
    ))
}

#[repr(C)]
struct HidrawReportDescriptor {
    size: u32,
    value: [u8; HID_MAX_DESCRIPTOR_SIZE],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct HidrawDevInfo {
    bustype: u32,
    vendor: i16,
    product: i16,
}

fn validate_open_device(file: &File, path: &Path) -> Result<()> {
    let mut raw_info = HidrawDevInfo {
        bustype: 0,
        vendor: 0,
        product: 0,
    };
    ioctl_read(file, hid_iocgrawinfo(), &mut raw_info).map_err(|error| {
        Error::Device(format!(
            "{}のHID identityを取得できません: {error}",
            path.display()
        ))
    })?;
    if raw_info.bustype != BUS_USB
        || raw_info.vendor as u16 != VENDOR_ID
        || raw_info.product as u16 != PRODUCT_ID
    {
        return Err(Error::Device(format!(
            "{}は対応するUSB HIDではありません（bus={}, VID:PID={:04x}:{:04x}）",
            path.display(),
            raw_info.bustype,
            raw_info.vendor as u16,
            raw_info.product as u16
        )));
    }

    let mut descriptor_size = 0_i32;
    ioctl_read(file, hid_iocgrdescsize(), &mut descriptor_size).map_err(|error| {
        Error::Device(format!(
            "{}のHID report descriptor長を取得できません: {error}",
            path.display()
        ))
    })?;
    if descriptor_size <= 0 || descriptor_size as usize > HID_MAX_DESCRIPTOR_SIZE {
        return Err(Error::Device(format!(
            "{}のHID report descriptor長が不正です: {descriptor_size}",
            path.display()
        )));
    }

    let mut descriptor = HidrawReportDescriptor {
        size: descriptor_size as u32,
        value: [0; HID_MAX_DESCRIPTOR_SIZE],
    };
    ioctl_read(file, hid_iocgrdesc(), &mut descriptor).map_err(|error| {
        Error::Device(format!(
            "{}のHID report descriptorを取得できません: {error}",
            path.display()
        ))
    })?;
    let actual = &descriptor.value[..descriptor_size as usize];
    if actual != EXPECTED_REPORT_DESCRIPTOR {
        return Err(Error::Device(format!(
            "{}は期待する赤外線用HID interfaceではありません（descriptor {} bytes）",
            path.display(),
            actual.len()
        )));
    }
    Ok(())
}

fn ioctl_read<T>(file: &File, request: libc::c_ulong, value: &mut T) -> io::Result<()> {
    // SAFETY: request is one of the fixed-size HIDRAW read ioctls and value
    // points to the matching writable repr(C) object for the whole call.
    let result = unsafe { libc::ioctl(file.as_raw_fd(), request, value as *mut T) };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

const IOC_NRBITS: u32 = 8;
const IOC_TYPEBITS: u32 = 8;
const IOC_SIZEBITS: u32 = 14;
const IOC_NRSHIFT: u32 = 0;
const IOC_TYPESHIFT: u32 = IOC_NRSHIFT + IOC_NRBITS;
const IOC_SIZESHIFT: u32 = IOC_TYPESHIFT + IOC_TYPEBITS;
const IOC_DIRSHIFT: u32 = IOC_SIZESHIFT + IOC_SIZEBITS;
const IOC_READ: u32 = 2;

const fn ior<T>(kind: u8, number: u8) -> libc::c_ulong {
    ((IOC_READ << IOC_DIRSHIFT)
        | ((kind as u32) << IOC_TYPESHIFT)
        | ((number as u32) << IOC_NRSHIFT)
        | ((std::mem::size_of::<T>() as u32) << IOC_SIZESHIFT)) as libc::c_ulong
}

const fn hid_iocgrdescsize() -> libc::c_ulong {
    ior::<libc::c_int>(b'H', 0x01)
}

const fn hid_iocgrdesc() -> libc::c_ulong {
    ior::<HidrawReportDescriptor>(b'H', 0x02)
}

const fn hid_iocgrawinfo() -> libc::c_ulong {
    ior::<HidrawDevInfo>(b'H', 0x03)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::os::unix::fs::symlink;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Default)]
    struct MockIo {
        writes: Vec<Vec<u8>>,
        responses: VecDeque<Vec<u8>>,
        short_write: Option<usize>,
    }

    impl ReportIo for MockIo {
        fn write_report(&mut self, report: &[u8]) -> Result<usize> {
            self.writes.push(report.to_vec());
            Ok(self.short_write.unwrap_or(report.len()))
        }

        fn read_report(&mut self, response: &mut [u8], _timeout: Duration) -> Result<usize> {
            let next = self
                .responses
                .pop_front()
                .ok_or_else(|| Error::Device("mock response missing".into()))?;
            response[..next.len()].copy_from_slice(&next);
            Ok(next.len())
        }
    }

    #[test]
    fn adds_zero_report_id_and_pads_to_fixed_output_size() {
        let mut io = MockIo {
            responses: VecDeque::from([vec![0x56, b'1', b'.', b'0', 0]]),
            ..MockIo::default()
        };
        let response = exchange_report(&mut io, &[0x56]).unwrap();
        assert_eq!(response, [0x56, b'1', b'.', b'0', 0]);
        assert_eq!(io.writes.len(), 1);
        assert_eq!(io.writes[0].len(), OUTPUT_BUFFER_SIZE);
        assert_eq!(io.writes[0][0], REPORT_ID_NONE);
        assert_eq!(io.writes[0][1], 0x56);
        assert!(io.writes[0][2..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn rejects_empty_oversized_and_short_writes() {
        let mut io = MockIo::default();
        assert!(exchange_report(&mut io, &[]).is_err());
        assert!(exchange_report(&mut io, &[0; PACKET_SIZE + 1]).is_err());

        io.short_write = Some(10);
        let error = exchange_report(&mut io, &[0x31]).unwrap_err();
        assert_eq!(
            error,
            Error::ShortWrite {
                expected: OUTPUT_BUFFER_SIZE,
                actual: 10
            }
        );
    }

    #[test]
    fn enumerates_only_the_expected_usb_interface() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("bto-ir-hidraw-{nonce}"));
        let class_root = root.join("sys/class/hidraw");
        let device_root = root.join("dev");
        fs::create_dir_all(&class_root).unwrap();
        fs::create_dir_all(&device_root).unwrap();

        create_fake_hidraw(
            &root,
            &class_root,
            &device_root,
            "hidraw7",
            "03",
            "22ea",
            "003a",
        );
        create_fake_hidraw(
            &root,
            &class_root,
            &device_root,
            "hidraw8",
            "02",
            "22ea",
            "003a",
        );
        create_fake_hidraw(
            &root,
            &class_root,
            &device_root,
            "hidraw9",
            "03",
            "1234",
            "003a",
        );

        let devices = list_devices_from(&class_root, &device_root).unwrap();
        assert_eq!(
            devices,
            [DeviceInfo {
                path: device_root.join("hidraw7"),
                vendor_id: VENDOR_ID,
                product_id: PRODUCT_ID,
                interface_number: HID_INTERFACE,
            }]
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn create_fake_hidraw(
        root: &Path,
        class_root: &Path,
        device_root: &Path,
        name: &str,
        interface: &str,
        vendor: &str,
        product: &str,
    ) {
        let usb_device = root.join(format!("sys/devices/{name}/usb-device"));
        let usb_interface = usb_device.join("usb-interface");
        let hid_device = usb_interface.join("hid-device");
        fs::create_dir_all(&hid_device).unwrap();
        fs::write(usb_device.join("idVendor"), vendor).unwrap();
        fs::write(usb_device.join("idProduct"), product).unwrap();
        fs::write(usb_interface.join("bInterfaceNumber"), interface).unwrap();
        fs::create_dir_all(class_root.join(name)).unwrap();
        symlink(&hid_device, class_root.join(name).join("device")).unwrap();
        fs::write(device_root.join(name), []).unwrap();
    }
}
