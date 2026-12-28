//! Mail, the email app of MeoOS (docs/architecture.md).

mod about;
mod accounts;
mod attachments;
mod compose;
mod contacts;
mod core_bridge;
mod fixtures;
mod mail;
mod menus;
#[cfg(feature = "meoos")]
mod platform {
    pub mod meoos;
}
mod secrets;
mod shot;
mod theme;

/// The fonts MeoOS's own drawing code names; the theme tokens refer to them as `crate::gfx::Font`.
#[allow(dead_code)]
mod gfx {
    pub enum Font {
        Body,
        Bold,
        Small,
        SemiBold,
        Large,
    }
}

pub mod ui {
    slint::include_modules!();
}

use slint::ComponentHandle;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!("usage: meo-mail [--shot <inbox|invite|long|inactive|narrow|wide|scroll|compose|caret|accounts|add|wrong|servers|password|view|remove|remove-loss|empty> <light|dark> <out.png>]");
    std::process::exit(2);
}

/// `--shot`: draws one design board's window with the sample mail into a PNG.
fn shot(board: &str, look: &str, out: PathBuf) -> anyhow::Result<()> {
    let look = theme::Look { dark: look == "dark", ..Default::default() };
    shot::window();
    let (rgba, w, h) = match board {
        "inbox" | "invite" | "long" | "inactive" | "narrow" | "wide" | "scroll" | "files" | "files-fail" => {
            let look = theme::Look { active: board != "inactive", ..look };
            let win = ui::MailWindow::new()?;
            theme::apply(&win, look);
            fixtures::fill_main(&win, if board == "narrow" || board == "wide" { "invite" } else { board });
            // narrow: the invitation's buttons take two rows; wide: the window at 1152 x 664; scroll: a list that
            // scrolls, next to an invitation answered "Maybe".
            let (w, h) = match board {
                "narrow" => (800, 560),
                "wide" => (1152, 664),
                "scroll" => (1150, 440),
                "files" | "files-fail" => (800, 560),
                _ => (1150, 638),
            };
            (shot::render(&win, w, h), w, h)
        }
        "caret" => {
            let win = ui::ComposeWindow::new()?;
            theme::apply(&win, look);
            fixtures::fill_compose(&win);
            win.set_to_typing("".into());
            win.set_suggestions(slint::ModelRc::default());
            win.invoke_focus_to();
            (shot::render(&win, 638, 455), 638, 455)
        }
        "empty" => {
            let win = ui::MailWindow::new()?;
            theme::apply(&win, look);
            win.set_has_accounts(false);
            (shot::render(&win, 478, 295), 478, 295)
        }
        "compose" => {
            let win = ui::ComposeWindow::new()?;
            theme::apply(&win, look);
            fixtures::fill_compose(&win);
            (shot::render(&win, 638, 455), 638, 455)
        }
        "accounts" => {
            let win = ui::AccountsWin::new()?;
            theme::apply(&win, look);
            fixtures::fill_accounts(&win);
            (shot::render(&win, 638, 239), 638, 239)
        }
        "remove" | "remove-loss" => {
            let win = ui::RemoveAccountWin::new()?;
            theme::apply(&win, look);
            win.set_question("Remove meo@example.com?".into());
            win.set_detail(if board == "remove" { accounts::removal_detail(0, 0) } else { accounts::removal_detail(2, 1) }.into());
            (shot::render(&win, 320, 102), 320, 102)
        }
        "add" | "wrong" | "servers" | "password" | "view" => {
            let win = ui::AddAccountWin::new()?;
            theme::apply(&win, look);
            win.set_email("meo@example.com".into());
            win.set_password("************".into());
            let h = match board {
                "wrong" => {
                    win.set_error("Wrong password".into());
                    119
                }
                "password" => {
                    win.set_title_text("Password".into());
                    win.set_email_fixed(true);
                    win.set_action("Save".into());
                    win.set_error("Wrong password".into());
                    119
                }
                "servers" | "view" => {
                    win.set_view_only(board == "view");
                    if board == "view" {
                        win.set_title_text("Server settings".into());
                        win.set_password("".into());
                    }
                    win.set_servers(true);
                    win.set_imap_host("imap.example.com".into());
                    win.set_imap_port("993".into());
                    win.set_smtp_host("smtp.example.com".into());
                    win.set_smtp_port("465".into());
                    win.set_user("meo@example.com".into());
                    if board == "view" { 219 } else { 247 }
                }
                _ => 103,
            };
            (shot::render(&win, 358, h), 358, h)
        }
        _ => usage(),
    };
    shot::write_png(&out, &rgba, w, h)?;
    Ok(())
}

/// The manifest of the sandbox (MeoOS docs/sandbox-design.md, "Manifest"): an ELF note of owner `c3os`, type 1,
/// with what Mail may ask for: the network (2), the clipboard (3), notifications (8), the Downloads folder (12,
/// saving attachments). The contacts permission (21, address suggestions) exists only on MeoOS's branch `handoff`;
/// a bit the system does not know makes the manifest invalid (SBX_E_BITS), so it is added when that branch lands.
#[cfg(feature = "meoos")]
#[used]
#[unsafe(link_section = ".note.c3os")]
static MANIFEST: [u32; 9] = [5, 16, 1, u32::from_le_bytes(*b"c3os"), 0, 1 | 16 << 16, REQUESTS, 0, 0];
#[cfg(feature = "meoos")]
const REQUESTS: u32 = 1 << 2 | 1 << 3 | 1 << 8 | 1 << 12;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, board, look, out] if flag == "--shot" => shot(board, look, PathBuf::from(out)),
        [] => {
            #[cfg(feature = "meoos")]
            {
                use platform::meoos;
                meoos::init()?;
                // Mail has one process, the window's: the core runs on its threads, so this question is asked by
                // the process that may ask, before the core connects. Without the network Mail still shows what it
                // has stored, and the status bar says where to allow it.
                if !meoos::ask_permission(2) {
                    mail::NETWORK_DENIED.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let look = |dark: bool| theme::Look {
                    dark,
                    accent: meoos::setting("ui.accent", 0).clamp(0, 6) as usize,
                    active: true,
                };
                theme::set_current(look(meoos::setting("ui.dark", 0) != 0));
                meoos::on_theme(move |dark, _rgb| {
                    let l = look(dark);
                    theme::changed(theme::Change::System { dark: l.dark, accent: l.accent });
                });
                meoos::on_focus(|window, active| theme::changed(theme::Change::Focus(window, active)));
            }
            let data = core_bridge::data_dir();
            std::fs::create_dir_all(&data)?;
            let started = core_bridge::start(data)?;
            let win = ui::MailWindow::new()?;
            theme::follow(&win);
            let mail = mail::Mail::new(win.clone_strong(), started.bridge.clone());
            mail.refresh();
            // The core starts the accounts' workers (sync, sending, fetching attachments) when the window says it is
            // ready, else only after a minute.
            started.bridge.run(|core| async move { core.notify_ui_ready() }, |_| {});
            win.run()?;
            drop(mail);
            Ok(())
        }
        _ => usage(),
    }
}
