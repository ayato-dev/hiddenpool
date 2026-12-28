//! The whole machine for `AliasMode`: what a page, its workers and the headers tell of a device. The
//! engine takes from this computer whatever is missing here, so everything that differs between
//! devices has to be said, and of this computer all that would give the person away.

use hp_domain::identity::{Device, DeviceKind, Gpu, Identity, Machine, Os, OsFamily, user_agent};
use hp_domain::profile::EngineId;
use serde_json::{Map, Value, json};

use crate::launch::{Launch, has_chip_of_apple};

const GIBIBYTE: u64 = 1 << 30;

/// The voices every Chrome fetches from Google.
const GOOGLE_VOICES: [(&str, &str); 19] = [
    ("Google Deutsch", "de-DE"),
    ("Google US English", "en-US"),
    ("Google UK English Female", "en-GB"),
    ("Google UK English Male", "en-GB"),
    ("Google español", "es-ES"),
    ("Google español de Estados Unidos", "es-US"),
    ("Google français", "fr-FR"),
    ("Google हिन्दी", "hi-IN"),
    ("Google Bahasa Indonesia", "id-ID"),
    ("Google italiano", "it-IT"),
    ("Google 日本語", "ja-JP"),
    ("Google 한국의", "ko-KR"),
    ("Google Nederlands", "nl-NL"),
    ("Google polski", "pl-PL"),
    ("Google português do Brasil", "pt-BR"),
    ("Google русский", "ru-RU"),
    ("Google 普通话（中国大陆）", "zh-CN"),
    ("Google 粤語（香港）", "zh-HK"),
    ("Google 國語（臺灣）", "zh-TW"),
];
const WINDOWS_VOICES: [(&str, &str); 3] = [
    ("Microsoft David - English (United States)", "en-US"),
    ("Microsoft Mark - English (United States)", "en-US"),
    ("Microsoft Zira - English (United States)", "en-US"),
];
const MAC_VOICES: [(&str, &str); 14] = [
    ("Samantha", "en-US"),
    ("Alice", "it-IT"),
    ("Amélie", "fr-CA"),
    ("Anna", "de-DE"),
    ("Daniel", "en-GB"),
    ("Karen", "en-AU"),
    ("Kyoko", "ja-JP"),
    ("Luciana", "pt-BR"),
    ("Milena", "ru-RU"),
    ("Mónica", "es-ES"),
    ("Paulina", "es-MX"),
    ("Thomas", "fr-FR"),
    ("Tingting", "zh-CN"),
    ("Yuna", "ko-KR"),
];
const ANDROID_VOICES: [(&str, &str); 12] = [
    ("English United States", "en_US"),
    ("English United Kingdom", "en_GB"),
    ("French France", "fr_FR"),
    ("German Germany", "de_DE"),
    ("Hindi India", "hi_IN"),
    ("Indonesian Indonesia", "in_ID"),
    ("Italian Italy", "it_IT"),
    ("Japanese Japan", "ja_JP"),
    ("Korean South Korea", "ko_KR"),
    ("Portuguese Brazil", "pt_BR"),
    ("Russian Russia", "ru_RU"),
    ("Spanish Spain", "es_ES"),
];

/// What `WebGPU` can do everywhere.
const FEATURES: [&str; 14] = [
    "bgra8unorm-storage",
    "clip-distances",
    "core-features-and-limits",
    "depth-clip-control",
    "depth32float-stencil8",
    "dual-source-blending",
    "float32-blendable",
    "float32-filterable",
    "indirect-first-instance",
    "rg11b10ufloat-renderable",
    "shader-f16",
    "texture-component-swizzle",
    "texture-formats-tier1",
    "texture-formats-tier2",
];
/// What besides every computer can do that was looked at, whoever made its card. Nobody has looked at
/// phones and at Macs with a processor of Intel.
const ON_COMPUTERS: [&str; 2] = ["primitive-index", "timestamp-query"];
/// The drivers of NVIDIA for Linux do not have it.
const NO_FEATURE_OF_VULKAN: &str = "shader-f16";
/// What it can do with threads that go side by side; the first without the second where nobody can
/// choose how many.
const SUBGROUPS: [&str; 2] = ["subgroups", "subgroup-size-control"];
/// Pictures packed for computers, and for phones and the chips of Apple.
const PACKED: [&str; 2] = ["texture-compression-bc", "texture-compression-bc-sliced-3d"];
const PACKED_FOR_PHONES: [&str; 2] = ["texture-compression-astc", "texture-compression-etc2"];
const PACKED_BY_APPLE: [&str; 1] = ["texture-compression-astc-sliced-3d"];

/// What `WebGL` can do on a computer with Windows, and the numbers in which a Mac differs from it. They
/// stand for Linux with Mesa as well: nobody has looked at that. Without `WEBGL_debug_shaders`, here
/// and for phones: it would show the shaders of a page in the language of the system here.
const COMPUTER_EXTENSIONS: [&str; 47] = [
    "ANGLE_instanced_arrays",
    "EXT_blend_minmax",
    "EXT_clip_control",
    "EXT_color_buffer_float",
    "EXT_color_buffer_half_float",
    "EXT_conservative_depth",
    "EXT_depth_clamp",
    "EXT_disjoint_timer_query",
    "EXT_disjoint_timer_query_webgl2",
    "EXT_float_blend",
    "EXT_frag_depth",
    "EXT_polygon_offset_clamp",
    "EXT_render_snorm",
    "EXT_sRGB",
    "EXT_shader_texture_lod",
    "EXT_texture_compression_bptc",
    "EXT_texture_compression_rgtc",
    "EXT_texture_filter_anisotropic",
    "EXT_texture_mirror_clamp_to_edge",
    "EXT_texture_norm16",
    "KHR_parallel_shader_compile",
    "NV_shader_noperspective_interpolation",
    "OES_draw_buffers_indexed",
    "OES_element_index_uint",
    "OES_fbo_render_mipmap",
    "OES_sample_variables",
    "OES_shader_multisample_interpolation",
    "OES_standard_derivatives",
    "OES_texture_float",
    "OES_texture_float_linear",
    "OES_texture_half_float",
    "OES_texture_half_float_linear",
    "OES_vertex_array_object",
    "OVR_multiview2",
    "WEBGL_blend_func_extended",
    "WEBGL_clip_cull_distance",
    "WEBGL_color_buffer_float",
    "WEBGL_compressed_texture_s3tc",
    "WEBGL_compressed_texture_s3tc_srgb",
    "WEBGL_debug_renderer_info",
    "WEBGL_depth_texture",
    "WEBGL_draw_buffers",
    "WEBGL_lose_context",
    "WEBGL_multi_draw",
    "WEBGL_polygon_mode",
    "WEBGL_provoking_vertex",
    "WEBGL_stencil_texturing",
];
const COMPUTER_LIMITS: [(&str, u32); 12] = [
    ("ALIASED_POINT_SIZE_RANGE_MAX", 1024),
    // Of a range the engine takes both ends or none.
    ("ALIASED_POINT_SIZE_RANGE_MIN", 1),
    ("MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS", 200_704),
    ("MAX_COMBINED_UNIFORM_BLOCKS", 24),
    ("MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS", 212_988),
    ("MAX_SAMPLES", 8),
    ("MAX_UNIFORM_BUFFER_BINDINGS", 24),
    ("MAX_VERTEX_UNIFORM_COMPONENTS", 16_380),
    ("MAX_VERTEX_UNIFORM_VECTORS", 4095),
    ("MAX_VIEWPORT_DIMS_HEIGHT", 32_767),
    ("MAX_VIEWPORT_DIMS_WIDTH", 32_767),
    ("UNIFORM_BUFFER_OFFSET_ALIGNMENT", 256),
];

