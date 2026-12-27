//! What the fingerprints have to know about this computer (04 §4.1).

use std::collections::BTreeSet;
use std::ffi::CStr;
use std::net::IpAddr;

use hp_domain::identity::Monitor;
use objc2_core_foundation::{CFArray, CFRetained, CFString};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID,
};
use objc2_core_text::CTFontManagerCopyAvailableFontFamilyNames;
use objc2_foundation::NSTimeZone;
use system_configuration::core_foundation::array::CFArray as CfArray;
use system_configuration::core_foundation::base::{CFType, TCFType as _};
use system_configuration::core_foundation::dictionary::CFDictionary;
use system_configuration::core_foundation::propertylist::CFPropertyList;
use system_configuration::core_foundation::string::CFString as CfString;
use system_configuration::dynamic_store::SCDynamicStoreBuilder;

/// An IANA name such as `Europe/Berlin`.
#[must_use]
pub fn time_zone() -> String {
    NSTimeZone::systemTimeZone().name().to_string()
}

/// The memory of the computer in gigabytes.
#[must_use]
pub fn memory_gb() -> Option<u16> {
    let bytes = setting(c"hw.memsize")?;
    let bytes = u64::from_ne_bytes(bytes.try_into().ok()?);
    u16::try_from(bytes >> 30).ok()
}

/// The servers for names of the network service this address belongs to.
#[must_use]
pub fn name_servers(own: IpAddr) -> Vec<IpAddr> {
    let Some(store) = SCDynamicStoreBuilder::new("HiddenPool").build() else {
        return Vec::new();
    };
    // The texts in the list `key` of what is written down there.
    let texts = |path: &str, key: &str| -> Vec<String> {
        let told = store.get(CfString::new(path));
        let told = told.and_then(CFPropertyList::downcast_into::<CFDictionary>);
        let key = CfString::new(key);
        let list = told.as_ref().and_then(|told| told.find(key.as_CFTypeRef()));
        let Some(list) = list else {
            return Vec::new();
        };
        // SAFETY: the value belongs to the dictionary, which is still there.
        let list = unsafe { CFType::wrap_under_get_rule(*list) };
        let values = list.downcast::<CfArray>();
        let values = values.iter().flat_map(CfArray::get_all_values);
        // SAFETY: the values belong to the list, which is still there.
        let texts = values.map(|value| unsafe { CFType::wrap_under_get_rule(value) });
        texts
            .filter_map(|text| Some(text.downcast::<CfString>()?.to_string()))
            .collect()
    };
    let services = store.get_keys("State:/Network/Service/[^/]+/IPv[46]");
    let services = services.iter().flat_map(|services| services.iter());
    let own = own.to_string();
    let mut its = services
        .map(|path| path.to_string())
        .filter(|path| texts(path, "Addresses").contains(&own));
    let Some(path) = its.next() else {
        return Vec::new();
    };
    let service = path.trim_end_matches(|letter| letter != '/');
    let servers = texts(&format!("{service}DNS"), "ServerAddresses");
    servers.iter().filter_map(|ip| ip.parse().ok()).collect()
}

/// The number of the network adapter this address belongs to.
#[must_use]
pub fn adapter_of(ip: IpAddr) -> Option<u32> {
    let mut list = std::ptr::null_mut();
    // SAFETY: `list` is writable; the system puts a list of its own there.
    if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
        return None;
    }
    let (mut next, mut found) = (list, None);
    // SAFETY: every entry belongs to the list, which is freed only after the loop.
    while let Some(entry) = unsafe { next.as_ref() } {
        // SAFETY: an address that is there is as long as its family says.
        let own = unsafe { entry.ifa_addr.as_ref() }.and_then(|address| unsafe {
            match i32::from(address.sa_family) {
                libc::AF_INET => {
                    let address = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                    Some(IpAddr::from(address.sin_addr.s_addr.to_ne_bytes()))
                }
                libc::AF_INET6 => {
                    let address = entry.ifa_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                    Some(IpAddr::from(address.sin6_addr.s6_addr))
                }
                _ => None,
            }
        });
        if own == Some(ip) {
            // SAFETY: the name ends with a zero and belongs to the list.
            found = Some(unsafe { libc::if_nametoindex(entry.ifa_name) });
            break;
        }
        next = entry.ifa_next;
    }
    // SAFETY: the list came from the call above and is not used any more.
    unsafe { libc::freeifaddrs(list) };
    // Zero: there is no such adapter.
    found.filter(|index| *index != 0)
}

