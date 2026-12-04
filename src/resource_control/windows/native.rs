use std::{io, mem, ptr};

use winapi::{
    shared::{
        cfg::{CM_PROB_DRIVER_BLOCKED, CM_PROB_FAILED_INSTALL, DN_STARTED},
        winerror::{ERROR_INVALID_DATA, ERROR_NO_MORE_ITEMS},
    },
    um::{
        cfgmgr32::{
            CM_Disable_DevNode, CM_Enable_DevNode, CM_Get_DevNode_Status, CM_Get_Parent,
            CM_Reenumerate_DevNode, CM_DISABLE_UI_NOT_OK, CR_SUCCESS, MAX_DEVICE_ID_LEN,
        },
        handleapi::INVALID_HANDLE_VALUE,
        setupapi::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
            SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW, DIGCF_ALLCLASSES,
            DIGCF_PRESENT, HDEVINFO, SPDRP_COMPATIBLEIDS, SP_DEVINFO_DATA,
        },
    },
};
use winreg::{
    enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_SZ},
    RegKey,
};

use super::{Changed, StorageDevice, System, Value, USB_STORAGE_ID};

fn state_key() -> String {
    format!(r"SOFTWARE\{}\ResourceControl", crate::get_app_name())
}

pub fn load_changed() -> Result<Changed, String> {
    let key = open(&state_key(), KEY_READ).map_err(|err| err.to_string())?;
    match key.map(|key| key.get_value::<String, _>("Changed")) {
        Some(Ok(text)) => serde_json::from_str(&text).map_err(|err| err.to_string()),
        Some(Err(err)) if err.kind() != io::ErrorKind::NotFound => Err(err.to_string()),
        _ => Ok(Changed::default()),
    }
}

pub struct LocalMachine;