/// Chrome for Linux draws with a card of NVIDIA through Vulkan. This it cannot do then, and in these
/// numbers it differs from Windows or a Mac.
const NOT_WITH_VULKAN: [&str; 3] = [
    "KHR_parallel_shader_compile",
    "WEBGL_clip_cull_distance",
    "WEBGL_provoking_vertex",
];
const VULKAN_LIMITS: [(&str, u32); 30] = [
    ("ALIASED_LINE_WIDTH_RANGE_MAX", 64),
    ("ALIASED_LINE_WIDTH_RANGE_MIN", 1),
    ("ALIASED_POINT_SIZE_RANGE_MIN", 1),
    ("MAX_3D_TEXTURE_SIZE", 16_384),
    ("MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS", 2_147_483_647),
    ("MAX_COMBINED_TEXTURE_IMAGE_UNITS", 64),
    ("MAX_COMBINED_UNIFORM_BLOCKS", 60),
    ("MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS", 2_147_483_647),
    ("MAX_CUBE_MAP_TEXTURE_SIZE", 32_768),
    ("MAX_ELEMENT_INDEX", 1_073_741_823),
    ("MAX_FRAGMENT_INPUT_COMPONENTS", 128),
    ("MAX_FRAGMENT_UNIFORM_BLOCKS", 16),
    ("MAX_FRAGMENT_UNIFORM_COMPONENTS", 16_384),
    ("MAX_FRAGMENT_UNIFORM_VECTORS", 4096),
    ("MAX_RENDERBUFFER_SIZE", 32_768),
    ("MAX_SAMPLES", 8),
    ("MAX_TEXTURE_IMAGE_UNITS", 32),
    ("MAX_TEXTURE_LOD_BIAS", 15),
    ("MAX_TEXTURE_SIZE", 32_768),
    ("MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS", 128),
    ("MAX_UNIFORM_BLOCK_SIZE", 65_536),
    ("MAX_UNIFORM_BUFFER_BINDINGS", 72),
    ("MAX_VERTEX_OUTPUT_COMPONENTS", 124),
    ("MAX_VERTEX_TEXTURE_IMAGE_UNITS", 32),
    ("MAX_VERTEX_UNIFORM_BLOCKS", 16),
    ("MAX_VERTEX_UNIFORM_COMPONENTS", 16_384),
    ("MAX_VERTEX_UNIFORM_VECTORS", 4096),
    ("MAX_VIEWPORT_DIMS_HEIGHT", 32_768),
    ("MAX_VIEWPORT_DIMS_WIDTH", 32_768),
    ("UNIFORM_BUFFER_OFFSET_ALIGNMENT", 64),
];
/// The only one of them that is not whole.
const LARGEST_POINT_OF_VULKAN: (&str, f64) = ("ALIASED_POINT_SIZE_RANGE_MAX", 2047.9375);

/// What only a computer with Windows can do, and what only a Mac has of the numbers. It counts for
/// Macs with a processor of Intel: those are what such a computer passes for.
const NOT_ON_MACS: [&str; 1] = ["OVR_multiview2"];
const MAC_LIMITS: [(&str, u32); 9] = [
    ("ALIASED_POINT_SIZE_RANGE_MAX", 511),
    ("ALIASED_POINT_SIZE_RANGE_MIN", 1),
    ("MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS", 69_632),
    ("MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS", 69_632),
    ("MAX_UNIFORM_BUFFER_BINDINGS", 32),
    ("MAX_VERTEX_UNIFORM_COMPONENTS", 4096),
    ("MAX_VERTEX_UNIFORM_VECTORS", 1024),
    ("MAX_VIEWPORT_DIMS_HEIGHT", 16_384),
    ("MAX_VIEWPORT_DIMS_WIDTH", 16_384),
];

/// The same on a phone; the engine only takes away from what this computer can do.
const PHONE_EXTENSIONS: [&str; 26] = [
    "ANGLE_instanced_arrays",
    "EXT_blend_minmax",
    "EXT_color_buffer_float",
    "EXT_color_buffer_half_float",
    "EXT_disjoint_timer_query",
    "EXT_disjoint_timer_query_webgl2",
    "EXT_float_blend",
    "EXT_sRGB",
    "EXT_texture_filter_anisotropic",
    "KHR_parallel_shader_compile",
    "OES_draw_buffers_indexed",
    "OES_element_index_uint",
    "OES_fbo_render_mipmap",
    "OES_standard_derivatives",
    "OES_texture_float",
    "OES_texture_half_float",
    "OES_texture_half_float_linear",
    "OES_vertex_array_object",
    "WEBGL_color_buffer_float",
    "WEBGL_compressed_texture_astc",
    "WEBGL_compressed_texture_etc",
    "WEBGL_compressed_texture_etc1",
    "WEBGL_debug_renderer_info",
    "WEBGL_depth_texture",
    "WEBGL_lose_context",
    "WEBGL_multi_draw",
];

pub fn describe(launch: &Launch<'_>) -> Value {
    let identity = launch.identity;
    let own = identity.user_agent.as_deref();
    let agent = user_agent(own, &identity.os, &EngineId::ALIASMODE, launch.version);
    let mut machine = Map::new();
    let mut tell = |key: &str, value: Value| {
        machine.insert(key.to_owned(), value);
    };
    // The noise follows from it.
    tell("id", json!(format!("hp-{}", identity.seed.to_hex())));
    tell("browser", json!({ "user_agent": agent }));
    if let Machine::AliasMode {
        cores,
        memory,
        fonts,
    } = &identity.machine
    {
        if let Some(cores) = cores {
            tell("cpu", json!({ "logical_cores": cores }));
        }
        if let Some(memory) = memory {
            let bytes = u64::from(*memory) * GIBIBYTE;
            tell("memory", json!({ "total_bytes": bytes }));
        }
        if !fonts.is_empty() {
            let generic = generic_fonts(kind_of(identity));
            tell(
                "fonts",
                json!({ "enumeration_allowlist": fonts, "generic_family_map": generic }),
            );
        }
    }
    if let Some(geo) = &identity.geo {
        let languages = geo.languages.join(",");
        tell(
            "locale",
            json!({ "accept_languages": languages, "timezone": geo.time_zone }),
        );
    }
    tell("screen", screen(launch));
    for (key, value) in around(launch) {
        tell(key, value);
    }
    for (key, value) in card(identity, OsFamily::HERE) {
        tell(key, value);
    }
    Value::Object(machine)
}

/// What this computer is by its system.
fn kind_of(identity: &Identity) -> DeviceKind {
    match (identity.kind(), identity.os.family) {
        (DeviceKind::This, OsFamily::Macos) => DeviceKind::Mac,
        (DeviceKind::This, _) => DeviceKind::Windows,
        (kind, _) => kind,
    }
}

/// The scale and the colours of this computer are those of its monitor, and what its bars leave of the
/// screen is what a window can fill.
fn screen(launch: &Launch<'_>) -> Value {
    let identity = launch.identity;
    // Whatever stands beside the monitor here.
    let mut screen = json!({ "is_extended": false });
    if let Some(size) = identity.screen {
        screen["width"] = json!(size.width);
        screen["height"] = json!(size.height);
    }
    if let Some(size) = launch.other_screen() {
        let (top, below) = launch.bars();
        screen["avail_width"] = json!(size.width);
        screen["avail_height"] = json!(size.height.saturating_sub(top + below));
        screen["avail_left"] = json!(0);
        screen["avail_top"] = json!(top);
    }
    if let Some(device) = &identity.device {
        // Beside a Mac there may stand a monitor like any other, and only those have the scale 1.
        let is_of_apple = device.kind == DeviceKind::Mac && device.density > 10_000;
        let is_wide = is_of_apple || device.kind == DeviceKind::Iphone;
        screen["device_pixel_ratio"] = json!(f64::from(device.density) / 10_000.);
        screen["color_depth"] = json!(if is_of_apple { 30 } else { 24 });
        screen["color_gamut"] = json!(if is_wide { "p3" } else { "srgb" });
        // The screens of the MacBook Pro since 2021.
        let is_bright = ["pro-14-", "pro-16-"]
            .iter()
            .any(|name| device.model.starts_with(name));
        screen["hdr"] = json!(is_of_apple && is_bright && has_chip_of_apple(&device.gpu));
    }
    screen
}

