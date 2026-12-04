//! USB storage and discs on Windows: present USB devices whose compatible
//! IDs name the mass storage class (also while the rule keeps their driver
//! from starting), and each CD/DVD drive letter that holds a disc.

use std::{io, mem, os::windows::fs::OpenOptionsExt, os::windows::io::AsRawHandle, ptr};

use winapi::{
    shared::winerror::{ERROR_INVALID_DATA, ERROR_NO_MORE_ITEMS},
    um::{
        cfgmgr32::MAX_DEVICE_ID_LEN,
        handleapi::INVALID_HANDLE_VALUE,
        setupapi::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
            SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW, DIGCF_ALLCLASSES,
            DIGCF_PRESENT, HDEVINFO, SPDRP_COMPATIBLEIDS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME,
            SP_DEVINFO_DATA,
        },
    },
};

use super::{Drive, Kind};

const USB_STORAGE_ID: &str = r"USB\Class_08";
const DRIVE_CDROM: u32 = 5;
const IOCTL_STORAGE_CHECK_VERIFY2: u32 = 0x002D_0800;

#[repr(C)]
struct DevPropKey {
    fmtid: [u8; 16],
    pid: u32,
}

/// DEVPKEY_Device_BusReportedDeviceDesc {540b947e-8b40-45bc-a8a2-6a0b894cbda2}, 4:
/// the name the drive gives itself
const BUS_REPORTED_NAME: DevPropKey = DevPropKey {
    fmtid: [
        0x7e, 0x94, 0x0b, 0x54, 0x40, 0x8b, 0xbc, 0x45, 0xa8, 0xa2, 0x6a, 0x0b, 0x89, 0x4c, 0xbd,
        0xa2,
    ],
    pid: 4,
};

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetDevicePropertyW(
        set: HDEVINFO,
        data: *mut SP_DEVINFO_DATA,
        key: *const DevPropKey,
        kind: *mut u32,
        buffer: *mut u8,
        size: u32,
        required: *mut u32,
        flags: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        name_size: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        fs_name: *mut u16,
        fs_name_size: u32,
    ) -> i32;
}

struct DeviceInfo(HDEVINFO);

impl Drop for DeviceInfo {
    fn drop(&mut self) {
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end]).trim().to_owned()
}

/// VID_0781&PID_5583 out of a USB instance ID
pub fn ids_of(instance: &str) -> (Option<u16>, Option<u16>) {
    let upper = instance.to_ascii_uppercase();
    let find = |tag: &str| {
        let at = upper.find(tag)? + tag.len();
        u16::from_str_radix(upper.get(at..at + 4)?, 16).ok()
    };
    (find("VID_"), find("PID_"))
}

fn property(set: &DeviceInfo, node: &mut SP_DEVINFO_DATA, which: u32) -> Option<String> {
    let mut buffer = [0u16; 512];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            set.0,
            node,
            which,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 2) as u32,
            ptr::null_mut(),
        )
    };
    (ok != 0).then(|| text(&buffer)).filter(|t| !t.is_empty())
}

fn usb_storage() -> io::Result<Vec<Drive>> {
    let enumerator = [b'U' as u16, b'S' as u16, b'B' as u16, 0];
    let handle = unsafe {
        SetupDiGetClassDevsW(
            ptr::null(),
            enumerator.as_ptr(),
            ptr::null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let set = DeviceInfo(handle);
    let mut out = Vec::new();
    for index in 0.. {
        let mut node: SP_DEVINFO_DATA = unsafe { mem::zeroed() };
        node.cbSize = mem::size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut node) } == 0 {
            let err = io::Error::last_os_error();
            return if err.raw_os_error() == Some(ERROR_NO_MORE_ITEMS as i32) {
                Ok(out)
            } else {
                Err(err)
            };
        }
        let mut ids = [0u16; 1024];
        if unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set.0,
                &mut node,
                SPDRP_COMPATIBLEIDS,
                ptr::null_mut(),
                ids.as_mut_ptr().cast(),
                (ids.len() * 2) as u32,
                ptr::null_mut(),
            )
        } == 0
        {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_INVALID_DATA as i32) {
                continue;
            }
            return Err(err);
        }
        let storage = ids
            .split(|ch| *ch == 0)
            .take_while(|id| !id.is_empty())
            .any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(USB_STORAGE_ID));
        if !storage {
            continue;
        }
        let mut instance = [0u16; MAX_DEVICE_ID_LEN];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                set.0,
                &mut node,
                instance.as_mut_ptr(),
                instance.len() as u32,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let instance = text(&instance);
        let mut name = [0u16; 256];
        let mut kind = 0u32;
        let reported = unsafe {
            SetupDiGetDevicePropertyW(
                set.0,
                &mut node,
                &BUS_REPORTED_NAME,
                &mut kind,
                name.as_mut_ptr().cast(),
                (name.len() * 2) as u32,
                ptr::null_mut(),
                0,
            )
        } != 0;
        let label = if reported { Some(text(&name)) } else { None }
            .filter(|t| !t.is_empty())
            .or_else(|| property(&set, &mut node, SPDRP_FRIENDLYNAME))
            .or_else(|| property(&set, &mut node, SPDRP_DEVICEDESC))
            .unwrap_or_default();
        let (vendor_id, product_id) = ids_of(&instance);
        out.push(Drive {
            kind: Kind::Usb,
            key: instance,
            vendor_id,
            product_id,
            label,
        });
    }
    unreachable!()
}

/// Whether the drive \\.\X: holds a disc. Opening it with no access
/// rights works also where a policy denies reading discs.
fn holds_disc(letter: char) -> bool {
    let Ok(file) = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\{letter}:"))
    else {
        return false;
    };
    let mut returned = 0;
    unsafe {
        winapi::um::ioapiset::DeviceIoControl(
            file.as_raw_handle().cast(),
            IOCTL_STORAGE_CHECK_VERIFY2,
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        ) != 0
    }
}

fn discs() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for (bit, letter) in ('A'..='Z').enumerate() {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let root: Vec<u16> = format!(r"{letter}:\").encode_utf16().chain([0]).collect();
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_CDROM {
            continue;
        }
        let mut name = [0u16; 261];
        let mut serial = 0u32;
        let read = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                &mut serial,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                0,
            )
        } != 0;
        if !read && !holds_disc(letter) {
            continue;
        }
        out.push(Drive {
            kind: Kind::Disc,
            key: format!("{letter}:{serial:08x}"),
            vendor_id: None,
            product_id: None,
            label: if read { text(&name) } else { String::new() },
        });
    }
    out
}

pub fn scan() -> Result<Vec<Drive>, String> {
    let mut out = usb_storage().map_err(|err| format!("USB devices: {err}"))?;
    out.extend(discs());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_and_product_come_from_the_instance_id() {
        assert_eq!(
            ids_of(r"USB\VID_0781&PID_5583\4C530001090101115015"),
            (Some(0x0781), Some(0x5583))
        );
        assert_eq!(ids_of(r"usb\vid_0951&pid_1666&mi_00\7&1"), (Some(0x0951), Some(0x1666)));
        assert_eq!(ids_of(r"USB\ROOT_HUB30\4&1"), (None, None));
    }
}
