//! USB storage and discs on macOS, from the IOKit registry: USB devices
//! with a mass storage interface (class 8), and disc media (IOCDMedia,
//! IODVDMedia, IOBDMedia), which exist only while a disc is in a drive.

use std::ffi::{c_char, c_void, CString};

use core_foundation::{
    base::{CFType, TCFType},
    number::CFNumber,
    string::CFString,
};

use super::{Drive, Kind};

type IoObject = u32;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(main_port: u32, matching: *mut c_void, iterator: *mut IoObject) -> i32;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IORegistryEntryGetParentEntry(entry: IoObject, plane: *const c_char, parent: *mut IoObject) -> i32;
    fn IORegistryEntryGetRegistryEntryID(entry: IoObject, id: *mut u64) -> i32;
}

struct Object(IoObject);

impl Drop for Object {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

fn property(entry: IoObject, key: &str) -> Option<CFType> {
    let key = CFString::new(key);
    let value = unsafe {
        IORegistryEntryCreateCFProperty(entry, key.as_concrete_TypeRef().cast(), std::ptr::null(), 0)
    };
    (!value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
}

fn number(entry: IoObject, key: &str) -> Option<i64> {
    property(entry, key)?.downcast::<CFNumber>()?.to_i64()
}

fn text(entry: IoObject, key: &str) -> Option<String> {
    Some(property(entry, key)?.downcast::<CFString>()?.to_string())
}

fn entry_id(entry: IoObject) -> u64 {
    let mut id = 0;
    unsafe { IORegistryEntryGetRegistryEntryID(entry, &mut id) };
    id
}

/// Each object of an IOKit class.
fn each(class: &str, mut f: impl FnMut(IoObject)) -> Result<(), String> {
    let name = CString::new(class).map_err(|err| err.to_string())?;
    let matching = unsafe { IOServiceMatching(name.as_ptr()) };
    if matching.is_null() {
        return Err(format!("IOServiceMatching {class}"));
    }
    let mut iterator = 0;
    // Takes the matching dictionary
    let rc = unsafe { IOServiceGetMatchingServices(0, matching, &mut iterator) };
    if rc != 0 {
        return Err(format!("IOServiceGetMatchingServices {class}: {rc}"));
    }
    let iterator = Object(iterator);
    loop {
        let object = Object(unsafe { IOIteratorNext(iterator.0) });
        if object.0 == 0 {
            return Ok(());
        }
        f(object.0);
    }
}

pub fn scan() -> Result<Vec<Drive>, String> {
    let mut out: Vec<Drive> = Vec::new();
    let plane = CString::new("IOService").expect("no NUL");
    each("IOUSBHostInterface", |interface| {
        if number(interface, "bInterfaceClass") != Some(8) {
            return;
        }
        let mut parent = 0;
        if unsafe { IORegistryEntryGetParentEntry(interface, plane.as_ptr(), &mut parent) } != 0 {
            return;
        }
        let device = Object(parent);
        let key = format!("{:x}", entry_id(device.0));
        if out.iter().any(|d| d.key == key) {
            return;
        }
        let id = |name: &str| number(device.0, name).and_then(|n| u16::try_from(n).ok());
        let label = [text(device.0, "USB Vendor Name"), text(device.0, "USB Product Name")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        out.push(Drive {
            kind: Kind::Usb,
            key,
            vendor_id: id("idVendor"),
            product_id: id("idProduct"),
            label,
        });
    })?;
    for class in ["IOCDMedia", "IODVDMedia", "IOBDMedia"] {
        each(class, |media| {
            let key = format!("{:x}", entry_id(media));
            if out.iter().any(|d| d.key == key) {
                return;
            }
            out.push(Drive {
                kind: Kind::Disc,
                key,
                vendor_id: None,
                product_id: None,
                label: text(media, "BSD Name").unwrap_or_default(),
            });
        })?;
    }
    Ok(out)
}