/// The system and what is plugged in. Around this computer there are only the usual things: all
/// profiles of a person would have the real ones in common, and the charge of one battery.
fn around(launch: &Launch<'_>) -> [(&'static str, Value); 9] {
    let identity = launch.identity;
    let kind = kind_of(identity);
    let battery = identity.device.as_ref().and_then(|device| device.battery);
    let (pointer, hover) = if kind.is_phone() {
        ("coarse", false)
    } else {
        ("fine", true)
    };
    [
        ("platform", platform(identity)),
        ("battery", self::battery(battery)),
        ("media", inputs(launch)),
        ("network", network(launch)),
        ("speech", json!({ "voices": voices(kind) })),
        (
            "audio",
            json!({ "hardware_buffer_frames": sound_buffer(kind) }),
        ),
        ("keyboard", json!({ "layout_map": keyboard(kind) })),
        ("input", json!({ "pointer_type": pointer, "hover": hover })),
        ("theme", json!({ "prefers_dark": false })),
    ]
}

/// What Chrome has learned of the way by the pages it has loaded. Pages take the time themselves, so it
/// has to go with that of the way. Whether that is `4g` follows from it.
fn network(launch: &Launch<'_>) -> Value {
    // Nobody has taken the time: that of a line at home.
    let latency = launch.network.latency.unwrap_or(100);
    // Most computers tell from 1.4 to 2.9 megabits, whatever their line can do.
    let drawn = (launch.chance)(&launch.identity.seed, "downlink", 31);
    let downlink = 28 + u8::try_from(drawn).unwrap_or_default();
    json!({
        // The other half was the way to and fro that opens a connection.
        "http_rtt_ms": (latency / 2).min(3000),
        "downlink_mbps": f64::from(downlink) / 20.,
        "save_data": false,
    })
}

/// How much sound goes to the system at once, in frames: a page hears it as the delay. Computers
/// as the engine itself knows them, phones as Android has it with most of their makers and Safari
/// on every iPhone.
fn sound_buffer(kind: DeviceKind) -> u16 {
    match kind {
        DeviceKind::This | DeviceKind::Windows => 480,
        DeviceKind::Mac => 256,
        DeviceKind::Linux => 512,
        DeviceKind::Android => 192,
        DeviceKind::Iphone => 128,
    }
}

/// The graphics card on a computer with the system `here`.
fn card(identity: &Identity, here: OsFamily) -> Vec<(&'static str, Value)> {
    let Some(gpu) = identity.gpu(here) else {
        return Vec::new();
    };
    let kind = identity.kind();
    let own: &[&[&str]] = match kind {
        DeviceKind::Android | DeviceKind::Iphone => &[&PACKED_FOR_PHONES],
        DeviceKind::Mac if has_chip_of_apple(&gpu) => {
            &[&ON_COMPUTERS, &PACKED, &PACKED_FOR_PHONES, &PACKED_BY_APPLE]
        }
        DeviceKind::Mac => &[&PACKED],
        DeviceKind::This | DeviceKind::Windows | DeviceKind::Linux => &[&ON_COMPUTERS, &PACKED],
    };
    let (vendor, architecture) = family(&gpu);
    let is_vulkan = kind == DeviceKind::Linux && vendor == "nvidia";
    let (least, most, can) = subgroups(&gpu, vendor, architecture, kind);
    let features: Vec<&str> = FEATURES
        .iter()
        .chain(can)
        .chain(own.iter().copied().flatten())
        .copied()
        .filter(|name| !is_vulkan || *name != NO_FEATURE_OF_VULKAN)
        .collect();
    let info = json!({
        "vendor": vendor,
        "architecture": architecture,
        "subgroup_min_size": least,
        "subgroup_max_size": most,
    });
    let mut told = vec![
        (
            "gpu",
            json!({ "unmasked_vendor": gpu.vendor, "unmasked_renderer": gpu.renderer }),
        ),
        // Without the features the engine passes over the name and tells the real card.
        ("webgpu", json!({ "info": info, "features": features })),
    ];
    let is_on_mac = here == OsFamily::Macos;
    let (missing, limits): (&[&str], &[(&str, u32)]) = match kind {
        DeviceKind::Android | DeviceKind::Iphone => {
            told.push(("gl_extensions", json!(PHONE_EXTENSIONS)));
            if gpu.name().starts_with("Mali") {
                told.push(("gl_limits", json!({ "MAX_TEXTURE_SIZE": 8192 })));
            }
            return told;
        }
        DeviceKind::Linux if is_vulkan => (&NOT_WITH_VULKAN, &VULKAN_LIMITS),
        DeviceKind::Linux => (&[], &COMPUTER_LIMITS),
        DeviceKind::Windows if is_on_mac => (&[], &COMPUTER_LIMITS),
        DeviceKind::Mac if !is_on_mac => (&NOT_ON_MACS, &MAC_LIMITS),
        DeviceKind::This | DeviceKind::Windows | DeviceKind::Mac => return told,
    };
    let mut extensions = COMPUTER_EXTENSIONS.to_vec();
    extensions.retain(|name| !missing.contains(name));
    told.push(("gl_extensions", json!(extensions)));
    let whole = limits.iter();
    let whole = whole.map(|(name, limit)| ((*name).to_owned(), json!(limit)));
    let mut limits: Map<_, _> = whole.collect();
    if is_vulkan {
        let (name, limit) = LARGEST_POINT_OF_VULKAN;
        limits.insert(name.to_owned(), json!(limit));
        told.push(("gl_precisions", precisions_of_vulkan()));
    }
    told.push(("gl_limits", Value::Object(limits)));
    told
}

/// There the smaller numbers of a shader are really smaller. Elsewhere all are as the largest.
fn precisions_of_vulkan() -> Value {
    let mut told = Map::new();
    for shader in ["VERTEX_SHADER", "FRAGMENT_SHADER"] {
        for size in ["LOW", "MEDIUM"] {
            for (kind, most, precision) in [("FLOAT", 15, 10), ("INT", 14, 0)] {
                told.insert(
                    format!("{shader}.{size}_{kind}"),
                    json!({ "rangeMin": 15, "rangeMax": most, "precision": precision }),
                );
            }
        }
    }
    Value::Object(told)
}

/// What the headers `Sec-CH-UA-*` tell too.
fn platform(identity: &Identity) -> Value {
    let Os { family, version } = &identity.os;
    let name = match family {
        OsFamily::Windows => "Windows",
        OsFamily::Macos => "macOS",
        OsFamily::Linux => "Linux",
        OsFamily::Android => "Android",
        OsFamily::Ios => "iOS",
    };
    let is_phone = identity.kind().is_phone();
    let mut platform = json!({
        "name": name,
        "navigator_platform": family.platform(),
        "model": "",
        "mobile": is_phone,
        "form_factors": [if is_phone { "Mobile" } else { "Desktop" }],
        "wow64": false,
    });
    // Three numbers, however many people say.
    let whole = || {
        let parts = version.split('.').chain(["0"; 2]).take(3);
        parts.collect::<Vec<_>>().join(".")
    };
    // Those of this computer the browser finds out by itself.
    if let Some(device) = &identity.device {
        let (architecture, bitness, version) = match family {
            // The number Windows gives itself inside.
            OsFamily::Windows if version == "10" => ("x86", "64", "10.0.0".to_owned()),
            OsFamily::Windows => ("x86", "64", "19.0.0".to_owned()),
            OsFamily::Macos if has_chip_of_apple(&device.gpu) => ("arm", "64", whole()),
            OsFamily::Macos => ("x86", "64", whole()),
            OsFamily::Linux => ("x86", "64", String::new()),
            OsFamily::Android | OsFamily::Ios => ("", "", whole()),
        };
        platform["architecture"] = json!(architecture);
        platform["bitness"] = json!(bitness);
        platform["version"] = json!(version);
        // Only a phone tells sites its model, and every iPhone the same one.
        match device.kind {
            DeviceKind::Android => platform["model"] = json!(device.model),
            DeviceKind::Iphone => platform["model"] = json!("iPhone"),
            _ => {}
        }
    }
    platform
}

