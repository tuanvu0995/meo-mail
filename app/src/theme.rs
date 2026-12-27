//! The MeoOS theme: light or dark and the user's accent, applied to the screens' `Theme` global. The colours
//! come from MeoOS's generated design tokens (meoos/theme_tokens.rs), never from this file.

#[allow(dead_code, clippy::all)]
#[path = "../../meoos/theme_tokens.rs"]
mod tokens;
use tokens::*;

use crate::ui::Theme;
use slint::{Color, ComponentHandle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    /// MeoOS's `ui.accent`: 0 pink, 1 blue, 2 teal, 3 green, 4 yellow, 5 red, 6 graphite.
    pub accent: usize,
    /// The window has the focus.
    pub active: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { dark: false, accent: 0, active: true }
    }
}

fn c(argb: u32) -> Color {
    Color::from_argb_encoded(argb)
}

fn rgb(rgb: u32) -> Color {
    Color::from_argb_encoded(0xFF00_0000 | rgb)
}

/// The accent as text on the background: the design's darker hue in light mode.
fn accent_text(dark: bool, accent: usize) -> u32 {
    if dark {
        return 0xFF00_0000 | ACCENTS_DARK[accent.min(6)];
    }
    match accent {
        0 => DS_LIGHT_TEXT_PINK,
        1 => DS_LIGHT_TEXT_BLUE,
        2 => DS_LIGHT_TEXT_TEAL,
        3 => DS_LIGHT_TEXT_GREEN,
        4 => DS_LIGHT_TEXT_YELLOW,
        5 => DS_LIGHT_TEXT_RED,
        _ => DS_LIGHT_DIM,
    }
}

pub fn apply<T: ComponentHandle>(window: &T, look: Look)
where
    for<'a> Theme<'a>: slint::Global<'a, T>,
{
    let t = window.global::<Theme>();
    let accent = if look.dark { ACCENTS_DARK } else { ACCENTS_LIGHT }[look.accent.min(6)];
    if look.dark {
        t.set_bg(c(DS_DARK_BG));
        t.set_surface(c(DS_DARK_SURFACE));
        t.set_bar(c(DS_DARK_BAR_BG));
        t.set_line(c(DS_DARK_LINE));
        t.set_text(c(DS_DARK_TEXT));
        t.set_dim(c(DS_DARK_DIM));
        t.set_hover(c(DS_DARK_HOVER));
        t.set_on_accent(c(DS_DARK_ON_ACCENT));
        t.set_danger(c(DS_DARK_DANGER));
        t.set_accent_hover(c(DS_DARK_DEFAULT_HOVER));
        t.set_accent_pressed(c(DS_DARK_DEFAULT_PRESSED));
    } else {
        t.set_bg(c(DS_LIGHT_BG));
        t.set_surface(c(DS_LIGHT_SURFACE));
        t.set_bar(c(DS_LIGHT_BAR_BG));
        t.set_line(c(DS_LIGHT_LINE));
        t.set_text(c(DS_LIGHT_TEXT));
        t.set_dim(c(DS_LIGHT_DIM));
        t.set_hover(c(DS_LIGHT_HOVER));
        t.set_on_accent(c(DS_LIGHT_ON_ACCENT));
        t.set_danger(c(DS_LIGHT_DANGER));
        t.set_accent_hover(c(DS_LIGHT_DEFAULT_HOVER));
        t.set_accent_pressed(c(DS_LIGHT_DEFAULT_PRESSED));
    }
    t.set_accent(rgb(accent));
    t.set_accent_text(c(accent_text(look.dark, look.accent)));
    t.set_pink(c(DS_PINK));
    t.set_teal(c(DS_TEAL));
    t.set_yellow(c(DS_YELLOW));
    t.set_red(c(DS_RED));
    t.set_green(c(DS_GREEN));
    t.set_blue(c(DS_BLUE));
    t.set_active(look.active);
}

thread_local! {
    static CURRENT: std::cell::Cell<Look> = std::cell::Cell::new(Look::default());
}

/// The look every new window starts with (the last one `set_current` was given).
pub fn current() -> Look {
    CURRENT.with(|c| c.get())
}

pub fn set_current(look: Look) {
    CURRENT.with(|c| c.set(look));
}
