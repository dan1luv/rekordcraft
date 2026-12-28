//! Windows drives: which drive letters are external drives a player can read, and safe
//! removal of one, the way Explorer's "Eject" does it (the Plug and Play manager asks every
//! program holding the drive to let go, then stops the device).
//!
//! Plain FFI to kernel32, setupapi and cfgmgr32, which every Windows has; nothing here runs
//! on other systems.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1isize as Handle;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const OPEN_EXISTING: u32 = 3;
const FILE_SHARE_READ_WRITE: u32 = 3;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
const DIGCF_PRESENT: u32 = 0x2;
const DIGCF_DEVICEINTERFACE: u32 = 0x10;
const CR_SUCCESS: u32 = 0;

/// `STORAGE_BUS_TYPE` values of drives that are plugged in from outside: 1394, USB, SD, MMC.
const EXTERNAL_BUSES: [u32; 4] = [0x4, 0x7, 0xC, 0xD];

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `GUID_DEVINTERFACE_DISK`.
const DISK_INTERFACE: Guid = Guid(0x53f5_6307, 0xb6bf, 0x11d0, [0x94, 0xf2, 0x00, 0xa0, 0xc9, 0x1e, 0xfb, 0x8b]);

#[repr(C)]
struct DeviceInterfaceData {
    size: u32,
    class: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct DevInfoData {
    size: u32,
    class: Guid,
    dev_inst: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Default)]
struct DeviceNumber {
    device_type: u32,
    number: u32,
    partition: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(root: *const u16, name: *mut u16, name_size: u32, serial: *mut u32, longest: *mut u32, flags: *mut u32, system: *mut u16, system_size: u32) -> i32;
    fn GetErrorMode() -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void, disposition: u32, flags: u32, template: Handle) -> Handle;
    fn DeviceIoControl(device: Handle, code: u32, input: *const c_void, input_size: u32, output: *mut c_void, output_size: u32, returned: *mut u32, overlapped: *mut c_void) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(class: *const Guid, enumerator: *const u16, parent: *mut c_void, flags: u32) -> Handle;
    fn SetupDiEnumDeviceInterfaces(set: Handle, info: *const DevInfoData, class: *const Guid, index: u32, data: *mut DeviceInterfaceData) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(set: Handle, data: *const DeviceInterfaceData, detail: *mut c_void, size: u32, required: *mut u32, info: *mut DevInfoData) -> i32;
    fn SetupDiDestroyDeviceInfoList(set: Handle) -> i32;
}

#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Get_Parent(parent: *mut u32, dev_inst: u32, flags: u32) -> u32;
    fn CM_Request_Device_EjectW(dev_inst: u32, veto_type: *mut i32, veto_name: *mut u16, name_length: u32, flags: u32) -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// The name of a drive's file system (`FAT32`, `NTFS`); empty when the drive does not say.
pub(crate) fn file_system(root: &Path) -> String {
    let root: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut name = [0u16; 64];
    let none = std::ptr::null_mut();
    let ok = unsafe { GetVolumeInformationW(root.as_ptr(), none, 0, none.cast(), none.cast(), none.cast(), name.as_mut_ptr(), name.len() as u32) };
    if ok == 0 {
        return String::new();
    }
    String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())])
}

/// An open device, closed when dropped.
struct Device(Handle);

