//! What the values of a fingerprint are called.

use gpui_kit::{App, SharedString};
use hp_domain::identity::{Geolocation, IdentityEdit, Os, OsFamily, ScreenSize, WebRtc};

use crate::ui::i18n;
use crate::ui::profiles::device;
use crate::ui::proxies::words;

pub fn text(key: &str, cx: &App) -> SharedString {
    i18n::text(&format!("profiles.fingerprint.{key}"), cx)
}

pub fn system(os: &Os) -> SharedString {
    let family = match os.family {
        OsFamily::Windows => "Windows",
        OsFamily::Macos => "macOS",
        OsFamily::Linux => "Linux",
        OsFamily::Android => "Android",
        OsFamily::Ios => "iOS",
    };
    format!("{family} {}", os.version)
        .trim_end()
        .to_owned()
        .into()
}

pub fn size(screen: ScreenSize) -> SharedString {
    format!("{} × {}", screen.width, screen.height).into()
}

pub fn cores(count: u16, cx: &App) -> SharedString {
    i18n::text_counted("profiles.fingerprint.cores", usize::from(count), cx)
}

pub fn gigabytes(count: u16, cx: &App) -> SharedString {
    i18n::text_with("unit.gigabytes", "count", &count.to_string(), cx)
}

/// `125 %` for 12500.
pub fn density(density: u16, cx: &App) -> SharedString {
    percent((density + 50) / 100, cx)
}

pub fn percent(count: u16, cx: &App) -> SharedString {
    i18n::text_with("unit.percent", "count", &count.to_string(), cx)
}

/// How many there are of something that may not be there at all.
pub fn count(count: u8, cx: &App) -> SharedString {
    if count == 0 {
        text("nothing", cx)
    } else {
        count.to_string().into()
    }
}

pub fn battery(charge: Option<u8>, cx: &App) -> SharedString {
    charge.map_or_else(|| text("nothing", cx), |charge| percent(charge.into(), cx))
}

/// `German (Germany)` for `de-DE`; the tag itself when nobody has a word for it.
pub fn language(tag: &str, cx: &App) -> SharedString {
    let (language, region) = tag.split_once('-').unwrap_or((tag, ""));
    let key = format!("language.{language}");
    let name = i18n::text(&key, cx);
    if *name == *key {
        return tag.to_owned().into();
    }
    if region.is_empty() {
        return name;
    }
    format!("{name} ({})", words::country(region, cx)).into()
}

pub fn time_zone(name: &str) -> SharedString {
    name.replace('_', " ").into()
}

pub fn geolocation(answer: Geolocation, cx: &App) -> SharedString {
    match answer {
        Geolocation::Blocked => text("geolocation_blocked", cx),
        Geolocation::Exit => text("geolocation_exit", cx),
        Geolocation::At(point) => {
            let (latitude, longitude) = point.degrees();
            format!("{latitude}, {longitude}").into()
        }
    }
}

pub fn webrtc(mode: WebRtc, cx: &App) -> SharedString {
    text(
        match mode {
            WebRtc::Auto => "webrtc_auto",
            WebRtc::Connections => "webrtc_connections",
            WebRtc::Off => "webrtc_off",
        },
        cx,
    )
}

pub fn noise(noise: bool, cx: &App) -> SharedString {
    text(if noise { "noise_own" } else { "noise_real" }, cx)
}

/// The names of the changes and what they change to, in the order of the page.
pub fn changes(edit: &IdentityEdit, cx: &App) -> Vec<(SharedString, SharedString)> {
    let parts = &edit.parts;
    let mut lines = Vec::new();
    let mut say = |key: &str, value: Option<SharedString>| {
        lines.extend(value.map(|value| (text(key, cx), value)));
    };
    say("device", parts.device.map(|kind| device::name(kind, cx)));
    say("model", parts.model.clone().map(Into::into));
    say("system", parts.system.clone().map(Into::into));
    let usual = || text("agent_usual", cx);
    let agent = parts.user_agent.clone();
    say(
        "agent",
        agent.map(|own| if own.is_empty() { usual() } else { own.into() }),
    );
    let gpu = parts.gpu.as_ref().map(|gpu| gpu.name().to_owned().into());
    say("gpu", gpu);
    say("cpu", parts.cores.map(|count| cores(count, cx)));
    say("memory", parts.memory.map(|count| gigabytes(count, cx)));
    say("screen", parts.screen.map(size));
    say("density", parts.density.map(|value| density(value, cx)));
    let charge = parts.battery.map(|charge| (charge != 0).then_some(charge));
    say("battery", charge.map(|charge| battery(charge, cx)));
    say("cameras", parts.cameras.map(|cameras| count(cameras, cx)));
    say("microphones", parts.microphones.map(|some| count(some, cx)));
    let tag = edit.language.as_deref();
    say("languages", tag.map(|tag| language(tag, cx)));
    say("time_zone", edit.time_zone.as_deref().map(time_zone));
    let answer = edit.geolocation;
    say("geolocation", answer.map(|answer| geolocation(answer, cx)));
    say("noise", parts.noise.map(|own| noise(own, cx)));
    say("webrtc", edit.webrtc.map(|mode| webrtc(mode, cx)));
    lines
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use hp_domain::identity::DeviceParts;

    use super::*;

    #[gpui_kit::test]
    fn the_usual_words_of_a_browser_have_a_name(cx: &mut gpui_kit::TestAppContext) {
        let mut page = crate::ui::testing::Page::new(cx);
        let parts = DeviceParts {
            user_agent: Some(String::new()),
            ..DeviceParts::default()
        };
        page.window.update(|_, cx| {
            let told = changes(&parts.into(), cx);
            assert_eq!(told, [(text("agent", cx), text("agent_usual", cx))]);
        });
    }
}
