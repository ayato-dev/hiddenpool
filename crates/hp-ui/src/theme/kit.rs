//! Our tokens in the terms of the gpui-kit theme, for the parts of the interface the kit draws
//! itself: text fields, the command palette, menus, tooltips, dialogs and toasts.

use gpui_kit::component::{Theme, ThemeMode as KitMode};
use gpui_kit::{Anchor, Hsla, px};

use super::{MONO_FONT, ThemeMode, Tokens, UI_FONT};
use crate::metrics;

pub(super) fn mode(mode: ThemeMode) -> KitMode {
    match mode {
        ThemeMode::Light => KitMode::Light,
        ThemeMode::Dark => KitMode::Dark,
    }
}

pub(super) fn project(t: &Tokens, theme: &mut Theme) {
    theme.font_family = UI_FONT.into();
    theme.mono_font_family = MONO_FONT.into();
    theme.font_size = px(15.);
    theme.mono_font_size = px(14.);
    theme.radius = px(12.);
    theme.radius_lg = metrics::RADIUS_WINDOW;
    theme.shadow = true;
    theme.focus_ring = true;

    let toasts = &mut theme.notification;
    toasts.placement = Anchor::BottomRight;
    toasts.max_items = 3;
    toasts.width = metrics::TOAST;
    toasts.margins.right = px(24.);
    toasts.margins.bottom = px(24.);

    let c = &mut theme.colors;
    c.background = t.bg.island;
    c.foreground = t.text.primary;
    // Blocks differ by their tone, so nothing has an outline.
    c.border = Hsla::transparent_black();
    c.window_border = Hsla::transparent_black();
    c.input = Hsla::transparent_black();
    c.ring = t.line.focus;
    c.caret = t.text.primary;
    c.selection = t.line.focus.opacity(0.28);
    c.muted = t.bg.field;
    c.muted_foreground = t.text.tertiary;

    c.primary = t.accent.fill;
    c.primary_hover = t.accent.hover;
    c.primary_active = t.accent.hover;
    c.primary_foreground = t.accent.on;
    c.secondary = t.bg.field;
    c.secondary_hover = t.bg.hover;
    c.secondary_active = t.bg.pressed;
    c.secondary_foreground = t.text.primary;
    let (pop, lit) = t.bg.pop();
    // What the pointer or the keyboard is on in a menu.
    c.accent = lit;
    c.accent_foreground = t.text.primary;
    c.danger = t.signal.fg;
    c.danger_foreground = t.bg.island;

    c.popover = pop;
    c.popover_foreground = t.text.primary;
    c.overlay = t.bg.scrim;

    c.list = t.bg.island;
    c.list_hover = t.bg.hover;
    c.list_active = t.bg.hover;
    c.list_active_border = Hsla::transparent_black();

    c.scrollbar_thumb = t.line.control.opacity(0.45);
    c.scrollbar_thumb_hover = t.line.control;
}
