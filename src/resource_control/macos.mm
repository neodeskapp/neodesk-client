#include <DiskArbitration/DiskArbitration.h>
#include <IOKit/IOKitLib.h>
#include <dispatch/dispatch.h>
#include <stdint.h>
#include <sys/types.h>
#include <unistd.h>

#include <map>
#include <set>
#include <string>

namespace {
constexpr unsigned Usb = 1;
constexpr unsigned Optical = 2;

struct Rules {
    bool usb = false;
    bool optical = false;
    std::set<uint32_t> allowed;
};

dispatch_queue_t queue;
DASessionRef session;
Rules rules;
// These objects are retained while Disk Arbitration considers them present.
std::map<std::string, DADiskRef> disks;
std::set<std::string> pending;
std::set<std::string> failed;

bool number(io_registry_entry_t object, CFStringRef name, uint32_t &out) {
    auto property = IORegistryEntryCreateCFProperty(object, name, kCFAllocatorDefault, 0);
    if (!property) {
        return false;
    }
    int32_t value = 0;
    bool ok = CFGetTypeID(property) == CFNumberGetTypeID()
        && CFNumberGetValue(static_cast<CFNumberRef>(property), kCFNumberSInt32Type, &value)
        && value >= 0 && value <= UINT16_MAX;
    CFRelease(property);
    if (ok) {
        out = static_cast<uint32_t>(value);
    }
    return ok;
}

unsigned restriction(DADiskRef disk) {
    bool optical = false;
    bool usb = false;
    bool identified = false;
    uint32_t vendor = 0, product = 0;
    // Device protocol also covers a USB disk whose vendor ID is unavailable.
    auto description = DADiskCopyDescription(disk);
    if (description) {
        auto protocol = CFDictionaryGetValue(description, kDADiskDescriptionDeviceProtocolKey);
        usb = protocol && CFEqual(protocol, CFSTR("USB"));
        CFRelease(description);
    }
    for (auto media = DADiskCopyIOMedia(disk); media;) {
        optical = optical || IOObjectConformsTo(media, "IOCDMedia")
            || IOObjectConformsTo(media, "IODVDMedia") || IOObjectConformsTo(media, "IOBDMedia");
        if (IOObjectConformsTo(media, "IOUSBHostDevice") || IOObjectConformsTo(media, "IOUSBDevice")) {
            usb = true;
            identified = number(media, CFSTR("idVendor"), vendor)
                && number(media, CFSTR("idProduct"), product);
            IOObjectRelease(media);
            break;
        }
        io_registry_entry_t parent = IO_OBJECT_NULL;
        IORegistryEntryGetParentEntry(media, kIOServicePlane, &parent);
        IOObjectRelease(media);
        media = parent;
    }
    unsigned blocked = optical && rules.optical ? Optical : 0;
    if (usb && rules.usb && !(identified && rules.allowed.count((vendor << 16) | product))) {
        blocked |= Usb;
    }
    return blocked;
}

DADissenterRef approve_mount(DADiskRef disk, void *) {
    return restriction(disk)
        ? DADissenterCreate(kCFAllocatorDefault, kDAReturnNotPermitted, CFSTR("NeoDesk resource policy"))
        : nullptr;
}

void reconciled(DADiskRef disk, DADissenterRef error, void *) {
    const char *name = DADiskGetBSDName(disk);
    if (!name) {
        return;
    }
    pending.erase(name);
    if (error && disks.count(name)) {
        failed.insert(name);
    }
}

void reconcile(DADiskRef disk, const std::string &name) {
    unsigned blocked = restriction(disk);
    if (!blocked || pending.count(name)) {
        return;
    }
    auto description = DADiskCopyDescription(disk);
    if (!description) {
        failed.insert(name);
        return;
    }
    const bool mounted = CFDictionaryGetValue(description, kDADiskDescriptionVolumePathKey) != nullptr;
    auto whole = CFDictionaryGetValue(description, kDADiskDescriptionMediaWholeKey);
    const bool eject = (blocked & Optical) && whole && CFEqual(whole, kCFBooleanTrue);
    CFRelease(description);
    if (!mounted && !eject) {
        return;
    }
    pending.insert(name);
    if (mounted) {
        if (eject) {
            DADiskUnmount(disk, kDADiskUnmountOptionWhole, [](DADiskRef disk, DADissenterRef err, void *) {
                if (err || !(restriction(disk) & Optical)) {
                    reconciled(disk, err, nullptr);
                } else {
                    DADiskEject(disk, kDADiskEjectOptionDefault, reconciled, nullptr);
                }
            }, nullptr);
        } else {
            DADiskUnmount(disk, kDADiskUnmountOptionDefault, reconciled, nullptr);
        }
    } else {
        DADiskEject(disk, kDADiskEjectOptionDefault, reconciled, nullptr);
    }
}

void appeared(DADiskRef disk, void *) {
    const char *name = DADiskGetBSDName(disk);
    if (name && !disks.count(name)) {
        CFRetain(disk);
        disks.emplace(name, disk);
        reconcile(disk, name);
    }
}

// Disk Arbitration sends appearance callbacks asynchronously. Enumerate
// current media too so the first report includes already-mounted disks.
bool capture_existing() {
    io_iterator_t media = IO_OBJECT_NULL;
    if (IOServiceGetMatchingServices(MACH_PORT_NULL, IOServiceMatching("IOMedia"), &media) != KERN_SUCCESS) {
        return false;
    }
    while (auto entry = IOIteratorNext(media)) {
        auto disk = DADiskCreateFromIOMedia(kCFAllocatorDefault, session, entry);
        if (disk) {
            appeared(disk, nullptr);
            CFRelease(disk);
        }
        IOObjectRelease(entry);
    }
    IOObjectRelease(media);
    return true;
}

void disappeared(DADiskRef disk, void *) {
    const char *name = DADiskGetBSDName(disk);
    if (!name) {
        return;
    }
    auto found = disks.find(name);
    if (found != disks.end()) {
        CFRelease(found->second);
        disks.erase(found);
    }
    pending.erase(name);
    failed.erase(name);
}
} // namespace

