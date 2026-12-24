//! What the fingerprints have to know about this computer (04 §4.1).

use std::collections::BTreeSet;
use std::ffi::CStr;

use hp_domain::identity::Monitor;
use objc2_core_foundation::{CFArray, CFRetained, CFString};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID,
};
use objc2_core_text::CTFontManagerCopyAvailableFontFamilyNames;
use objc2_foundation::NSTimeZone;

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

/// The version of macOS, for example `27.3.1`, and its build.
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
