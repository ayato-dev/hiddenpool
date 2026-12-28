//! What the fingerprints have to know about this computer (04 §4.1).

use std::collections::BTreeSet;
use std::net::IpAddr;

use ::windows::Globalization::Calendar;
use ::windows::Win32::Foundation::POINT;
use ::windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
    DWriteCreateFactory, IDWriteFactory, IDWriteFont,
};
use ::windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use ::windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    GetIfEntry2, GetUnicastIpAddressTable, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    MIB_UNICASTIPADDRESS_ROW,
};
use ::windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET, SOCKET_ADDRESS,
};
use ::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use ::windows::core::{Result, w};
use hp_domain::identity::Monitor;

use crate::volume::Space;

/// Dots per inch at a scale of 100 %.
const BASE_DPI: u32 = 96;

/// An IANA name such as `Europe/Berlin`.
pub fn time_zone() -> Result<String> {
    Ok(Calendar::new()?.GetTimeZone()?.to_string_lossy())
}

/// The memory of the computer, and what nobody needs of it now.
pub fn memory() -> Result<Space> {
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is writable and holds its own size.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }?;
    Ok(Space {
        whole: status.ullTotalPhys,
        free: status.ullAvailPhys,
    })
}

/// The memory of the computer, to the nearest gigabyte: the graphics card keeps a part of it.
pub fn memory_gb() -> Result<u16> {
    let gigabytes = (memory()?.whole + (1 << 29)) >> 30;
    Ok(u16::try_from(gigabytes).unwrap_or(u16::MAX))
}

fn address(told: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which of the addresses it is.
    unsafe {
        match told.si_family {
            AF_INET => Some(told.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes().into()),
            AF_INET6 => Some(told.Ipv6.sin6_addr.u.Byte.into()),
            _ => None,
        }
    }
}

/// The servers for names of the network adapter this address belongs to.
pub fn name_servers(own: IpAddr) -> Vec<IpAddr> {
    /// Enough for dozens of adapters; the system says when it is not.
    const ROOM: usize = 64 * 1024;

    let mut buffer = vec![0_u64; ROOM / size_of::<u64>()];
    let mut size = u32::try_from(ROOM).unwrap_or(u32::MAX);
    let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    // SAFETY: the buffer is writable, aligned for the structure and as large as `size` says.
    let told = unsafe {
        GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(first), &raw mut size)
    };
    if told != 0 {
        tracing::warn!(code = told, "cannot list the network adapters");
        return Vec::new();
    }
    let of = |told: &SOCKET_ADDRESS| -> Option<IpAddr> {
        let told = told.lpSockaddr;
        // SAFETY: an address that is there is as long as its family says.
        unsafe {
            match told.as_ref()?.sa_family {
                AF_INET => {
                    let told = told.cast::<SOCKADDR_IN>().read_unaligned();
                    Some(told.sin_addr.S_un.S_addr.to_ne_bytes().into())
                }
                AF_INET6 => {
                    let told = told.cast::<SOCKADDR_IN6>().read_unaligned();
                    Some(told.sin6_addr.u.Byte.into())
                }
                _ => None,
            }
        }
    };
    let mut next = first.cast_const();
    // SAFETY: the call has filled the buffer with lists that end with a null, and nothing in
    // them is freed while the buffer lives.
    while let Some(adapter) = unsafe { next.as_ref() } {
        let mut addresses = adapter.FirstUnicastAddress.cast_const();
        // SAFETY: as above.
        while let Some(one) = unsafe { addresses.as_ref() } {
            if of(&one.Address) == Some(own) {
                let (mut servers, mut found) = (adapter.FirstDnsServerAddress, Vec::new());
                // SAFETY: as above.
                while let Some(server) = unsafe { servers.as_ref() } {
                    found.extend(of(&server.Address));
                    servers = server.Next;
                }
                return found;
            }
            addresses = one.Next;
        }
        next = adapter.Next;
    }
    Vec::new()
}

/// The number of the network adapter this address belongs to.
pub fn adapter_of(ip: IpAddr) -> Option<u32> {
    let mut table = std::ptr::null_mut();
    // SAFETY: `table` is writable; the system puts a table of its own there.
    unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &raw mut table) }
        .ok()
        .ok()?;
    // SAFETY: the call has succeeded, so the table is there and has as many rows as it says.
    let rows = unsafe {
        let count = (*table).NumEntries as usize;
        std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>(),
            count,
        )
    };
    let found = rows.iter().find(|row| address(&row.Address) == Some(ip));
    let index = found.map(|row| row.InterfaceIndex);
    // SAFETY: the table came from the call above and is not used any more.
    unsafe { FreeMibTable(table.cast()) };
    index
}

/// Whether the adapter with this address is made by a program: there is no card behind it.
pub fn is_virtual(ip: IpAddr) -> bool {
    /// The first of the flags the system keeps in one byte: `HardwareInterface`.
    const IS_CARD: u8 = 1;

    let Some(index) = adapter_of(ip) else {
        return false;
    };
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..MIB_IF_ROW2::default()
    };
    // SAFETY: `row` is writable and says which adapter is meant.
    let told = unsafe { GetIfEntry2(&raw mut row) };
    told.ok().is_ok() && row.InterfaceAndOperStatusFlags._bitfield & IS_CARD == 0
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
