# How Mail is put together

Mail is one program, `meo-mail`. It has three layers: the upstream mail core, Mail's own app, and a small
platform layer for each place Mail runs.

```
 +--------------------------------------------------------------------------------------+
 |  meo-mail (app/)                                                                     |
 |                                                                                      |
 |   ui/*.slint            the screens of the design (inbox, reader, compose, accounts)  |
 |        ^  properties, models, callbacks                                              |
 |        |                                                                             |
 |   src/ui_state.rs       turns core data into rows and fields; user actions into calls |
 |        ^  CoreEvent (sync done, new mail, send result)   |  calls (list, send, ...)   |
 |        |                                                 v                            |
 |   src/core_bridge.rs    a Tokio runtime on its own threads that owns the Core         |
 |        |                                                                             |
 |   src/secrets.rs        account passwords: SealedFileCredentialStore                  |
 |   src/contacts.rs       address suggestions and "Add sender to Contacts" (meoos/vcard)|
 |   src/handoff.rs        hands an invitation or a person to Calendar / Contacts        |
 |   src/theme.rs          MeoOS theme tokens (meoos/theme_tokens.rs) -> Slint globals   |
 +----------------------+-------------------------------+-------------------------------+
 |  platform/meoos.rs   |  platform/host (winit)        |  platform/shot.rs             |
 |  MeoOS window calls, |  Linux/macOS window, for      |  draws a screen to a PNG      |
 |  Slint software      |  development only             |  (tests, design check)        |
 |  renderer, menus,    |                               |                               |
 |  clipboard, theme    |                               |                               |
 +----------------------+-------------------------------+-------------------------------+
 |  upstream/crates/flectar-mail-core   accounts, IMAP/POP3/SMTP/JMAP, sync, SQLite       |
 |                                      store, search, MIME, sending queue, invitations  |
 +--------------------------------------------------------------------------------------+
```

## The core (`upstream/`)

`flectar-mail-core` is Flectar Mail's engine, taken by `scripts/update-upstream.sh` (the version is in
`upstream/VERSION`) and changed by the patches in `patches/` (MeoOS names instead of Flectar's, and a fix for
senders without a name; each file they touch is listed in `patches/README.md`). Mail starts it with `Core::start_mail_ui_with_platform(paths, credentials, oauth)`, which
leaves out the local AI models. Everything the core stores lives in Mail's data folder (`$C3_APPDATA` on MeoOS).

If the core ever needs a change, it goes in `patches/` with the reason, and `update-upstream.sh` applies it.
So far no change is needed.

## Threads

- The UI thread runs Slint's event loop and owns every Slint object.
- The core runs on a Tokio runtime with its own threads. The UI never waits for it: a call goes over a channel,
  and its answer comes back through `slint::invoke_from_event_loop`.
- Core events (`CoreEvent`) are forwarded the same way and update the models.

## Passwords

There is no system keychain for apps on MeoOS yet. Mail uses the core's `SealedFileCredentialStore`: the
passwords are sealed with AES-256-GCM in one file, under a key derived from a random 32-byte master secret in
`secrets.key` in Mail's data folder (mode 0600). This protects them only as well as the sandbox protects Mail's
folder: anyone who can read that folder can read the passwords. `src/secrets.rs` is the only place that knows
this, so a system keychain can replace it later.

## Platform layers

- **MeoOS** (`platform/meoos.rs`): Mail is a static musl Linux program, like Lara. It makes MeoOS's window system
  calls directly, draws with Slint's software renderer into the window's surface, gives its menus to the top bar,
  and follows the theme (`ui.dark`, `ui.accent`, window event `EV_THEME`). Fonts are bundled (JetBrains Mono).
  Permissions are in the ELF note `.note.c3os`: network, clipboard, notifications, downloads, contacts.
- **Host** (Linux, macOS): Slint's own window backend, for working on Mail without MeoOS.
- **Pictures**: the same screens drawn into an image, for tests and the design check.

## What MeoOS does not give installed apps yet

Mail does not pretend to have these: storing passwords in KeyApp, a file chooser (attachments are saved to
Downloads), opening a link or file in another app, running in the background (mail is checked only while Mail is
open), a rich clipboard (text only).
