//! Help > About Mail and Help > Keyboard shortcuts. One of each is open at a time.

use crate::ui::{AboutWin, ShortcutRow, ShortcutsWin};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;

/// Where Mail's source is: the AGPL asks that its users can get it.
pub const SOURCE: &str = "https://github.com/tuanvu0995/meo-mail";

thread_local! {
    static ABOUT: RefCell<Option<AboutWin>> = const { RefCell::new(None) };
    static SHORTCUTS: RefCell<Option<ShortcutsWin>> = const { RefCell::new(None) };
}

pub fn about() {
    let shown = ABOUT.with(|a| a.borrow().as_ref().map(|w| w.show().is_ok()).unwrap_or(false));
    if shown {
        return;
    }
    let Ok(win) = AboutWin::new() else { return };
    crate::theme::follow(&win);
    win.set_version(env!("CARGO_PKG_VERSION").into());
    win.set_source(SOURCE.into());
    let weak = win.as_weak();
    win.on_dismiss(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let _ = win.show();
    ABOUT.with(|a| *a.borrow_mut() = Some(win));
}

pub fn shortcuts() {
    let shown = SHORTCUTS.with(|a| a.borrow().as_ref().map(|w| w.show().is_ok()).unwrap_or(false));
    if shown {
        return;
    }
    let Ok(win) = ShortcutsWin::new() else { return };
    crate::theme::follow(&win);
    let rows: Vec<ShortcutRow> = crate::menus::shortcut_rows(&crate::menus::main_window(false))
        .into_iter()
        .chain(crate::menus::shortcut_rows(&crate::menus::compose_window()))
        .map(|(action, keys)| ShortcutRow { action: action.into(), keys: keys.into() })
        .fold(Vec::new(), |mut all, row| {
            if !all.iter().any(|r: &ShortcutRow| r.action == row.action) {
                all.push(row);
            }
            all
        });
    win.set_rows(ModelRc::new(VecModel::from(rows)));
    let weak = win.as_weak();
    win.on_dismiss(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let _ = win.show();
    SHORTCUTS.with(|a| *a.borrow_mut() = Some(win));
}
