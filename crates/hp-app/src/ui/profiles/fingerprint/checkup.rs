//! The fingerprint checks itself (04 §11.5): a button, and what a page has seen.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{Checking, FingerprintCheck, FingerprintOutput};
use hp_domain::identity::{Aspect, Finding, Outcome, SelfCheck};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::spoken;
use hp_ui::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

use super::super::{opening, send};
use crate::ui::{format, i18n};

/// The button and what has been found, for a test.
#[cfg(all(test, feature = "test-support"))]
pub fn checkup(id: ProfileId, output: &FingerprintOutput, cx: &App) -> Vec<AnyElement> {
    let mut parts = vec![button(id, output, cx).into_any_element()];
    parts.extend(findings(output, cx));
    parts
}

pub fn button(id: ProfileId, output: &FingerprintOutput, cx: &App) -> Action {
    let is_running = output.checking == Some(Checking::Running);
    let label = if is_running { "running" } else { "check" };
    let press = Action::new(
        "fingerprint-check",
        i18n::text(&key(label), cx),
        ActionLook::Main,
        move |_, cx| send(FingerprintCheck { profile_id: id }, cx, |_, _, _| {}),
    );
    press.icon(Icon::Eye).wide().busy(is_running)
}

pub fn findings(output: &FingerprintOutput, cx: &App) -> Vec<AnyElement> {
    match (&output.checking, &output.checked) {
        (Some(Checking::Failed { problem }), _) => {
            vec![line(opening::explain(problem, cx), Mark::Bad, cx)]
        }
        (None, Some(check)) => told(check, cx),
        _ => Vec::new(),
    }
}

fn key(name: &str) -> String {
    format!("profiles.fingerprint.checkup.{name}")
}

fn told(check: &SelfCheck, cx: &App) -> Vec<AnyElement> {
    let mut lines: Vec<_> = check
        .findings
        .iter()
        .filter_map(|finding| wrong(finding, cx))
        .map(|text| line(text, Mark::Bad, cx))
        .collect();
    if lines.is_empty() {
        let at = format::moment(check.checked_at, cx);
        let fine = i18n::text_with(&key("fine"), "at", &at, cx);
        lines.push(line(fine, Mark::Good, cx));
    }
    let unknown = check.findings.iter();
    let unknown = unknown.filter(|finding| finding.outcome == Outcome::Unknown);
    let names: Vec<_> = unknown.map(|found| name(found.aspect, cx)).collect();
    if !names.is_empty() {
        let names = names.join(", ");
        let text = i18n::text_with(&key("unknown"), "names", &names, cx);
        lines.push(line(text, Mark::None, cx));
    }
    lines
}

fn name(aspect: Aspect, cx: &App) -> SharedString {
    let name = match aspect {
        Aspect::Browser => "browser",
        Aspect::System => "system",
        Aspect::Cores => "cores",
        Aspect::Memory => "memory",
        Aspect::Screen => "screen",
        Aspect::Language => "language",
        Aspect::TimeZone => "time_zone",
        Aspect::Location => "location",
        Aspect::Frame => "frame",
        Aspect::Worker => "worker",
        Aspect::Calls => "calls",
        Aspect::Driven => "driven",
        Aspect::Gpu => "gpu",
        Aspect::Touch => "touch",
        Aspect::Available => "available",
        Aspect::Density => "density",
        Aspect::Battery => "battery",
        Aspect::Headers => "headers",
    };
    i18n::text(&key(&format!("name.{name}")), cx)
}

fn wrong(finding: &Finding, cx: &App) -> Option<SharedString> {
    let Outcome::Wrong { expected, actual } = &finding.outcome else {
        return None;
    };
    Some(match finding.aspect {
        // What they are told in is not for people.
        Aspect::Location => i18n::text(&key("wrong_location"), cx),
        Aspect::Driven => i18n::text(&key("wrong_driven"), cx),
        Aspect::Calls => i18n::text_with(&key("wrong_calls"), "actual", actual, cx),
        aspect => {
            let name = name(aspect, cx);
            let values = [("name", &*name), ("expected", expected), ("actual", actual)];
            i18n::locale(cx).fill(&key("wrong"), &values).into()
        }
    })
}

#[derive(Clone, Copy)]
enum Mark {
    Good,
    Bad,
    None,
}

fn line(text: SharedString, mark: Mark, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let (icon, color, ground) = match mark {
        Mark::Good => (Some(Icon::Check), t.good.fg, t.good.bg),
        Mark::Bad => (Some(Icon::Alert), t.signal.fg, t.signal.bg),
        Mark::None => (None, t.text.tertiary, t.bg.field),
    };
    div()
        .flex()
        .gap(px(12.))
        .px(metrics::FIELD_SPACE)
        .py(metrics::FIELD_TOP)
        .rounded(metrics::RADIUS)
        .bg(ground)
        .text_role(TextRole::Body)
        .text_color(color)
        .children(icon.map(|icon| {
            div()
                .flex_none()
                .pt(px(3.))
                .child(Glyph::new(icon, metrics::ICON_SMALL))
        }))
        .child(div().flex_1().min_w_0().child(spoken(text)))
        .into_any_element()
}