/// The cards of one maker whose numbers begin with the same digits are one family.
struct Numbers {
    /// As in the words of the card.
    maker: &'static str,
    /// The digits that tell the family.
    mask: u16,
    families: &'static [(&'static str, &'static [u16])],
}

/// Out of `gpu_info.json` of Dawn, the `WebGPU` of Chromium.
const NUMBERS: [Numbers; 4] = [
    Numbers {
        maker: "NVIDIA",
        mask: 0xFF00,
        families: &[
            ("kepler", &[0x0F00, 0x1000, 0x1100, 0x1200]),
            ("maxwell", &[0x1300, 0x1400, 0x1600, 0x1700]),
            ("pascal", &[0x1500, 0x1B00, 0x1C00, 0x1D00]),
            ("turing", &[0x1E00, 0x1F00, 0x2100]),
            ("ampere", &[0x2000, 0x2200, 0x2400, 0x2500]),
            ("lovelace", &[0x2600, 0x2700, 0x2800]),
            ("blackwell", &[0x2B00, 0x2C00, 0x2D00, 0x2F00]),
        ],
    },
    // Two of a kind among others.
    Numbers {
        maker: "AMD",
        mask: 0xFFFF,
        families: &[("gcn-5", &[0x1636, 0x1638])],
    },
    Numbers {
        maker: "AMD",
        mask: 0xFFF0,
        families: &[
            ("gcn-4", &[0x67C0, 0x67D0, 0x67E0, 0x67F0, 0x6980, 0x6990]),
            ("gcn-5", &[0x66A0, 0x6860, 0x6870, 0x69A0, 0x15D0]),
            ("rdna-1", &[0x7310, 0x7340, 0x7360]),
            (
                "rdna-2",
                &[
                    0x73A0, 0x73B0, 0x73D0, 0x73E0, 0x73F0, 0x7420, 0x7430, 0x15E0, 0x1640, 0x1680,
                ],
            ),
            (
                "rdna-3",
                &[
                    0x7440, 0x7450, 0x7470, 0x7480, 0x1500, 0x15B0, 0x15C0, 0x1900,
                ],
            ),
            ("rdna-4", &[0x7550, 0x7590]),
        ],
    },
    Numbers {
        maker: "Intel",
        mask: 0xFF00,
        families: &[
            ("gen-8", &[0x1600, 0x2200]),
            ("gen-9", &[0x1900, 0x3100, 0x3E00, 0x5900, 0x5A00, 0x9B00]),
            ("gen-11", &[0x4500, 0x4E00, 0x8A00]),
            ("gen-12lp", &[0x4600, 0x4900, 0x4C00, 0x9A00, 0xA700]),
        ],
    },
];

/// For cards whose words have no number in them.
const NAMES: [(&str, &str, &str); 30] = [
    ("RTX 50", "nvidia", "blackwell"),
    ("RTX 40", "nvidia", "lovelace"),
    ("RTX 30", "nvidia", "ampere"),
    ("RTX 20", "nvidia", "turing"),
    ("GTX 16", "nvidia", "turing"),
    ("GTX 10", "nvidia", "pascal"),
    ("NVIDIA", "nvidia", ""),
    ("RX 9", "amd", "rdna-4"),
    ("RX 7", "amd", "rdna-3"),
    ("RX 6", "amd", "rdna-2"),
    ("RX 5", "amd", "gcn-4"),
    ("Radeon Pro 5300", "amd", "rdna-1"),
    ("Radeon Pro 5500", "amd", "rdna-1"),
    ("Radeon Pro 5700", "amd", "rdna-1"),
    ("Radeon Pro 5", "amd", "gcn-4"),
    ("Radeon", "amd", "gcn-5"),
    ("Xe Graphics", "intel", "gen-12lp"),
    ("Plus Graphics 6", "intel", "gen-9"),
    ("Iris(TM) Plus", "intel", "gen-11"),
    ("UHD Graphics 7", "intel", "gen-12lp"),
    ("Intel", "intel", "gen-9"),
    ("Apple", "apple", "metal-3"),
    ("Adreno (TM) 8", "qualcomm", "adreno-8xx"),
    ("Adreno (TM) 7", "qualcomm", "adreno-7xx"),
    ("Adreno", "qualcomm", "adreno-6xx"),
    ("Mali-G51", "arm", "bifrost"),
    ("Mali-G52", "arm", "bifrost"),
    ("Mali-G72", "arm", "bifrost"),
    ("Mali-G76", "arm", "bifrost"),
    ("Mali", "arm", "valhall"),
];

/// `ANGLE (AMD, AMD Radeon RX 6600 (0x000073FF) Direct3D11 …`: the family behind the number.
fn family_by_number(renderer: &str) -> Option<&'static str> {
    let (maker, card) = renderer.strip_prefix("ANGLE (")?.split_once(", ")?;
    let (digits, _) = card.split_once("(0x")?.1.split_once(')')?;
    let number = u16::from_str_radix(digits.trim_start_matches('0'), 16).ok()?;
    let mut of_maker = NUMBERS.iter().filter(|numbers| numbers.maker == maker);
    of_maker.find_map(|numbers| {
        let first = number & numbers.mask;
        let mut families = numbers.families.iter();
        let family = families.find(|(_, known)| known.contains(&first));
        family.map(|(family, _)| *family)
    })
}

/// The maker and the family of the card, as `GPUAdapterInfo` tells them.
fn family(gpu: &Gpu) -> (&'static str, &'static str) {
    let mut known = NAMES.iter();
    let known = known.find(|(words, _, _)| gpu.name().contains(words));
    let (vendor, by_name) = known.map_or(("", ""), |(_, vendor, family)| (*vendor, *family));
    let family = family_by_number(&gpu.renderer).unwrap_or(by_name);
    (vendor, family)
}

/// How many threads of a shader go side by side, the fewest and the most, and which of
/// [`SUBGROUPS`] there are. What Dawn makes of the driver: on Macs by its own words, on Windows and
/// with Qualcomm as the engine knows real cards, with the others as Mesa has it. Dawn trusts no
/// Intel of the ninth generation with it.
fn subgroups(
    gpu: &Gpu,
    vendor: &str,
    family: &str,
    kind: DeviceKind,
) -> (u8, u8, &'static [&'static str]) {
    let is_old_mac = kind == DeviceKind::Mac && !has_chip_of_apple(gpu);
    let can = match vendor {
        _ if family == "gen-9" => &SUBGROUPS[..0],
        _ if is_old_mac => &SUBGROUPS[..1],
        "intel" if kind == DeviceKind::Windows => &SUBGROUPS[..0],
        _ => &SUBGROUPS[..],
    };
    let (least, most) = match (vendor, family) {
        _ if is_old_mac => (4, 64),
        ("intel", _) if kind == DeviceKind::Linux => (8, 32),
        ("intel", "gen-8" | "gen-9") | ("arm", "valhall") => (16, 16),
        ("intel", _) => (8, 16),
        ("amd", "gcn-4" | "gcn-5") | ("qualcomm", "adreno-8xx") => (64, 64),
        ("amd", _) => (32, 64),
        ("qualcomm", _) => (64, 128),
        // The first of them had half as many.
        ("arm", _) if gpu.name().starts_with("Mali-G72") => (4, 4),
        ("arm", _) => (8, 8),
        _ => (32, 32),
    };
    (least, most, can)
}

fn battery(charge: Option<u8>) -> Value {
    match charge {
        None => json!({ "present": false }),
        // The one charge that does not change while somebody works.
        Some(Device::FULL..) => json!({ "present": true, "charging": true, "level": 1.0 }),
        Some(charge) => json!({
            "present": true,
            "charging": false,
            "level": f64::from(charge) / 100.,
            // Six hours for a full one.
            "discharging_time_seconds": u32::from(charge) * 216,
        }),
    }
}

