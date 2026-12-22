//! What the fingerprints have to know about this computer (04 §4.1).

use std::collections::BTreeSet;

use ::windows::Globalization::Calendar;
use ::windows::Win32::Foundation::POINT;
use ::windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
    DWriteCreateFactory, IDWriteFactory, IDWriteFont,
};
use ::windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use ::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use ::windows::core::{Result, w};
use hp_domain::identity::Monitor;

/// Dots per inch at a scale of 100 %.
const BASE_DPI: u32 = 96;

/// An IANA name such as `Europe/Berlin`.
pub fn time_zone() -> Result<String> {
    Ok(Calendar::new()?.GetTimeZone()?.to_string_lossy())
}

/// The memory of the computer, to the nearest gigabyte: the graphics card keeps a part of it.
pub fn memory_gb() -> Result<u16> {
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is writable and holds its own size.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }?;
    let gigabytes = (status.ullTotalPhys + (1 << 29)) >> 30;
    Ok(u16::try_from(gigabytes).unwrap_or(u16::MAX))
}

/// The monitor with the task bar.
pub fn main_monitor() -> Option<Monitor> {
    // SAFETY: the call takes plain values; with this flag it always finds a monitor.
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `info` is writable and holds its own size.
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return None;
    }
    let (mut dpi, mut vertical) = (0, 0);
    // SAFETY: both pointers are valid for the call.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut vertical) }
        .ok()?;
    let area = info.rcMonitor;
    Some(Monitor {
        width: u32::try_from(area.right - area.left).ok()?,
        height: u32::try_from(area.bottom - area.top).ok()?,
        scale_percent: dpi * 100 / BASE_DPI,
    })
}

/// The installed fonts by the names programs know them by, in English. A family in the sense
/// of the oldest programs has four styles at most, so `Segoe UI Light` stands beside
/// `Segoe UI`; browsers keep to that.
pub fn font_families() -> Result<BTreeSet<String>> {
    // SAFETY: the calls below only read; every pointer is to a local that outlives its call.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        factory.GetSystemFontCollection(&raw mut collection, false)?;
        let Some(collection) = collection else {
            return Ok(BTreeSet::new());
        };
        // A font that cannot be read does not hide the others.
        Ok((0..collection.GetFontFamilyCount())
            .filter_map(|index| collection.GetFontFamily(index).ok())
            .flat_map(|family| {
                (0..family.GetFontCount()).filter_map(move |index| {
                    let font = family.GetFont(index).ok()?;
                    english_name(&font).ok().flatten()
                })
            })
            .collect())
    }
}

/// `None` for a font that does not tell its name.
fn english_name(font: &IDWriteFont) -> Result<Option<String>> {
    // SAFETY: the calls only read; the pointers are to locals, and the buffer has room for the
    // name with its terminator.
    unsafe {
        let (mut names, mut exists) = (None, false.into());
        font.GetInformationalStrings(
            DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
            &raw mut names,
            &raw mut exists,
        )?;
        let Some(names) = names else {
            return Ok(None);
        };
        let mut index = 0;
        names.FindLocaleName(w!("en-us"), &raw mut index, &raw mut exists)?;
        // A font without an English name has its own one first.
        let index = if exists.as_bool() { index } else { 0 };
        let length = names.GetStringLength(index)? as usize;
        let mut name = vec![0; length + 1];
        names.GetString(index, &mut name)?;
        Ok(Some(String::from_utf16_lossy(&name[..length])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_describes_itself() {
        let zone = time_zone().unwrap();
        assert!(zone.contains('/') || zone == "UTC", "{zone}");
        let fonts = font_families().unwrap();
        for font in ["Arial", "Arial Black", "Segoe UI", "Segoe UI Light"] {
            assert!(fonts.contains(font), "{font}");
        }
        // A computer without a monitor, such as a build server, has none to describe.
        if let Some(monitor) = main_monitor() {
            assert!(monitor.width > 0 && monitor.height > 0, "{monitor:?}");
            assert!(monitor.scale_percent >= 100, "{monitor:?}");
        }
    }
}
