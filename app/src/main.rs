//! Mail, the email app of MeoOS (docs/architecture.md). The screens come next; this checks that the core links.

fn main() {
    let _ = flectar_mail_core::Core::start_mail_ui_with_platform;
}
