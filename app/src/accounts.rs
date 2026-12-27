//! "Add account": finds the servers of an address (autoconfig), checks the password, then adds the account.
//! When no settings are found, or the user opens them, the dialog shows the server fields.

use crate::core_bridge::Bridge;
use crate::ui::AddAccountWin;
use flectar_mail_core::accounts::autoconfig;
use flectar_mail_core::models::{
    AddPasswordAccountArgs, ConnectionSecurity, MailConnectionSettings, MailProtocol,
};
use slint::ComponentHandle;
use std::net::IpAddr;

/// What the server fields of the dialog say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Servers {
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub user: String,
}

/// The security a port is known for. Plain connections are taken only for a server on this machine or the
/// local network (test servers); anywhere else an unknown port uses STARTTLS.
pub fn security(host: &str, port: u16) -> ConnectionSecurity {
    match port {
        993 | 995 | 465 => ConnectionSecurity::Tls,
        143 | 110 | 587 | 25 => ConnectionSecurity::Starttls,
        _ if is_local(host) => ConnectionSecurity::None,
        _ => ConnectionSecurity::Starttls,
    }
}

fn is_local(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => false,
    }
}

/// A first guess for an address whose domain publishes no settings.
pub fn guess(email: &str) -> Servers {
    let domain = email.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
    Servers {
        imap_host: format!("imap.{domain}"),
        imap_port: 993,
        smtp_host: format!("smtp.{domain}"),
        smtp_port: 465,
        user: email.to_string(),
    }
}

pub fn args(email: &str, password: &str, s: &Servers) -> AddPasswordAccountArgs {
    AddPasswordAccountArgs {
        email: email.trim().to_string(),
        display_name: None,
        username: if s.user.trim().is_empty() { email.trim().to_string() } else { s.user.trim().to_string() },
        password: password.to_string(),
        mail_protocol: MailProtocol::Imap,
        jmap_url: String::new(),
        ews_url: String::new(),
        incoming_host: s.imap_host.trim().to_string(),
        incoming_port: s.imap_port,
        smtp_host: s.smtp_host.trim().to_string(),
        smtp_port: s.smtp_port,
        smtp_password: None,
        connection: MailConnectionSettings::new(
            security(&s.imap_host, s.imap_port),
            security(&s.smtp_host, s.smtp_port),
        ),
    }
}

/// Short words for the dialog from the core's error text.
pub fn short_error(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    if e.contains("auth") || e.contains("password") || e.contains("credential") || e.contains("login") {
        "Wrong password".into()
    } else if e.contains("certificate") {
        "Untrusted certificate".into()
    } else if e.contains("timed out") || e.contains("timeout") {
        "No answer from the server".into()
    } else {
        "Cannot reach the server".into()
    }
}

fn read(win: &AddAccountWin) -> Servers {
    Servers {
        imap_host: win.get_imap_host().to_string(),
        imap_port: win.get_imap_port().trim().parse().unwrap_or(0),
        smtp_host: win.get_smtp_host().to_string(),
        smtp_port: win.get_smtp_port().trim().parse().unwrap_or(0),
        user: win.get_user().to_string(),
    }
}

fn show(win: &AddAccountWin, s: &Servers) {
    win.set_imap_host(s.imap_host.as_str().into());
    win.set_imap_port(s.imap_port.to_string().into());
    win.set_smtp_host(s.smtp_host.as_str().into());
    win.set_smtp_port(s.smtp_port.to_string().into());
    win.set_user(s.user.as_str().into());
    win.set_servers(true);
}

/// Opens the dialog. `added` runs on the UI thread after an account was added.
pub fn open(bridge: &Bridge, added: impl Fn() + 'static) -> anyhow::Result<AddAccountWin> {
    let win = AddAccountWin::new()?;
    crate::theme::follow(&win);
    let weak = win.as_weak();
    win.on_cancel(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let weak = win.as_weak();
    let bridge = bridge.clone();
    let added = std::rc::Rc::new(added);
    win.on_add(move || {
        let Some(w) = weak.upgrade() else { return };
        let email = w.get_email().trim().to_string();
        let password = w.get_password().to_string();
        if !email.contains('@') {
            w.set_error("Not an email address".into());
            return;
        }
        w.set_error("".into());
        w.set_busy(true);
        let manual = w.get_servers().then(|| read(&w));
        let weak = w.as_weak();
        let added = added.clone();
        bridge.run(
            move |core| async move {
                let servers = match manual {
                    Some(s) => Some(s),
                    None => autoconfig::discover(&email).await.and_then(|d| {
                        let (imap, smtp) = (d.imap?, d.smtp?);
                        Some(Servers {
                            imap_host: imap.host,
                            imap_port: imap.port,
                            smtp_host: smtp.host,
                            smtp_port: smtp.port,
                            user: imap.username.unwrap_or_else(|| email.clone()),
                        })
                    }),
                };
                let Some(servers) = servers else {
                    return Err((guess(&email), String::new()));
                };
                let a = args(&email, &password, &servers);
                let test = core.test_connection(&a).await;
                if !test.ok {
                    return Err((servers, short_error(&test.error.unwrap_or_default())));
                }
                core.add_account_password(a).await.map_err(|e| (servers, short_error(&e.to_string())))?;
                Ok(())
            },
            move |r: Result<(), (Servers, String)>| {
                let Some(w) = weak.upgrade() else { return };
                w.set_busy(false);
                match r {
                    Ok(()) => {
                        let _ = w.hide();
                        added();
                    }
                    Err((servers, error)) => {
                        // No settings found: show the guess and let the user check it.
                        if error.is_empty() || w.get_servers() {
                            show(&w, &servers);
                        }
                        w.set_error(error.into());
                    }
                }
            },
        );
    });
    #[cfg(feature = "meoos")]
    crate::platform::meoos::fit_to_layout(win.window());
    win.show()?;
    Ok(win)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_choose_security() {
        assert_eq!(security("imap.example.com", 993), ConnectionSecurity::Tls);
        assert_eq!(security("smtp.example.com", 587), ConnectionSecurity::Starttls);
        assert_eq!(security("mail.example.com", 3143), ConnectionSecurity::Starttls);
        assert_eq!(security("127.0.0.1", 3143), ConnectionSecurity::None);
        assert_eq!(security("10.0.0.2", 3025), ConnectionSecurity::None);
    }

    #[test]
    fn guess_uses_the_domain() {
        let g = guess("sen@example.com");
        assert_eq!(g.imap_host, "imap.example.com");
        assert_eq!(g.smtp_port, 465);
        assert_eq!(g.user, "sen@example.com");
    }

    #[test]
    fn errors_are_short() {
        assert_eq!(short_error("IMAP: AUTHENTICATIONFAILED Invalid credentials"), "Wrong password");
        assert_eq!(short_error("connection refused"), "Cannot reach the server");
    }
}