// Whether the disk of the root volume is attached by USB: 1 yes, 0 no,
// -1 when Disk Arbitration can't tell. Walks the IOKit parents as
// restriction() does, since an APFS volume's own description may not
// carry the protocol of the disk under its container.
extern "C" int neodesk_macos_system_disk_on_usb() {
    auto da = DASessionCreate(kCFAllocatorDefault);
    if (!da) {
        return -1;
    }
    auto root = CFURLCreateWithFileSystemPath(kCFAllocatorDefault, CFSTR("/"), kCFURLPOSIXPathStyle, true);
    auto disk = root ? DADiskCreateFromVolumePath(kCFAllocatorDefault, da, root) : nullptr;
    if (root) {
        CFRelease(root);
    }
    int found = -1;
    if (disk) {
        found = 0;
        if (auto description = DADiskCopyDescription(disk)) {
            auto protocol = CFDictionaryGetValue(description, kDADiskDescriptionDeviceProtocolKey);
            if (protocol && CFEqual(protocol, CFSTR("USB"))) {
                found = 1;
            }
            CFRelease(description);
        }
        auto media = found ? IO_OBJECT_NULL : DADiskCopyIOMedia(disk);
        while (media) {
            if (IOObjectConformsTo(media, "IOUSBHostDevice") || IOObjectConformsTo(media, "IOUSBDevice")) {
                found = 1;
                IOObjectRelease(media);
                break;
            }
            io_registry_entry_t parent = IO_OBJECT_NULL;
            IORegistryEntryGetParentEntry(media, kIOServicePlane, &parent);
            IOObjectRelease(media);
            media = parent;
        }
        CFRelease(disk);
    }
    CFRelease(da);
    return found;
}

// Called by the Rust controller serially. All Disk Arbitration state
// lives on one dispatch queue, including policy changes and disk callbacks.
extern "C" int neodesk_macos_resource_rules(bool usb, const uint32_t *allowed, size_t count, bool optical) {
    if (geteuid() != 0) {
        return -1;
    }
    const bool starting = !session;
    if (starting) {
        if (!usb && !optical) {
            return 0;
        }
        session = DASessionCreate(kCFAllocatorDefault);
        if (!session) {
            return -1;
        }
        queue = dispatch_queue_create("sk.neode.resource-control", DISPATCH_QUEUE_SERIAL);
        rules = Rules{usb, optical, {}};
        if (count) {
            rules.allowed.insert(allowed, allowed + count);
        }
        DARegisterDiskMountApprovalCallback(session, nullptr, approve_mount, nullptr);
        DARegisterDiskAppearedCallback(session, nullptr, appeared, nullptr);
        DARegisterDiskDisappearedCallback(session, nullptr, disappeared, nullptr);
        DASessionSetDispatchQueue(session, queue);
    }
    __block unsigned incomplete = 0;
    dispatch_sync(queue, ^{
        rules = Rules{usb, optical, {}};
        if (count) {
            rules.allowed.insert(allowed, allowed + count);
        }
        if (starting && !capture_existing()) {
            incomplete = (usb ? Usb : 0) | (optical ? Optical : 0);
        }
        // Report the last observed failures before attempting reconciliation again.
        for (const auto &name : failed) {
            incomplete |= restriction(disks.at(name));
        }
        failed.clear();
        for (const auto &[name, disk] : disks) {
            reconcile(disk, name);
        }
        for (const auto &name : pending) {
            if (auto found = disks.find(name); found != disks.end()) {
                incomplete |= restriction(found->second);
            }
        }
    });
    return incomplete;
}