/// The cameras in laptops with Windows or Linux. Chrome puts their numbers on the bus behind the names.
const LAPTOP_CAMERAS: [&str; 4] = [
    "Integrated Camera (04f2:b6d9)",
    "HP TrueVision HD Camera (0408:5365)",
    "USB2.0 HD UVC WebCam (13d3:56a2)",
    "Chicony USB2.0 Camera (04f2:b6ea)",
];
/// Those on a monitor. The microphones in them have the same names.
const WEBCAMS: [(&str, &str); 2] = [
    ("HD Pro Webcam C920", "046d:082d"),
    ("Logitech BRIO", "046d:085e"),
];

/// Pages learn the names only from a person who lets them listen.
fn inputs(launch: &Launch<'_>) -> Value {
    let kind = kind_of(launch.identity);
    let device = launch.identity.device.as_ref();
    let model = device.map_or("", |device| device.model.as_str());
    let is = |names: &[&str]| names.iter().any(|name| model.starts_with(name));
    let (cameras, microphones) =
        device.map_or((1, 1), |device| (device.cameras, device.microphones));
    let (microphone, speaker) = match kind {
        DeviceKind::Mac if is(&["air"]) => (
            "MacBook Air Microphone (Built-in)",
            "MacBook Air Speakers (Built-in)",
        ),
        DeviceKind::Mac if is(&["imac"]) => {
            ("iMac Microphone (Built-in)", "iMac Speakers (Built-in)")
        }
        // What stands beside it is plugged in.
        DeviceKind::Mac if is(&["mini"]) => ("USB Microphone", "Mac mini Speakers (Built-in)"),
        DeviceKind::Mac if is(&["studio"]) => ("USB Microphone", "Mac Studio Speakers (Built-in)"),
        DeviceKind::Mac => (
            "MacBook Pro Microphone (Built-in)",
            "MacBook Pro Speakers (Built-in)",
        ),
        DeviceKind::Linux => (
            "Built-in Audio Analog Stereo",
            "Built-in Audio Analog Stereo",
        ),
        DeviceKind::Android => ("Speakerphone", "Speakerphone"),
        DeviceKind::Iphone => ("iPhone Microphone", "iPhone Speaker"),
        DeviceKind::This | DeviceKind::Windows => (
            "Microphone (Realtek(R) Audio)",
            "Speakers (Realtek(R) Audio)",
        ),
    };
    let drawn = (launch.chance)(&launch.identity.seed, "camera", LAPTOP_CAMERAS.len());
    // Only a laptop has a battery, and a camera of its own.
    let has_battery = device.is_some_and(|device| device.battery.is_some());
    let built_in = match kind {
        DeviceKind::Android | DeviceKind::Iphone => cameras,
        DeviceKind::Mac => u8::from(!is(&["mini", "studio"])),
        DeviceKind::This | DeviceKind::Windows | DeviceKind::Linux => u8::from(has_battery),
    };
    let built_in = built_in.min(cameras);
    let webcams = WEBCAMS.iter().cycle().skip(drawn);
    let webcams: Vec<_> = webcams.take((cameras - built_in).into()).collect();
    // The last of the microphones are in them.
    let own = usize::from(microphones).saturating_sub(webcams.len());
    let own = own.max(usize::from(built_in.min(microphones)));

    let mut devices = Vec::new();
    for count in 0..usize::from(microphones) {
        let (label, group) = match webcams.get(count.wrapping_sub(own)) {
            Some((name, _)) => (
                match kind {
                    DeviceKind::Mac => (*name).to_owned(),
                    DeviceKind::Linux => format!("{name} Analog Stereo"),
                    _ => format!("Microphone ({name})"),
                },
                format!("webcam-{}", count - own),
            ),
            None => (microphone.to_owned(), format!("sound-{count}")),
        };
        devices.push(json!({ "kind": "audioinput", "label": label, "group": group }));
    }
    for count in 0..built_in {
        let (label, facing) = match (kind, count) {
            (DeviceKind::Iphone, 0) => ("Front Camera".to_owned(), "user"),
            (DeviceKind::Iphone, _) => ("Back Camera".to_owned(), "environment"),
            (DeviceKind::Android, 0) => ("camera 1, facing front".to_owned(), "user"),
            (DeviceKind::Android, _) => (
                format!("camera {}, facing back", (count - 1) * 2),
                "environment",
            ),
            (DeviceKind::Mac, _) => ("FaceTime HD Camera".to_owned(), "user"),
            _ => (
                LAPTOP_CAMERAS[drawn % LAPTOP_CAMERAS.len()].to_owned(),
                "user",
            ),
        };
        let group = format!("camera-{count}");
        devices.push(
            json!({ "kind": "videoinput", "label": label, "group": group, "facing": facing }),
        );
    }
    for (count, (name, number)) in webcams.iter().enumerate() {
        let (label, group) = (format!("{name} ({number})"), format!("webcam-{count}"));
        devices.push(json!({ "kind": "videoinput", "label": label, "group": group }));
    }
    devices.push(json!({ "kind": "audiooutput", "label": speaker, "group": "sound-0" }));
    json!({
        "audioinput_count": microphones,
        "videoinput_count": cameras,
        "audiooutput_count": 1,
        "devices": devices,
    })
}

fn voices(kind: DeviceKind) -> Vec<Value> {
    let local: &[(&str, &str)] = match kind {
        DeviceKind::This | DeviceKind::Windows => &WINDOWS_VOICES,
        DeviceKind::Mac | DeviceKind::Iphone => &MAC_VOICES,
        DeviceKind::Linux => &[],
        DeviceKind::Android => &ANDROID_VOICES,
    };
    // A phone speaks by itself.
    let remote: &[(&str, &str)] = if kind.is_phone() { &[] } else { &GOOGLE_VOICES };
    let here = local.iter().map(|voice| (voice, true));
    let voices = here.chain(remote.iter().map(|voice| (voice, false)));
    let voices = voices.enumerate().map(|(ix, ((name, lang), is_local))| {
        json!({ "name": name, "lang": lang, "local_service": is_local, "default": ix == 0 })
    });
    voices.collect()
}

/// This computer draws the letters, so what it does not have is drawn with what it has.
fn generic_fonts(kind: DeviceKind) -> Value {
    let (sans, serif, mono, cursive, fantasy) = match kind {
        DeviceKind::Mac | DeviceKind::Iphone => {
            ("Helvetica", "Times", "Menlo", "Apple Chancery", "Papyrus")
        }
        DeviceKind::Linux | DeviceKind::Android => {
            ("Arial", "Times New Roman", "Courier New", "Arial", "Arial")
        }
        DeviceKind::This | DeviceKind::Windows => (
            "Arial",
            "Times New Roman",
            "Consolas",
            "Comic Sans MS",
            "Impact",
        ),
    };
    json!({
        "sans-serif": sans,
        "serif": serif,
        "monospace": mono,
        "cursive": cursive,
        "fantasy": fantasy,
    })
}

