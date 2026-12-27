# Mail

Mail (app id `meo-mail`) is the email app of MeoOS. It reads and sends mail over IMAP, POP3, SMTP and JMAP, and
hands invitations and people to the Calendar and Contacts apps of MeoOS.

Mail is built on the mail core of [Flectar Mail](https://github.com/flectar/mail) (`upstream/`, changed only by the
patches in `patches/`, which `patches/README.md` describes). It is not Flectar Mail, and it is not made or supported
by Flectar. The user interface, the MeoOS platform layer and the links to other apps are Mail's own.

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
