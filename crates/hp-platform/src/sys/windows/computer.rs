//! What the fingerprints have to know about this computer (04 §4.1).

use std::collections::BTreeSet;

use ::windows::Globalization::Calendar;
use ::windows::Win32::Foundation::POINT;
use ::windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFontFamily,
};
use ::windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use ::windows::core::{Result, w};
use hp_domain::identity::Monitor;

/// Dots per inch at a scale of 100 %.
const BASE_DPI: u32 = 96;

/// An IANA name such as `Europe/Berlin`.
pub fn time_zone() -> Result<String> {
    Ok(Calendar::new()?.GetTimeZone()?.to_string_lossy())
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

/// The installed font families by their English names.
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
            .filter_map(|index| english_name(&collection.GetFontFamily(index).ok()?).ok())
            .collect())
    }
}

fn english_name(family: &IDWriteFontFamily) -> Result<String> {
    // SAFETY: the calls only read; the pointers are to locals, and the buffer has room for the
    // name with its terminator.
    unsafe {
        let names = family.GetFamilyNames()?;
        let (mut index, mut exists) = (0, false.into());
        names.FindLocaleName(w!("en-us"), &raw mut index, &raw mut exists)?;
        // A family without an English name has its own one first.
        let index = if exists.as_bool() { index } else { 0 };
        let length = names.GetStringLength(index)? as usize;
        let mut name = vec![0; length + 1];
        names.GetString(index, &mut name)?;
        Ok(String::from_utf16_lossy(&name[..length]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_describes_itself() {
        let zone = time_zone().unwrap();
        assert!(zone.contains('/') || zone == "UTC", "{zone}");
        assert!(font_families().unwrap().contains("Arial"));
        // A computer without a monitor, such as a build server, has none to describe.
        if let Some(monitor) = main_monitor() {
            assert!(monitor.width > 0 && monitor.height > 0, "{monitor:?}");
            assert!(monitor.scale_percent >= 100, "{monitor:?}");
        }
    }
}