fn open(key: &str, flags: u32) -> io::Result<Option<RegKey>> {
    match RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(key, flags | KEY_WOW64_64KEY) {
        Ok(key) => Ok(Some(key)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn create(key: &str) -> io::Result<RegKey> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .create_subkey_with_flags(key, KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY)
        .map(|(key, _)| key)
}

impl System for LocalMachine {
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, String> {
        let Some(key) = open(key, KEY_READ).map_err(|err| err.to_string())? else {
            return Ok(None);
        };
        let raw = match key.get_raw_value(name) {
            Ok(raw) => raw,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };
        match raw.vtype {
            REG_DWORD => key.get_value(name).map(Value::Dword),
            REG_SZ => key.get_value(name).map(Value::String),
            _ => return Err(format!("Unsupported registry type for {name}")),
        }
        .map(Some)
        .map_err(|err| err.to_string())
    }

    fn key_exists(&self, key: &str) -> bool {
        matches!(open(key, KEY_READ), Ok(Some(_)))
    }

    fn subkeys(&self, key: &str) -> Result<Vec<String>, String> {
        let Some(key) = open(key, KEY_READ).map_err(|err| err.to_string())? else {
            return Ok(Vec::new());
        };
        key.enum_keys()
            .map(|entry| entry.map_err(|err| err.to_string()))
            .collect()
    }

    fn delete_key(&mut self, key: &str) -> Result<(), String> {
        let (parent, name) = key.rsplit_once('\\').ok_or("no parent key")?;
        let Some(parent) = open(parent, KEY_READ | KEY_SET_VALUE).map_err(|err| err.to_string())?
        else {
            return Ok(());
        };
        // Not recursive: a key that got values or subkeys meanwhile stays
        match parent.delete_subkey_with_flags(name, KEY_WOW64_64KEY) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(format!("{key}: {err}")),
            _ => Ok(()),
        }
    }

    fn names(&self, key: &str) -> Result<Vec<String>, String> {
        let Some(key) = open(key, KEY_READ).map_err(|err| err.to_string())? else {
            return Ok(Vec::new());
        };
        key.enum_values()
            .map(|entry| entry.map(|(name, _)| name).map_err(|err| err.to_string()))
            .collect()
    }

    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), String> {
        let key = create(key).map_err(|err| err.to_string())?;
        match value {
            Value::Dword(value) => key.set_value(name, value),
            Value::String(value) => key.set_value(name, value),
        }
        .map_err(|err| err.to_string())
    }

    fn delete(&mut self, key: &str, name: &str) -> Result<(), String> {
        let Some(key) = open(key, KEY_SET_VALUE).map_err(|err| err.to_string())? else {
            return Ok(());
        };
        match key.delete_value(name) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err.to_string()),
            _ => Ok(()),
        }
    }

    fn storage_devices(&self) -> Result<Vec<StorageDevice>, String> {
        storage_devices().map_err(|err| format!("USB device enumeration: {err}"))
    }

    fn disable(&mut self, device: &StorageDevice) -> Result<(), String> {
        cm("Disable USB storage", unsafe {
            CM_Disable_DevNode(device.node, CM_DISABLE_UI_NOT_OK)
        })
    }

    fn enable(&mut self, device: &StorageDevice) -> Result<(), String> {
        cm("Enable USB storage", unsafe {
            CM_Enable_DevNode(device.node, 0)
        })
    }

    fn rescan(&mut self, device: &StorageDevice) -> Result<(), String> {
        let mut parent = 0;
        cm("Find USB parent", unsafe {
            CM_Get_Parent(&mut parent, device.node, 0)
        })?;
        cm("Rescan USB storage", unsafe {
            CM_Reenumerate_DevNode(parent, 0)
        })
    }

    fn save(&mut self, changed: &Changed) -> Result<(), String> {
        let value = serde_json::to_string(changed).map_err(|err| err.to_string())?;
        create(&state_key())
            .and_then(|key| key.set_value("Changed", &value))
            .map_err(|err| format!("Could not record device policy changes: {err}"))
    }

    fn system_disk_on_usb(&self) -> Result<bool, String> {
        let drive = std::env::var("SystemDrive")
            .ok()
            .filter(|drive| drive.len() == 2 && drive.ends_with(':'))
            .unwrap_or_else(|| "C:".to_owned());
        bus_type(&format!(r"\\.\{drive}"))
            .map(|bus| bus == BUS_TYPE_USB)
            .map_err(|err| format!("{drive}: {err}"))
    }

    fn system_disk_encrypted(&self) -> Result<bool, String> {
        bitlocker_on()
    }

    fn disk_health(&self) -> Option<Result<Vec<crate::resource_control::health::Disk>, String>> {
        super::health::disks()
    }

    fn user_limits(&mut self, limits: &crate::resource_control::UserLimits) -> crate::resource_control::Outcome {
        super::limits::apply(limits)
    }

    fn disk_quota(&mut self, bytes: Option<u64>) -> crate::resource_control::Outcome {
        super::quota::apply(bytes)
    }

    fn allowed_programs(&mut self, allowed: &[String]) -> crate::resource_control::Outcome {
        super::programs::apply(allowed)
    }
}

/// BitLocker's protection status of the Windows drive, read once in five
/// minutes at most: the hotplug turns apply the rules more often.
fn bitlocker_on() -> Result<bool, String> {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    static LAST: Mutex<Option<(Instant, Result<bool, String>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|err| err.into_inner());
    if let Some((at, result)) = last.as_ref() {
        if at.elapsed() < Duration::from_secs(300) {
            return result.clone();
        }
    }
    // ProtectionStatus: 0 off, 1 on, 2 unknown (a locked volume). The
    // namespace is missing on editions without BitLocker.
    let result = crate::fleet::win::ps(
        "$v = Get-CimInstance -Namespace root/cimv2/Security/MicrosoftVolumeEncryption \
-ClassName Win32_EncryptableVolume -Filter \"DriveLetter='$env:SystemDrive'\" -ErrorAction Stop\n\
if (-not $v) { throw 'BitLocker does not know the Windows drive' }\n\
[int]$v.ProtectionStatus",
    )
    .and_then(|status| match status.trim() {
        "1" => Ok(true),
        "0" => Ok(false),
        other => Err(format!("BitLocker protection status {other}")),
    })
    .map_err(|err| err.lines().next().unwrap_or_default().to_owned());
    *last = Some((Instant::now(), result.clone()));
    result
}

/// STORAGE_BUS_TYPE BusTypeUsb
const BUS_TYPE_USB: u32 = 7;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002d_1400;

