//! What a browser makes again by itself (09 §6): it stays out of the archive of a profile. The
//! names are those of the sources of Chromium and Firefox 159.

use hp_domain::extension::Family;
use hp_domain::profile::EngineId;

/// `name`: below the folder of the profile, with `/`.
#[must_use]
pub fn is_made_again(engine: &EngineId, name: &str) -> bool {
    match name.split_once('/') {
        // Copies of the library, and what the browser throws down while it runs.
        None => matches!(name, "ext" | "tmp"),
        Some(("browser", name)) => match Family::of(engine) {
            Family::Chromium => of_chromium(name),
            Family::Firefox => of_firefox(name),
        },
        Some(_) => false,
    }
}

fn of_chromium(name: &str) -> bool {
    const OF_ALL: [&str; 10] = [
        "ShaderCache",
        "GrShaderCache",
        "GraphiteDawnCache",
        "GPUPersistentCache",
        "Crashpad",
        "BrowserMetrics",
        "component_crx_cache",
        "extensions_crx_cache",
        "lockfile",
        "DevToolsActivePort",
    ];
    const OF_PROFILE: [&str; 9] = [
        "Cache",
        "Code Cache",
        "GPUCache",
        "DawnWebGPUCache",
        "DawnGraphiteCache",
        "Shared Dictionary",
        "blob_storage",
        "JumpListIconsMostVisited",
        "JumpListIconsRecentClosed",
    ];
    let Some(name) = name.strip_prefix("Default/") else {
        return OF_ALL.contains(&name);
    };
    // An extension may have a storage of its own, with the same caches in it.
    let inside = match name.strip_prefix("Storage/ext/") {
        Some(rest) => rest.splitn(3, '/').nth(2).unwrap_or_default(),
        None => name,
    };
    OF_PROFILE.contains(&inside)
}

fn of_firefox(name: &str) -> bool {
    matches!(
        name,
        "cache2"
            | "startupCache"
            | "shader-cache"
            | "thumbnails"
            | "jumpListCache"
            | "minidumps"
            | "crashes"
            | "safebrowsing"
            | "parent.lock"
            | ".parentlock"
            | "lock"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_stay_behind_and_the_data_of_sites_do_not() {
        let is = |engine: &EngineId, name: &str| is_made_again(engine, name);
        for name in [
            "ext",
            "tmp",
            "browser/ShaderCache",
            "browser/Default/Cache",
            "browser/Default/Storage/ext/abc/def/GPUCache",
        ] {
            assert!(is(&EngineId::ALIASMODE, name), "{name}");
        }
        for name in [
            "browser",
            "browser/Default",
            "browser/Local State",
            "browser/Default/Network",
            "browser/Default/Service Worker/CacheStorage",
            "browser/Default/IndexedDB/https_ext_0.indexeddb.leveldb",
            "browser/Default/Local Extension Settings",
            "browser/cache2",
        ] {
            assert!(!is(&EngineId::ALIASMODE, name), "{name}");
        }
        assert!(is(&EngineId::CAMOUCAT, "browser/cache2"));
        for name in [
            "browser/storage/default/a/cache",
            "browser/extensions",
            "browser/prefs.js",
        ] {
            assert!(!is(&EngineId::CAMOUCAT, name), "{name}");
        }
    }
}
