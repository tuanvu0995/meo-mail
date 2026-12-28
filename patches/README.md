# Mail's changes to the core

`scripts/update-upstream.sh` applies these to `upstream/` in name order (`git apply --directory=upstream`).

## 0001-meoos-names.patch

Flectar's TRADEMARKS.md lets a modified distribution keep the code but not Flectar's names. Mail is modified, so
the core must not send or show "Flectar Mail". The patch changes, in code and in the tests that check them:

- the IMAP ID (`name` "MeoOS Mail", `vendor` "MeoOS") and every HTTP user agent (`MeoOS-Mail/<version>`,
  `meoos-mail-carddav/0.1` and the like);
- the SMTP EHLO name (`meoos.local`), which servers write into Received headers;
- the iCalendar PRODID (`-//MeoOS//Mail Calendar//EN`) and new event UIDs (`…@meoos-mail`);
- the header that finds a sent copy (`X-MeoOS-Submission-ID`), MIME boundaries, the Sieve script name and its
  first line, and the prefix of the Outlook rules the core makes (`MeoOS Mail: `);
- texts shown to the user that said "Flectar Mail" (now "Mail");
- Flectar's AD FS client id for Exchange Server, replaced by Mail's own id
  (`610d0683-c1b4-48d0-b77b-00b8943ac83c`, which an organization registers the same way);
- the default Flectar Mail Sync server, replaced by `https://mail-sync.invalid`, so that nothing ever reaches
  Flectar's service (Mail does not offer that sync).

Left as they are, because they are neither sent nor shown: names of files, databases and environment variables,
keyring service names, key labels, HTML class names, the keywords of automatic labels (a feature Mail does not
offer) and test fixtures. The build sets none of the `FLECTAR_*` OAuth variables, so no Flectar client id is
bundled.

To refresh it after editing `upstream/`: `git diff --relative=upstream -- upstream > patches/0001-meoos-names.patch`,
then take the 0002 hunks out of it again (both change `src/mime/mod.rs`).

## 0002-sender-without-name.patch

The core wrote the From header of a sent message (and of a read receipt) as `"" <meo@example.com>` when the account
has no name, which Mail's Add account dialog does not ask for. The patch leaves the name out when it is empty:
`From: meo@example.com`.

## 0003-unsent-sends.patch

The core keeps a letter that could not be sent (refused password, refused recipient, too many failed tries) as a
draft with a failed send in its queue, and tells the app only once, by an event. Mail must say so and open the letter
again, also after a restart, so it needs to ask which sends did not go out. The patch adds
`Core::unsent_sends()` (and `db::repo::actions::unsent_sends`): the sends that failed, whose outcome is unknown, or
that still wait (with the error of the last try, if any), each with its draft. The app also asks it when the core
says an action waits again, to learn whether that action is a send. It changes nothing else.

## 0004-account-removal-and-password.patch

Mail's Accounts window must say before Remove account what is lost on this computer only, and the "Wrong password"
dialog must store a new password and wake the account. The patch adds `Core::removal_losses()` (and
`db::repo::actions::removal_losses`): the account's sends that did not go out and its drafts the server has no copy
of; and `Core::set_account_password()`: stores the password, lets the credential store ask again, makes the sends
that waited after the refusal due now (`db::repo::actions::retry_after_new_password`) and syncs the account. It
changes nothing else.

## 0005-attachment-decoded-size.patch

The core stored an IMAP attachment's size as the encoded octet count from BODYSTRUCTURE, so a Base64 file showed
about a third larger in the reader than in Compose (35.2K against 25.7K). The patch adds
`PlannedAttachment::decoded_size()`, an estimate of the decoded size (Base64 in lines of 76 characters with CRLF:
octets × 76 / 78 × 3 / 4; other encodings as they are), and stores that in `attachments.size`. `PlannedAttachment.size`
stays the encoded count, which `MimePlan::encoded_size` and fetching use. The text sections and the calendar check are
unchanged. Mail already synced keeps the old number until its message is planned again.