impl Device {
    /// Opened for queries only: no read or write access, so no administrator rights needed.
    fn open(path: &[u16]) -> Option<Self> {
        let h = unsafe { CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ_WRITE, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
        (h != INVALID_HANDLE).then_some(Self(h))
    }

    fn number(&self) -> Option<DeviceNumber> {
        let mut n = DeviceNumber::default();
        let mut got = 0u32;
        let size = std::mem::size_of::<DeviceNumber>() as u32;
        let ok = unsafe { DeviceIoControl(self.0, IOCTL_STORAGE_GET_DEVICE_NUMBER, std::ptr::null(), 0, (&raw mut n).cast(), size, &mut got, std::ptr::null_mut()) };
        (ok != 0).then_some(n)
    }

    /// `STORAGE_DEVICE_DESCRIPTOR.BusType`.
    fn bus_type(&self) -> Option<u32> {
        // STORAGE_PROPERTY_QUERY: StorageDeviceProperty, PropertyStandardQuery.
        let query = [0u32; 3];
        let mut out = [0u32; 256];
        let mut got = 0u32;
        let ok = unsafe {
            DeviceIoControl(self.0, IOCTL_STORAGE_QUERY_PROPERTY, query.as_ptr().cast(), 12, out.as_mut_ptr().cast(), 1024, &mut got, std::ptr::null_mut())
        };
        // BusType sits at byte 28 of the descriptor.
        (ok != 0 && got >= 32).then_some(out[7])
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// `\\.\E:` for `E:\`.
fn volume_path(root: &Path) -> Option<Vec<u16>> {
    let s = root.to_string_lossy();
    let letter = s.chars().next().filter(char::is_ascii_alphabetic)?;
    (s.get(1..2) == Some(":")).then(|| wide(&format!("\\\\.\\{letter}:")))
}

/// Have calls on a drive without a disk (an empty card reader) fail at once. By default Windows
/// stops the thread and asks for a disk in a dialog.
pub fn no_disk_dialogs() {
    const FAIL_CRITICAL_ERRORS: u32 = 0x1;
    unsafe { SetErrorMode(GetErrorMode() | FAIL_CRITICAL_ERRORS) };
}

/// Whether a drive letter's root is an external drive: a removable drive (USB stick, SD
/// card), or a fixed one on an external bus (USB, FireWire, SD; an SSD in a USB case reports
/// itself fixed). Internal disks, network shares and optical drives are not.
pub fn is_external(root: &Path) -> bool {
    let root_w = wide(&root.to_string_lossy());
    match unsafe { GetDriveTypeW(root_w.as_ptr()) } {
        DRIVE_REMOVABLE => true,
        DRIVE_FIXED => volume_path(root).and_then(|p| Device::open(&p)).and_then(|d| d.bus_type()).is_some_and(|b| EXTERNAL_BUSES.contains(&b)),
        _ => false,
    }
}

/// The Plug and Play device of the disk behind a volume: the disk interface whose device
/// number is the volume's.
fn disk_dev_inst(volume: &Device) -> Option<u32> {
    let want = volume.number()?;
    let set = unsafe { SetupDiGetClassDevsW(&DISK_INTERFACE, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) };
    if set == INVALID_HANDLE {
        return None;
    }
    let mut found = None;
    for index in 0.. {
        let mut data = DeviceInterfaceData { size: std::mem::size_of::<DeviceInterfaceData>() as u32, class: DISK_INTERFACE, flags: 0, reserved: 0 };
        if unsafe { SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &DISK_INTERFACE, index, &mut data) } == 0 {
            break;
        }
        // SP_DEVICE_INTERFACE_DETAIL_DATA_W: cbSize, then the path; cbSize counts the
        // structure as the compiler lays it out (8 on 64-bit Windows, 6 on 32-bit).
        let mut detail = [0u32; 512];
        detail[0] = if cfg!(target_pointer_width = "64") { 8 } else { 6 };
        let mut info = DevInfoData { size: std::mem::size_of::<DevInfoData>() as u32, class: DISK_INTERFACE, dev_inst: 0, reserved: 0 };
        let ok = unsafe { SetupDiGetDeviceInterfaceDetailW(set, &data, detail.as_mut_ptr().cast(), 2048, std::ptr::null_mut(), &mut info) };
        if ok == 0 {
            continue;
        }
        let path: &[u16] = unsafe { std::slice::from_raw_parts(detail.as_ptr().cast::<u16>().add(2), 1022) };
        let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        let path: Vec<u16> = path[..end].iter().copied().chain(Some(0)).collect();
        let same = Device::open(&path).and_then(|d| d.number()).is_some_and(|n| n.number == want.number && n.device_type == want.device_type);
        if same {
            found = Some(info.dev_inst);
            break;
        }
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    found
}

/// Safely remove the drive at `root`: Ok(true) when removed, Ok(false) when its device could
/// not be found (the caller may try another way), Err when Windows refused, naming what kept
/// it (a program with a file open on it) where Windows says.
pub fn eject(root: &Path) -> anyhow::Result<bool> {
    let Some(volume) = volume_path(root).and_then(|p| Device::open(&p)) else { return Ok(false) };
    let Some(disk) = disk_dev_inst(&volume) else { return Ok(false) };
    drop(volume);
    // The disk's parent is the USB (or card reader) device that is removed as a whole.
    let mut parent = 0u32;
    if unsafe { CM_Get_Parent(&mut parent, disk, 0) } != CR_SUCCESS {
        return Ok(false);
    }
    let mut last = String::new();
    // Windows may veto while a program is still letting go of the drive: try a few times.
    for _ in 0..3 {
        let mut veto = 0i32;
        let mut name = [0u16; 260];
        let r = unsafe { CM_Request_Device_EjectW(parent, &mut veto, name.as_mut_ptr(), name.len() as u32, 0) };
        if r == CR_SUCCESS && veto == 0 {
            return Ok(true);
        }
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        let who = String::from_utf16_lossy(&name[..end]);
        last = if who.is_empty() { format!("Windows refused to remove the drive (code {r}, veto {veto})") } else { format!("the drive is in use: {who}") };
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    anyhow::bail!(last)
}