/// STORAGE_PROPERTY_QUERY for StorageDeviceProperty, PropertyStandardQuery
#[repr(C)]
struct PropertyQuery {
    property_id: u32,
    query_type: u32,
    additional: [u8; 4],
}

/// The fixed part of STORAGE_DEVICE_DESCRIPTOR
#[repr(C)]
#[derive(Default)]
struct DeviceDescriptor {
    version: u32,
    size: u32,
    device_type: u8,
    device_type_modifier: u8,
    removable_media: u8,
    command_queueing: u8,
    vendor_id_offset: u32,
    product_id_offset: u32,
    product_revision_offset: u32,
    serial_number_offset: u32,
    bus_type: u32,
    raw_properties_length: u32,
    raw_device_properties: [u8; 4],
}

/// The bus the disk of a volume (`\\.\C:`) is attached by.
fn bus_type(volume: &str) -> io::Result<u32> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    // No access rights: the query needs none, and the volume stays as it is
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(volume)?;
    let query = PropertyQuery {
        property_id: 0,
        query_type: 0,
        additional: [0; 4],
    };
    let mut descriptor = DeviceDescriptor::default();
    let mut returned = 0;
    let ok = unsafe {
        winapi::um::ioapiset::DeviceIoControl(
            file.as_raw_handle().cast(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&query as *const PropertyQuery).cast_mut().cast(),
            mem::size_of::<PropertyQuery>() as u32,
            (&mut descriptor as *mut DeviceDescriptor).cast(),
            mem::size_of::<DeviceDescriptor>() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // Up to and with BusType
    if (returned as usize) < mem::offset_of!(DeviceDescriptor, bus_type) + mem::size_of::<u32>() {
        return Err(io::Error::other("short storage descriptor"));
    }
    Ok(descriptor.bus_type)
}

fn cm(operation: &str, result: u32) -> Result<(), String> {
    if result == CR_SUCCESS {
        Ok(())
    } else {
        Err(format!("{operation} returned {result}"))
    }
}

struct DeviceInfo(HDEVINFO);

impl Drop for DeviceInfo {
    fn drop(&mut self) {
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn storage_devices() -> io::Result<Vec<StorageDevice>> {
    let usb = [b'U' as u16, b'S' as u16, b'B' as u16, 0];
    let handle = unsafe {
        SetupDiGetClassDevsW(
            ptr::null(),
            usb.as_ptr(),
            ptr::null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let handle = DeviceInfo(handle);
    let mut devices = Vec::new();
    for index in 0.. {
        let mut node: SP_DEVINFO_DATA = unsafe { mem::zeroed() };
        node.cbSize = mem::size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(handle.0, index, &mut node) } == 0 {
            let err = io::Error::last_os_error();
            return if err.raw_os_error() == Some(ERROR_NO_MORE_ITEMS as i32) {
                Ok(devices)
            } else {
                Err(err)
            };
        }
        // Compatible IDs are a REG_MULTI_SZ in native UTF-16.
        let mut buffer = [0u16; 1024];
        if unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                handle.0,
                &mut node,
                SPDRP_COMPATIBLEIDS,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 2) as u32,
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
        let storage = buffer
            .split(|ch| *ch == 0)
            .take_while(|id| !id.is_empty())
            .any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(USB_STORAGE_ID));
        if !storage {
            continue;
        }
        let mut instance = [0u16; MAX_DEVICE_ID_LEN];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                handle.0,
                &mut node,
                instance.as_mut_ptr(),
                instance.len() as u32,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let instance_id = String::from_utf16_lossy(&instance)
            .trim_end_matches('\0')
            .to_ascii_uppercase();
        let (mut status, mut problem) = (0, 0);
        let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node.DevInst, 0) };
        if result != CR_SUCCESS {
            return Err(io::Error::other(format!(
                "USB device status returned {result}"
            )));
        }
        devices.push(StorageDevice {
            instance_id,
            node: node.DevInst,
            started: status & DN_STARTED != 0,
            needs_install: matches!(problem, CM_PROB_FAILED_INSTALL | CM_PROB_DRIVER_BLOCKED),
        });
    }
    unreachable!()
}
