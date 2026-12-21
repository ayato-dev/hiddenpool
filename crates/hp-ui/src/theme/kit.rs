//! Our tokens in the terms of the gpui-kit theme, so its components look like ours.

use gpui_kit::component::{Theme, ThemeMode as KitMode};
use gpui_kit::{Anchor, px};

use super::{MONO_FONT, SANS_FONT, ThemeMode, Tokens};
use crate::metrics;

pub(super) fn mode(mode: ThemeMode) -> KitMode {
    match mode {
        ThemeMode::Day => KitMode::Light,
        ThemeMode::Night => KitMode::Dark,
    }
}

/// Sets every colour a component of this program may read.
pub(super) fn project(t: &Tokens, theme: &mut Theme) {
    theme.font_family = SANS_FONT.into();
    theme.mono_font_family = MONO_FONT.into();
    theme.font_size = px(15.);
    theme.mono_font_size = px(14.);
    theme.radius = metrics::RADIUS;
    theme.radius_lg = metrics::RADIUS_LARGE;
    theme.focus_ring = true;

    let toasts = &mut theme.notification;
    toasts.placement = Anchor::BottomRight;
    toasts.max_items = 3;
    toasts.width = metrics::TOAST;
    toasts.margins.right = px(24.);
    toasts.margins.bottom = px(24.);

    let c = &mut theme.colors;
    c.background = t.bg.page;
    c.foreground = t.text.primary;
    c.border = t.line.rope;
    c.input = t.line.control;
    c.ring = t.line.focus;
    c.caret = t.text.primary;
    c.selection = t.accent.fill.opacity(0.28);
    c.muted = t.bg.field;
    c.muted_foreground = t.text.tertiary;
    c.link = t.accent.fill;
    c.link_hover = t.accent.fill;
    c.link_active = t.accent.fill;

    c.primary = t.accent.fill;
    c.primary_hover = t.accent.fill_hover;
    c.primary_active = t.accent.fill_pressed;
    c.primary_foreground = t.text.on_accent;
    c.button_primary = t.accent.fill;
    c.button_primary_hover = t.accent.fill_hover;
    c.button_primary_active = t.accent.fill_pressed;
    c.button_primary_foreground = t.text.on_accent;

    c.secondary = t.bg.raised;
    c.secondary_hover = t.bg.hover;
    c.secondary_active = t.bg.pressed;
    c.secondary_foreground = t.text.primary;
    c.button = t.bg.raised;
    c.button_hover = t.bg.hover;
    c.button_active = t.bg.pressed;
    c.button_foreground = t.text.primary;
    c.accent = t.bg.hover;
    c.accent_foreground = t.text.primary;

    c.danger = t.signal.fg;
    c.danger_foreground = t.bg.raised;

    c.popover = t.bg.raised;
    c.popover_foreground = t.text.primary;
    c.overlay = t.bg.scrim;
    c.window_border = t.line.rope;

    c.list = t.bg.raised;
    c.list_hover = t.bg.hover;
    c.list_active = t.water.back;
    c.list_active_border = t.line.focus;

    c.switch = t.line.control;
    c.switch_thumb = t.text.on_accent;
    c.scrollbar_thumb = t.line.control.opacity(0.5);
    c.scrollbar_thumb_hover = t.line.control;
}
