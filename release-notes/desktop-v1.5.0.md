<img src="https://raw.githubusercontent.com/neodeskapp/website/4294ceb9d1486234cd825559cd8efc92121ea433/public/img/releases/desktop-v1.5.0/card.png" width="800" alt="NeoDesk desktop client v1.5.0, release of 29 November 2026, the first stable release: 6 commits, 29 files changed, 773 lines added, 110 lines removed and 1 fix since v1.5.0-rc.10">

This is the first stable release of the NeoDesk client, the remote desktop app for the computers your own NeoDesk server manages. It joins your server with an invite from the console and never falls back to a public server. The person at the computer can chat with your support team, and the receiver app adds tickets for the computers you support. Since rc.10, an installed NeoDesk lets the console's support link page offer to open in NeoDesk. It goes with the NeoDesk server [3.6.0](https://github.com/neodeskapp/neodesk/releases/tag/v3.6.0).

## Installing

- **Windows:** an invite from Add computers in the console downloads NeoDesk, installs it and joins the computer. Without an invite, the exe runs without installing and can install itself, and the MSI installs quietly from a management tool.
- **Linux:** the deb is for Debian and Ubuntu, the rpm for Fedora and RHEL, the `-suse` rpm for openSUSE, and the portable archive runs without installing. 1.5.0 is the first release in the `stable` suite of the package repository at pkg.neode.sk, which keeps NeoDesk up to date with the system's updates. The commands are in [Install from the package repository](https://docs.neode.sk/getting-started/connect-a-client/#install-from-the-package-repository).
- **macOS:** the dmg installs the app, and the portable zip runs from any folder.

## Updating from a release candidate

- Install 1.5.0 over rc.10 with the exe, the MSI or the Linux package. The computer keeps its ID, key and server.
- The Linux packages carry the version `1.5.0`, which comes after every `1.5.0~rc` package, so 1.5.0 installs as a normal update. A system on the `testing` suite gets it there too and can move to `stable`.
- Coming from an older candidate, read the updating notes of the candidates after yours: [rc.10](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.10), [rc.8](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.8), [rc.7](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.7) and [rc.6](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.6). rc.5 and rc.9 had no notes, and [rc.4](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.4) was the first candidate.

## What's new since rc.10

### Open in NeoDesk from a support link

Every installed NeoDesk now puts a small font, NeoDesk Marker, on the computer. The console's page for a support link looks for it and then shows Open in NeoDesk Quick Support first.

- On Windows the exe install, its updates and the MSI add the font, and uninstalling removes it. An install from the offer after quick support adds it too.
- On Linux the deb and rpm packages add it. The portable archive doesn't.
- On macOS the app adds it to the person's own fonts when it runs from Applications. Moving the app to the Trash leaves the font behind.
- Quick support never installs anything, so it doesn't add the font.

### NeoDesk Support Agent support-v0.0.12

The Support Agent comes out next to this release, built from the same commit, as [support-v0.0.12](https://github.com/neodeskapp/neodesk-client/releases/tag/support-v0.0.12).

- Its window keeps the size of its home. Before, it shrank to the title bar a few seconds after start.
- Its files carry the version in their names, such as `NeoDesk-Support-0.0.12-x64.msi`. The console imports them under Add computers › Support agents as before.

## Known issues

- On Linux and macOS, the computer's key, the stored permanent password and the two-factor secret are still in the signed-in person's own config file, where that person's programs can read them. On Windows they stay in NeoDesk's service.
- The installed receiver app came in rc.10. Its parts were tested on their own and the builds passed, but it hasn't been tried as an installed app on a Windows computer.
- A receiver and a full NeoDesk Client on one computer share the names of their service pipes. Install only one of them on a computer.
- The installed receiver and the offer after quick support are Windows only.
- A picture of the screen in the receiver shows the main screen only.
- The MSI is in English only.
- Texts that came in the last candidates are in English in every language but English and German.
- The known issues of [rc.8](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.5.0-rc.8#known-issues) that aren't named here were not checked again for this release.

## Which server

This client goes with the NeoDesk server [3.6.0](https://github.com/neodeskapp/neodesk/releases/tag/v3.6.0), which has everything it needs: the chat, saved sign-in, the receiver app with its tickets and silent install, the offer after quick support and the Open in NeoDesk button.

- With the server 3.6.0-rc.6 the client works as rc.9 did, and the receiver has no tickets and no offer.
- The chat needs the server 3.6.0-rc.6 or later, and saved sign-in 3.6.0-rc.5 or later.
