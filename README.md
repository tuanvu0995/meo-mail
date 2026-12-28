# Mail

Mail (app id `meo-mail`) is the email app of MeoOS. It reads and sends mail over IMAP, POP3, SMTP and JMAP, and
hands invitations and people to the Calendar and Contacts apps of MeoOS.

Mail is built on the mail core of [Flectar Mail](https://github.com/flectar/mail) (`upstream/`, changed only by the
patches in `patches/`, which `patches/README.md` describes). It is not Flectar Mail, and it is not made or supported
by Flectar. The user interface, the MeoOS platform layer and the links to other apps are Mail's own.

| Light | Dark |
|---|---|
| ![The inbox with an open message](docs/screenshots/light-main.png) | ![The inbox in the dark theme](docs/screenshots/dark-main.png) |
| ![Forwarding a message with two attachments](docs/screenshots/light-compose.png) | ![The same in the dark theme](docs/screenshots/dark-compose.png) |

More: the Accounts window ([light](docs/screenshots/light-accounts.png), [dark](docs/screenshots/dark-accounts.png)) and
adding an account ([light](docs/screenshots/light-first-start.png), [dark](docs/screenshots/dark-first-start.png)).
The pictures show the app in MeoOS under QEMU, with test accounts on a local server.

Mail is new software. Use it at your own risk, and keep another copy of mail that matters: it comes with no
warranty (see sections 15 and 16 of the [licence](LICENSE)).

## What works

- Accounts over IMAP, POP3 and JMAP with a password, sending over SMTP; the server settings are found from the
  address where the provider publishes them. Accounts window: name, signature, how often to check, a new password,
  Remove account.
- Inbox, folders, reading (an HTML letter is shown as its plain text for now), search, marking, archiving, junk
  and trash.
- Compose, reply, reply all and forward, with Cc, Bcc, attachments and drafts; a letter that cannot be sent yet
  stays queued and is sent when the server answers again.
- Opening attachments with the app MeoOS has for them, and saving them to Downloads.
- Invitations handed to Calendar on MeoOS.

Not yet: sign-in with a provider's web login (OAuth), notifications, "Add sender to Contacts" (waits for the
MeoOS contacts hand-off), and other languages than English. Mail runs on Linux as a desktop program for
development; MeoOS is where it is used.

- How Mail is put together: [docs/architecture.md](docs/architecture.md)
- Building, testing and updating the upstream core: [docs/building.md](docs/building.md)
- Licences: [Licensing](#licensing)

## Licensing

Mail's own code (`app/`, `scripts/`, `patches/`, `docs/`) is Copyright 2026 Pixalab Team. Mail is licensed under the
GNU Affero General Public License, version 3 only (`AGPL-3.0-only`, [LICENSE](LICENSE)).

- `upstream/` is Flectar Mail's code, with its own [LICENSE](upstream/LICENSE),
  [LICENSING.md](upstream/LICENSING.md), [THIRD_PARTY_NOTICES.md](upstream/THIRD_PARTY_NOTICES.md) and
  [TRADEMARKS.md](upstream/TRADEMARKS.md). Mail does not use Flectar's names, logos or app registrations.
- `meoos/` is code of MeoOS (`AGPL-3.0-or-later`), copied by `scripts/update-meoos.sh`.
- Third-party parts that Mail adds itself are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
