//! Buttons (07 §19.2). gpui-kit draws them and handles focus, keys and names; these functions
//! give them the sizes of our design. Everything the kit's `Button` can do stays available.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{ElementId, SharedString, Styled as _, px};

use crate::metrics;

fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .label(label)
        .large()
        .h(metrics::CONTROL)
        .px(px(16.))
}

/// The one main action of a page or a dialog.
pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    text_button(id, label).primary()
}

/// Any other action.
pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    text_button(id, label).outline()
}

/// A button without a visible word. `name` is what the tooltip and a screen reader say, so
/// there is no way to build one that stays silent.
pub fn icon_only(
    id: impl Into<ElementId>,
    icon: IconName,
    name: impl Into<SharedString>,
) -> Button {
    let name = name.into();
    Button::new(id)
        .icon(Icon::new(icon))
        .accessibility_label(name.clone())
        .tooltip(name)
        .ghost()
        .size(metrics::CONTROL)
}
