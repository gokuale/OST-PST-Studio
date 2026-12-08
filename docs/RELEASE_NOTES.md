# OST/PST Studio 0.1.6

A structural audit, to find out why Outlook still asks for SCANPST on some large
converted or repaired files, and two changes that make written files match what Outlook
itself writes.

## New

- **Structure audit.** Everything Outlook checks before it trusts a PST, recomputed from
  the file's own indexes and compared with what is on disk: the allocation maps against
  every block and index page, where the map pages are, the header's counters and
  checksums, overlapping structures, and the trailer and checksum of every block. Until
  now the "Allocation maps" check only read a flag in the header, which is why a file
  could pass validation and still be refused by Outlook.
  - After **Convert** and **Repair**, the audit runs on the output and appears as the
    "Structure audit" check in the report. An error there now fails the job instead of
    reporting it as validated.
  - **Verify** runs it on any Unicode PST, including one Outlook wrote, which is how this
    project checks its own assumptions about files over 2 GB.
  - On the command line: `ostpst audit <file> [--json] [--report audit.json]`.

  The audit report contains offsets, ids and counts only, never mail content, so it can
  be shared to diagnose a problem.

## Changed

- **Written PSTs are closer to what Outlook writes.** Comparing the audit of a PST
  Outlook wrote with this program's output showed two differences, both now gone: the
  page map (PMap) marked pages the other way round from Outlook, and the file did not end
  on the 248 KB boundary Outlook's files end on. Neither has been confirmed in Outlook on
  a large file yet. Convert or repair again to get them.
- `serde_json` 1.0.157 (RUSTSEC-2026-0649, -0650, -0659).

## Changes in 0.1.5

Runs on PCs without the WebView2 runtime, offline. Everything from 0.1.4 is included
(below).

### New

- **Packages that bring WebView2 with them.** OST/PST Studio draws its window with the
  Microsoft Edge WebView2 Runtime, which almost every Windows 10 and 11 PC has. For the
  PCs that do not, two more downloads carry Microsoft's official offline installer
  (signed by Microsoft, about 300 MB):
  - **portable ZIP with WebView2**: extract and run `OST-PST-Studio.exe`. If the runtime
    is missing, the program says so at start-up and offers to install it from the
    installer in the same folder, without internet. Answering no starts the program as
    before.
  - **offline setup with WebView2**: installs the runtime during setup when it is
    missing, without downloading anything.

  The small setup, MSI and portable executable are unchanged; the setup still downloads
  the runtime from Microsoft only on a PC that lacks it.

## Changes in 0.1.4

A fix for converted and repaired OST files that Outlook would not open without a password,
and the interface in Italian.

### New

- **Italian.** The whole interface is available in Italian. It follows the Windows display
  language by default; choose English or Italian under Settings, General, Language.
  Engine messages inside reports (problems found, notes, validation details) stay in
  English.

### Fixed

- **Outlook asked for a password that does not exist.** An OST's message store carries a
  password field set to -1, which in a PST is read as the checksum of a password. Two
  routes copied that value into the new PST:
  - a damaged OST whose folder structure could not be fully worked out, where the store
    was copied as it was instead of being rebuilt;
  - an OST from Outlook 2003 to 2010 (the older, 512-byte-page format), which was copied
    block for block with only the file header changed.

  Both now clear the password field and the other OST-only properties of the store.
  Every OST, old or new, is converted the same way, so an older OST also gets its folder
  links re-pointed at the new file. If even the store itself cannot be read, the report
  now says plainly that Outlook will ask for a password.

**A PST made from an OST by an earlier version and asking for a password is not fixed by
updating.** Convert the original OST again with 0.1.4.

### Security

- Updated the libraries behind the update check to versions with published fixes:
  `rustls-webpki` 0.103.17, `webpki-root-certs` 1.0.12, `url` 2.5.9, `cookie` 0.18.3
  (RUSTSEC-2026-0382, -0383, -0592, -0594).
- Updated DOMPurify, which cleans HTML message bodies before they are shown, to 3.5.1
  (GHSA-qm7q-q8h9-jg8q, GHSA-hrxw-jjj6-2g2j).

Mailbox reading, export and PST repair are otherwise unchanged from 0.1.3.

## Code signing policy

The installers, the desktop executable and the command-line tool are signed with
Microsoft Azure Artifact Signing (Public Trust, Authenticode, SHA-256, timestamped). The
publisher shown by Windows is Jacob Adlon, the project's maintainer; Wildbond
Interactive is the project's name, not the certificate holder. In-app updates carry an
additional signature that the application checks before installing.

A valid signature does not by itself prevent Microsoft SmartScreen warnings while a
publisher is still building reputation.

To check a download: in PowerShell, `Get-AuthenticodeSignature <file>` must report
`Valid`, and `Get-FileHash <file> -Algorithm SHA256` must match the list below. Full
policy: [Code signing policy](https://github.com/wildbondinteractive/OST-PST-Studio/blob/main/docs/CODE_SIGNING_POLICY.md).

## Known limits

- A 1.57 GB real OST converts to a file that validates fully, but that output has not
  yet been opened in Outlook; `scripts/outlook-check.ps1` is the manual check.
- Exporting a selection to a new PST, PST splitting and PDF export are not in this
  release.

## Requirements

Windows 10 or 11, 64-bit. The WebView2 runtime (included in current Windows; the
setup fetches it if missing, and the portable ZIP and offline setup with WebView2 install
it without internet). The command-line tool has no dependencies.