/// Whether the adapter with this address is made by a program: every card is called `en` and a
/// number.
#[must_use]
pub fn is_virtual(ip: IpAddr) -> bool {
    let Some(index) = adapter_of(ip) else {
        return false;
    };
    let mut name = [0; libc::IF_NAMESIZE];
    // SAFETY: the buffer is as long as the call wants it.
    let told = unsafe { libc::if_indextoname(index, name.as_mut_ptr()) };
    !told.is_null() && name[..2] != [b'e'.cast_signed(), b'n'.cast_signed()]
}

/// The version of macOS, for example `26.1`, and its build.
#[must_use]
pub fn version() -> Option<(String, String)> {
    let text = |name| {
        let bytes = setting(name)?;
        let text = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
        Some(text.to_owned())
    };
    Some((text(c"kern.osproductversion")?, text(c"kern.osversion")?))
}

/// What the kernel answers about itself under this name.
fn setting(name: &CStr) -> Option<Vec<u8>> {
    let ask = |place: *mut libc::c_void, size: &mut usize| {
        // SAFETY: the name ends with a zero, `size` is writable and tells how much of `place`
        // is; without a place the call only tells the size.
        let answer =
            unsafe { libc::sysctlbyname(name.as_ptr(), place, size, std::ptr::null_mut(), 0) };
        (answer == 0).then_some(())
    };
    let mut size = 0;
    ask(std::ptr::null_mut(), &mut size)?;
    let mut bytes = vec![0_u8; size];
    ask(bytes.as_mut_ptr().cast(), &mut size)?;
    bytes.truncate(size);
    Some(bytes)
}

/// The monitor with the menu bar, in its own dots.
#[must_use]
pub fn main_monitor() -> Option<Monitor> {
    let display = CGMainDisplayID();
    let mode = CGDisplayCopyDisplayMode(display)?;
    let points = CGDisplayBounds(display).size;
    let width = CGDisplayMode::pixel_width(Some(&mode));
    let height = CGDisplayMode::pixel_height(Some(&mode));
    if width == 0 || points.width < 1.0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a scale is 100 or 200, and a monitor has some thousands of dots"
    )]
    let scale_percent = (width as f64 / points.width * 100.0).round() as u32;
    Some(Monitor {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        scale_percent,
    })
}

/// The installed fonts by the names programs know them by. Those with a dot in front belong to
/// the system, and browsers do not tell about them.
#[must_use]
pub fn font_families() -> BTreeSet<String> {
    // SAFETY: the call takes nothing; its answer is documented as a list of strings.
    let names: CFRetained<CFArray<CFString>> =
        unsafe { CFRetained::cast_unchecked(CTFontManagerCopyAvailableFontFamilyNames()) };
    names
        .iter()
        .map(|name| name.to_string())
        .filter(|name| !name.starts_with('.'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_describes_itself() {
        let zone = time_zone();
        assert!(
            zone.contains('/') || zone == "UTC" || zone == "GMT",
            "{zone}"
        );
        // A build server is a part of a Mac and has less than any Mac.
        assert!(memory_gb().unwrap() >= 4);
        let (version, build) = version().unwrap();
        assert!(version.split('.').all(|part| part.parse::<u32>().is_ok()));
        assert!(build.len() >= 4, "{build}");
        let fonts = font_families();
        for font in ["Arial", "Helvetica Neue", "Menlo"] {
            assert!(fonts.contains(font), "{font}");
        }
        // A computer without a monitor, such as a build server, has none to describe.
        if let Some(monitor) = main_monitor() {
            assert!(monitor.width > 0 && monitor.height > 0, "{monitor:?}");
            assert!(monitor.scale_percent >= 100, "{monitor:?}");
        }
    }
}
