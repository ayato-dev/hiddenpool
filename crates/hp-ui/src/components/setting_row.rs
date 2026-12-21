//! One setting in one line: an icon, a name with a plain explanation, and the control
//! (07 §8.1).

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use crate::assets::icon;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// The line under the name of a setting.
#[derive(Debug, Clone)]
pub enum Explanation {
    /// What the setting does.
    Plain(SharedString),
    /// A value to read, such as a path or a version.
    Data(SharedString),
    /// The setting does not work as asked, and why.
    Problem(SharedString),
}

#[derive(IntoElement)]
pub struct SettingRow {
    icon: IconName,
    title: SharedString,
    explanation: Explanation,
    found: bool,
    control: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(icon: IconName, title: impl Into<SharedString>, explanation: Explanation) -> Self {
        Self {
            icon,
            title: title.into(),
            explanation,
            found: false,
            control: Vec::new(),
        }
    }

    /// Marks a row the search has found.
    #[must_use]
    pub fn found(mut self, found: bool) -> Self {
        self.found = found;
        self
    }
}

/// Children are the control on the right.
impl ParentElement for SettingRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.control.extend(elements);
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (text, color, role) = match self.explanation {
            Explanation::Plain(text) => (text, t.text.tertiary, TextRole::Small),
            Explanation::Data(text) => (text, t.text.secondary, TextRole::Mono),
            Explanation::Problem(text) => (text, t.signal.fg, TextRole::Small),
        };
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .py(px(16.))
            .when(self.found, |this| {
                this.px(px(12.)).mx(px(-12.)).bg(t.water.back)
            })
            .child(icon(self.icon, metrics::ICON_LARGE, t.text.secondary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_role(TextRole::BodyStrong)
                            .text_color(t.text.primary)
                            .child(self.title),
                    )
                    .child(div().text_role(role).text_color(color).child(text)),
            )
            .children(self.control)
    }
}