/// The keys of the layout most sites expect; the real one may tell where the person is from. A
/// phone has none, but told of none the engine would show the real one.
fn keyboard(kind: DeviceKind) -> Map<String, Value> {
    const SIGNS: [(&str, &str); 11] = [
        ("Backquote", "`"),
        ("Minus", "-"),
        ("Equal", "="),
        ("BracketLeft", "["),
        ("BracketRight", "]"),
        ("Backslash", "\\"),
        ("Semicolon", ";"),
        ("Quote", "'"),
        ("Comma", ","),
        ("Period", "."),
        ("Slash", "/"),
    ];
    let letters =
        ('A'..='Z').map(|key| (format!("Key{key}"), key.to_ascii_lowercase().to_string()));
    let digits = ('0'..='9').map(|key| (format!("Digit{key}"), key.to_string()));
    // It is on no keyboard of this layout, and every system makes something else of it.
    let extra = match kind {
        DeviceKind::Mac | DeviceKind::Iphone => "§",
        DeviceKind::Linux | DeviceKind::Android => "<",
        DeviceKind::This | DeviceKind::Windows => "\\",
    };
    let signs = SIGNS.into_iter().chain([("IntlBackslash", extra)]);
    let signs = signs.map(|(key, sign)| (key.to_owned(), sign.to_owned()));
    let keys = letters.chain(digits).chain(signs);
    keys.map(|(key, sign)| (key, json!(sign))).collect()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use hp_domain::identity::ScreenSize;
    use hp_domain::profile::LaunchOptions;

    use super::*;
    use crate::launch::Network;
    use crate::launch::tests::{NETWORK, identity, launch, monitor};

    fn device(kind: DeviceKind, model: &str, renderer: &str) -> Identity {
        let mut identity = identity(Machine::AliasMode {
            cores: Some(8),
            memory: Some(8),
            fonts: vec!["Arial".into(); 200],
        });
        identity.os = Os {
            family: kind.family().unwrap(),
            version: "15".into(),
        };
        identity.screen = Some(ScreenSize {
            width: 412,
            height: 915,
        });
        identity.device = Some(Device {
            kind,
            model: model.into(),
            gpu: Gpu {
                vendor: "ARM".into(),
                renderer: renderer.into(),
            },
            density: 26_250,
            battery: Some(50),
            cameras: 2,
            microphones: 1,
        });
        identity
    }

    #[test]
    fn a_phone_is_a_phone_everywhere() {
        let identity = device(DeviceKind::Android, "Pixel 8", "Mali-G715");
        let options = LaunchOptions::default();
        let machine = describe(&launch(&identity, &options));
        assert!(!identity.is_drawn());
        let agent = machine["browser"]["user_agent"].as_str().unwrap();
        assert!(agent.contains("Android 10; K") && agent.contains("Chrome/159.0.0.0 Mobile"));
        let platform = &machine["platform"];
        assert_eq!(platform["mobile"], true);
        assert_eq!(platform["model"], "Pixel 8");
        assert_eq!(platform["version"], "15.0.0");
        assert_eq!(platform["navigator_platform"], "Linux armv81");
        assert_eq!(machine["screen"]["avail_height"], 915);
        assert_eq!(machine["screen"]["device_pixel_ratio"], 2.625);
        assert_eq!(machine["input"]["pointer_type"], "coarse");
        assert_eq!(machine["webgpu"]["info"]["vendor"], "arm");
        assert_eq!(machine["media"]["videoinput_count"], 2);
        assert_eq!(machine["memory"]["total_bytes"], 8 * GIBIBYTE);
        assert_eq!(machine["locale"]["timezone"], "Europe/Berlin");
    }

    #[test]
    fn the_card_of_a_mac_does_not_show_through() {
        let on = |here, kind, renderer| {
            let told = card(&device(kind, "", renderer), here);
            Value::Object(told.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
        };
        let nvidia = "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)";
        let has = |list: &Value, name: &str| list.as_array().unwrap().contains(&json!(name));
        let windows = on(OsFamily::Macos, DeviceKind::Windows, nvidia);
        assert_eq!(windows["webgpu"]["info"]["architecture"], "ampere");
        assert!(!has(
            &windows["webgpu"]["features"],
            "texture-compression-astc"
        ));
        assert!(!has(
            &windows["gl_extensions"],
            "WEBGL_compressed_texture_astc"
        ));
        assert_eq!(windows["gl_limits"]["ALIASED_POINT_SIZE_RANGE_MAX"], 1024);
        // On Windows it can do the same by itself.
        let here = on(OsFamily::Windows, DeviceKind::Windows, nvidia);
        assert!(here.get("gl_extensions").is_none() && here.get("gl_limits").is_none());

        // A Mac on another computer has a processor of Intel and nothing of Windows in it.
        let amd = "ANGLE (AMD, ANGLE Metal Renderer: AMD Radeon Pro 5300M, Unspecified Version)";
        let mac = on(OsFamily::Windows, DeviceKind::Mac, amd);
        assert_eq!(mac["gl_limits"]["ALIASED_POINT_SIZE_RANGE_MAX"], 511);
        assert!(!has(&mac["gl_extensions"], "WEBGL_debug_shaders"));
        assert!(!has(&mac["webgpu"]["features"], "texture-compression-astc"));
        assert_eq!(mac["webgpu"]["info"]["architecture"], "rdna-1");
        let processor = |renderer| {
            let told = platform(&device(DeviceKind::Mac, "pro-16-2019", renderer));
            (told["architecture"].clone(), told["model"].clone())
        };
        assert_eq!(processor(amd), (json!("x86"), json!("")));
        let apple = "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)";
        assert_eq!(processor(apple).0, "arm");

        // A card of NVIDIA has other numbers with Linux than with Windows, wherever the browser runs.
        let vulkan =
            "ANGLE (NVIDIA, Vulkan 1.4.312 (NVIDIA NVIDIA GeForce RTX 3060 (0x00002504)), NVIDIA)";
        for here in [OsFamily::Windows, OsFamily::Macos] {
            let linux = on(here, DeviceKind::Linux, vulkan);
            let limits = &linux["gl_limits"];
            assert_eq!(limits["MAX_VERTEX_UNIFORM_VECTORS"], 4096);
            assert_eq!(limits["ALIASED_POINT_SIZE_RANGE_MAX"], 2047.9375);
            let medium = &linux["gl_precisions"]["FRAGMENT_SHADER.MEDIUM_FLOAT"];
            assert_eq!(medium["precision"], 10);
            let extensions = &linux["gl_extensions"];
            assert!(!has(extensions, "KHR_parallel_shader_compile"));
            assert!(has(extensions, "WEBGL_polygon_mode"));
        }

        let phone = on(OsFamily::Macos, DeviceKind::Android, "Mali-G715");
        let renderer = "ANGLE (ARM, Mali-G715, OpenGL ES 3.2)";
        assert_eq!(phone["gpu"]["unmasked_renderer"], renderer);
        assert!(!has(&phone["gl_extensions"], "WEBGL_debug_shaders"));
        assert_eq!(phone["gl_limits"]["MAX_TEXTURE_SIZE"], 8192);
        let phone = on(OsFamily::Windows, DeviceKind::Android, "Mali-G715");
        assert_eq!(phone["gpu"]["unmasked_renderer"], "Mali-G715");
        assert_eq!(phone["gl_limits"]["MAX_TEXTURE_SIZE"], 8192);
    }

    #[test]
    fn nothing_of_this_computer_shows_through() {
        let options = LaunchOptions::default();
        for (kind, sound, key, pointer) in [
            (DeviceKind::Windows, 480, "\\", "fine"),
            (DeviceKind::Mac, 256, "§", "fine"),
            (DeviceKind::Linux, 512, "<", "fine"),
            (DeviceKind::Android, 192, "<", "coarse"),
            (DeviceKind::Iphone, 128, "§", "coarse"),
        ] {
            let identity = device(kind, "", "Apple GPU");
            let machine = describe(&launch(&identity, &options));
            // The monitor beside its own, the sound and the keys the person has.
            assert_eq!(machine["screen"]["is_extended"], false, "{kind:?}");
            assert_eq!(machine["audio"]["hardware_buffer_frames"], sound);
            let keys = &machine["keyboard"]["layout_map"];
            assert_eq!(keys["IntlBackslash"], key, "{kind:?}");
            assert_eq!(machine["input"]["pointer_type"], pointer, "{kind:?}");
            let is_apple = matches!(kind, DeviceKind::Mac | DeviceKind::Iphone);
            let gamut = if is_apple { "p3" } else { "srgb" };
            assert_eq!(machine["screen"]["color_gamut"], gamut, "{kind:?}");
        }
    }

    #[test]
    fn shaders_are_not_shown_in_the_language_of_another_system() {
        for here in [OsFamily::Windows, OsFamily::Macos] {
            for kind in [DeviceKind::Linux, DeviceKind::Android, DeviceKind::Iphone] {
                let told = card(&device(kind, "", "Mali-G715"), here);
                let named = told.iter().find(|(key, _)| *key == "gl_extensions");
                let (_, extensions) = named.expect("a list of its own");
                let extensions = extensions.as_array().unwrap();
                assert!(!extensions.contains(&json!("WEBGL_debug_shaders")));
                assert!(extensions.contains(&json!("WEBGL_debug_renderer_info")));
            }
        }
    }

    /// Out of the captures of real computers in `corpus/anchors` of the engine.
    #[test]
    fn a_card_can_do_what_one_like_it_was_seen_to_do() {
        const EVERYTHING: [&str; 23] = [
            "bgra8unorm-storage",
            "clip-distances",
            "core-features-and-limits",
            "depth-clip-control",
            "depth32float-stencil8",
            "dual-source-blending",
            "float32-blendable",
            "float32-filterable",
            "indirect-first-instance",
            "primitive-index",
            "rg11b10ufloat-renderable",
            "shader-f16",
            "subgroup-size-control",
            "subgroups",
            "texture-component-swizzle",
            "texture-compression-astc",
            "texture-compression-astc-sliced-3d",
            "texture-compression-bc",
            "texture-compression-bc-sliced-3d",
            "texture-compression-etc2",
            "texture-formats-tier1",
            "texture-formats-tier2",
            "timestamp-query",
        ];
        let nvidia =
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0, D3D11)";
        let intel =
            "ANGLE (Intel, Intel(R) UHD Graphics 630 (0x00003E92) Direct3D11 vs_5_0, D3D11)";
        let vulkan = "ANGLE (NVIDIA, Vulkan 1.4.312 (NVIDIA NVIDIA GeForce RTX 4070 (0x00002786)), \
                      NVIDIA)";
        let apple = "ANGLE (Apple, ANGLE Metal Renderer: Apple M4 Max, Unspecified Version)";
        for (kind, renderer, missing) in [
            (DeviceKind::Windows, nvidia, &["astc", "etc2"][..]),
            (DeviceKind::Windows, intel, &["astc", "etc2", "subgroup"]),
            (DeviceKind::Linux, vulkan, &["astc", "etc2", "shader-f16"]),
            (DeviceKind::Mac, apple, &[]),
        ] {
            let told = card(&device(kind, "", renderer), OsFamily::HERE);
            let (_, webgpu) = told.iter().find(|(key, _)| *key == "webgpu").unwrap();
            let features = webgpu["features"].as_array().unwrap();
            let mut features: Vec<&str> = features.iter().filter_map(Value::as_str).collect();
            features.sort_unstable();
            let is_there = |name: &&str| !missing.iter().any(|missing| name.contains(missing));
            let wanted: Vec<&str> = EVERYTHING.into_iter().filter(is_there).collect();
            assert_eq!(features, wanted, "{renderer}");
        }
    }

    #[test]
    fn threads_go_side_by_side_as_the_card_and_the_system_have_it() {
        let direct = |maker: &str, card: &str| {
            format!("ANGLE ({maker}, {card} Direct3D11 vs_5_0 ps_5_0, D3D11)")
        };
        let metal = |maker: &str, card: &str| {
            format!("ANGLE ({maker}, ANGLE Metal Renderer: {card}, Unspecified Version)")
        };
        let mesa = |card: &str| format!("ANGLE (Intel, Mesa Intel(R) {card}, OpenGL 4.6)");
        let (none, some, both): (&[&str], &[&str], &[&str]) =
            (&[], &["subgroups"], &["subgroup-size-control", "subgroups"]);
        let (windows, mac, linux) = (DeviceKind::Windows, DeviceKind::Mac, DeviceKind::Linux);
        for (kind, renderer, least, most, wanted) in [
            (
                windows,
                direct("NVIDIA", "NVIDIA GeForce RTX 3060 (0x00002504)"),
                32,
                32,
                both,
            ),
            (
                windows,
                direct("Intel", "Intel(R) UHD Graphics 630 (0x00003E92)"),
                16,
                16,
                none,
            ),
            (
                windows,
                direct("Intel", "Intel(R) Iris(R) Xe Graphics (0x00009A49)"),
                8,
                16,
                none,
            ),
            (
                windows,
                direct("AMD", "Radeon RX 580 Series (0x000067DF)"),
                64,
                64,
                both,
            ),
            (
                windows,
                direct("AMD", "AMD Radeon RX 6600 (0x000073FF)"),
                32,
                64,
                both,
            ),
            (mac, metal("Apple", "Apple M3"), 32, 32, both),
            (mac, metal("AMD", "AMD Radeon Pro 5300M"), 4, 64, some),
            (
                mac,
                metal("Intel", "Intel(R) UHD Graphics 630"),
                4,
                64,
                none,
            ),
            (
                mac,
                metal("Intel", "Intel(R) Iris(TM) Plus Graphics"),
                4,
                64,
                some,
            ),
            (linux, mesa("UHD Graphics 620 (KBL GT2)"), 8, 32, none),
            (linux, mesa("Xe Graphics (TGL GT2)"), 8, 32, both),
            (DeviceKind::Android, "Adreno (TM) 740".into(), 64, 128, both),
            (DeviceKind::Android, "Adreno (TM) 830".into(), 64, 64, both),
            (DeviceKind::Android, "Mali-G715".into(), 16, 16, both),
            (DeviceKind::Android, "Mali-G52 MC2".into(), 8, 8, both),
            (DeviceKind::Android, "Mali-G72".into(), 4, 4, both),
        ] {
            let told = card(&device(kind, "", &renderer), OsFamily::Windows);
            let (_, webgpu) = told.iter().find(|(key, _)| *key == "webgpu").unwrap();
            let info = &webgpu["info"];
            let sizes = (&info["subgroup_min_size"], &info["subgroup_max_size"]);
            assert_eq!(sizes, (&json!(least), &json!(most)), "{renderer}");
            let features = webgpu["features"].as_array().unwrap();
            let mut features: Vec<&str> = features.iter().filter_map(Value::as_str).collect();
            features.retain(|name| name.starts_with("subgroup"));
            features.sort_unstable();
            assert_eq!(features, wanted, "{renderer}");
        }
    }

    #[test]
    fn a_camera_is_in_a_laptop_or_on_a_monitor() {
        let options = LaunchOptions::default();
        let labels = |identity: &Identity| -> Vec<String> {
            let told = inputs(&launch(identity, &options));
            let told = told["devices"].as_array().unwrap().iter();
            let told = told.map(|device| format!("{} {}", device["group"], device["label"]));
            told.map(|told| told.replace('"', "")).collect()
        };
        let mut laptop = device(DeviceKind::Windows, "", "x");
        let own = laptop.device.as_mut().unwrap();
        (own.cameras, own.microphones) = (1, 1);
        let mut tower = laptop.clone();
        assert_eq!(
            labels(&laptop)[..2],
            [
                "sound-0 Microphone (Realtek(R) Audio)",
                "camera-0 USB2.0 HD UVC WebCam (13d3:56a2)"
            ]
        );
        tower.device.as_mut().unwrap().battery = None;
        assert_eq!(
            labels(&tower)[..2],
            [
                "webcam-0 Microphone (HD Pro Webcam C920)",
                "webcam-0 HD Pro Webcam C920 (046d:082d)"
            ]
        );
        let own = tower.device.as_mut().unwrap();
        (own.kind, own.cameras, own.microphones) = (DeviceKind::Linux, 2, 3);
        assert_eq!(
            labels(&tower)[..5],
            [
                "sound-0 Built-in Audio Analog Stereo",
                "webcam-0 HD Pro Webcam C920 Analog Stereo",
                "webcam-1 Logitech BRIO Analog Stereo",
                "webcam-0 HD Pro Webcam C920 (046d:082d)",
                "webcam-1 Logitech BRIO (046d:085e)"
            ]
        );
        tower.device.as_mut().unwrap().microphones = 0;
        assert_eq!(labels(&tower).len(), 3);
        let mut mac = device(DeviceKind::Mac, "imac-24-m4", "x");
        assert!(labels(&mac).contains(&"camera-0 FaceTime HD Camera".to_owned()));
        mac.device.as_mut().unwrap().model = "mini-m4".to_owned();
        assert!(!labels(&mac).iter().any(|label| label.contains("FaceTime")));
        let phone = device(DeviceKind::Android, "Pixel 8", "Mali-G715");
        assert_eq!(labels(&phone)[1], "camera-0 camera 1, facing front");
    }

    #[test]
    fn a_system_has_the_three_numbers_of_its_version() {
        let mut mac = device(DeviceKind::Mac, "", "x");
        for (version, wanted) in [("26.2", "26.2.0"), ("15.8.4", "15.8.4"), ("27", "27.0.0")] {
            version.clone_into(&mut mac.os.version);
            assert_eq!(platform(&mac)["version"], wanted);
        }
    }

    /// Colours of ten bits and brightness beyond white go together there.
    #[test]
    fn only_the_macbook_pro_of_today_is_brighter_than_white() {
        let options = LaunchOptions::default();
        let apple = "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)";
        let amd = "ANGLE (AMD, ANGLE Metal Renderer: AMD Radeon Pro 5300M, Unspecified Version)";
        for (model, renderer, wanted) in [
            ("pro-16-m4-max", apple, true),
            ("pro-13-m2", apple, false),
            ("mini-m4", apple, false),
            ("pro-16-2019", amd, false),
        ] {
            let mac = device(DeviceKind::Mac, model, renderer);
            let screen = screen(&launch(&mac, &options));
            assert_eq!(screen["hdr"], wanted, "{model}");
        }
        let mut beside = device(DeviceKind::Mac, "pro-16-m4-max", apple);
        beside.device.as_mut().unwrap().density = 10_000;
        let screen = screen(&launch(&beside, &options));
        let told = (
            &screen["hdr"],
            &screen["color_depth"],
            &screen["color_gamut"],
        );
        assert_eq!(told, (&json!(false), &json!(24), &json!("srgb")));
    }

    #[test]
    fn the_network_is_as_slow_as_the_way() {
        let identity = device(DeviceKind::Windows, "", "x");
        let options = LaunchOptions::default();
        for (latency, wanted) in [(None, 50), (Some(480), 240), (Some(90_000), 3000)] {
            let way = Network {
                latency,
                ..NETWORK.clone()
            };
            let launch = Launch {
                network: &way,
                ..launch(&identity, &options)
            };
            let told = network(&launch);
            assert_eq!(told["http_rtt_ms"], wanted);
            assert_eq!(told["downlink_mbps"], 2.15);
        }
    }

    #[test]
    fn a_full_battery_is_on_the_mains() {
        let charging = json!({ "present": true, "charging": true, "level": 1.0 });
        assert_eq!(battery(Some(Device::FULL)), charging);
        let running = battery(Some(50));
        assert_eq!(
            (&running["charging"], &running["level"]),
            (&json!(false), &json!(0.5))
        );
        assert_eq!(battery(None), json!({ "present": false }));
    }

    #[test]
    fn a_card_is_of_the_family_its_number_says() {
        let told = |renderer: &str| {
            let renderer = renderer.to_owned();
            let vendor = String::new();
            let (vendor, architecture) = family(&Gpu { vendor, renderer });
            (vendor.to_owned(), architecture.to_owned())
        };
        for (renderer, vendor, architecture) in [
            // One name for processors of three generations.
            (
                "ANGLE (Intel, Intel(R) UHD Graphics (0x00009B41) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "intel",
                "gen-9",
            ),
            (
                "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A78) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "intel",
                "gen-12lp",
            ),
            (
                "ANGLE (AMD, AMD Radeon(TM) Graphics (0x00001638) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "amd",
                "gcn-5",
            ),
            (
                "ANGLE (AMD, AMD Radeon RX 5700 XT (0x0000731F) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "amd",
                "rdna-1",
            ),
            (
                "ANGLE (NVIDIA, Vulkan 1.4.312 (NVIDIA NVIDIA GeForce GTX 970 (0x000013C2)), NVIDIA)",
                "nvidia",
                "maxwell",
            ),
            (
                "ANGLE (Intel, Mesa Intel(R) Xe Graphics (TGL GT2), OpenGL 4.6)",
                "intel",
                "gen-12lp",
            ),
            (
                "ANGLE (AMD, ANGLE Metal Renderer: AMD Radeon Pro 555X, Unspecified Version)",
                "amd",
                "gcn-4",
            ),
            ("Adreno (TM) 830", "qualcomm", "adreno-8xx"),
            ("Mali-G52 MC2", "arm", "bifrost"),
        ] {
            let wanted = (vendor.to_owned(), architecture.to_owned());
            assert_eq!(told(renderer), wanted, "{renderer}");
        }
    }

    #[test]
    fn a_machine_fits_a_command_line() {
        // Windows takes 32767 characters, and the engine gives its children the same again.
        for kind in [DeviceKind::Mac, DeviceKind::Windows, DeviceKind::Linux] {
            let identity = device(kind, "", "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, x)");
            let options = LaunchOptions::default();
            let machine = describe(&launch(&identity, &options)).to_string();
            let coded = base64::engine::general_purpose::STANDARD.encode(machine);
            assert!(coded.len() < 24_000, "{kind:?}: {}", coded.len());
        }
    }

    /// The two versions of `WebGL` have names of their own for the same.
    #[test]
    fn a_phone_can_do_the_same_in_both_versions_of_webgl() {
        for (first, second) in [
            ("WEBGL_color_buffer_float", "EXT_color_buffer_float"),
            (
                "EXT_disjoint_timer_query",
                "EXT_disjoint_timer_query_webgl2",
            ),
        ] {
            let has = |name| PHONE_EXTENSIONS.contains(&name);
            assert_eq!((has(first), has(second)), (true, true), "{first}");
        }
    }

    /// Whatever all profiles of a person would have in common besides the graphics card.
    #[test]
    fn this_computer_shows_itself_and_nothing_of_the_person() {
        let machine = |fonts: &[&str]| Machine::AliasMode {
            cores: None,
            memory: None,
            fonts: fonts.iter().copied().map(str::to_owned).collect(),
        };
        let mut this = identity(machine(&["Arial"]));
        let options = LaunchOptions::default();
        for agent in [None, Some("Mozilla/5.0 (Windows NT 10.0) Chrome/1.0.0.0")] {
            this.user_agent = agent.map(str::to_owned);
            assert!(!this.is_drawn());
            let told = describe(&launch(&this, &options));
            let named = told["browser"]["user_agent"].as_str().unwrap();
            assert!(named.contains("Chrome/159.0.0.0"), "{named}");
            assert_eq!(told["battery"], json!({ "present": false }));
            assert_eq!(told["media"]["videoinput_count"], 1);
            assert_eq!(told["fonts"]["enumeration_allowlist"], json!(["Arial"]));
            assert_eq!(told["screen"]["is_extended"], false);
            for usual in ["speech", "audio", "keyboard", "network", "theme"] {
                assert!(told[usual].is_object(), "{usual}");
            }
            // The browser and its headers know them better.
            for real in [
                "gpu",
                "webgpu",
                "gl_limits",
                "gl_extensions",
                "cpu",
                "memory",
            ] {
                assert!(told.get(real).is_none(), "{real}");
            }
            for (part, real) in [
                ("platform", "version"),
                ("platform", "architecture"),
                ("screen", "device_pixel_ratio"),
                ("screen", "avail_height"),
            ] {
                assert!(told[part].get(real).is_none(), "{part}.{real}");
            }
        }
        this.os.family = OsFamily::Macos;
        let told = describe(&launch(&this, &options));
        assert_eq!(told["platform"]["name"], "macOS");
        assert_eq!(told["keyboard"]["layout_map"]["IntlBackslash"], "§");
        assert_eq!(told["audio"]["hardware_buffer_frames"], 256);
        // Beside another screen the monitor and its bars do not show.
        let real = this.screen.map(monitor);
        this.screen = Some(ScreenSize {
            width: 1440,
            height: 900,
        });
        let smaller = Launch {
            monitor: real,
            ..launch(&this, &options)
        };
        let told = describe(&smaller);
        assert_eq!(told["screen"]["width"], 1440);
        assert!(told["screen"]["avail_height"].as_u64().unwrap() < 900);
    }
}
