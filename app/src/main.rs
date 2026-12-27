//! Mail, the email app of MeoOS (docs/architecture.md).

mod accounts;
mod compose;
mod contacts;
mod core_bridge;
mod fixtures;
mod mail;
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
    eprintln!("usage: meo-mail [--shot <inbox|invite|compose|accounts|add|wrong|servers|empty> <light|dark> <out.png>]");
    std::process::exit(2);
}

/// `--shot`: draws one design board's window with the sample mail into a PNG.
fn shot(board: &str, look: &str, out: PathBuf) -> anyhow::Result<()> {
    let look = theme::Look { dark: look == "dark", ..Default::default() };
    shot::window();
    let (rgba, w, h) = match board {
        "inbox" | "invite" => {
            let win = ui::MailWindow::new()?;
            theme::apply(&win, look);
            fixtures::fill_main(&win, board);
            (shot::render(&win, 1150, 638), 1150, 638)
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
        "add" | "wrong" | "servers" => {
            let win = ui::AddAccountWin::new()?;
            theme::apply(&win, look);
            win.set_email("sen@example.com".into());
            win.set_password("************".into());
            let h = match board {
                "wrong" => {
                    win.set_error("Wrong password".into());
                    119
                }
                "servers" => {
                    win.set_servers(true);
                    win.set_imap_host("imap.example.com".into());
                    win.set_imap_port("993".into());
                    win.set_smtp_host("smtp.example.com".into());
                    win.set_smtp_port("465".into());
                    win.set_user("sen@example.com".into());
                    247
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

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, board, look, out] if flag == "--shot" => shot(board, look, PathBuf::from(out)),
        [] => {
            let data = core_bridge::data_dir();
            std::fs::create_dir_all(&data)?;
            let started = core_bridge::start(data)?;
            let win = ui::MailWindow::new()?;
            theme::apply(&win, theme::current());
            let mail = mail::Mail::new(win.clone_strong(), started.bridge.clone());
            mail.refresh();
            win.run()?;
            drop(mail);
            Ok(())
        }
        _ => usage(),
    }
}
