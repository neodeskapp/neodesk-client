The second release candidate of NeoDesk Desktop 1.6.0 goes with the NeoDesk server 4.0.0-rc.1. It speaks the server's new chat and device protocol, follows the organization's feature switches, allowed IP ranges and USB and drive rules, records sessions for the server's recording rules, and connects with device passwords set in the console. Chat with this candidate needs the NeoDesk server 4.0.0-rc.1 or later.

## Updating from 1.6.0-rc.1

- Update the server to 4.0.0-rc.1 with the apps. This candidate's chat asks for protocol version 3, which older servers don't have, and the 4.0 server refuses the chat of 1.6.0-rc.1 and 1.5.0. Remote sessions work across versions as before.
- **Install updates automatically** is now on unless it was turned off. Updates install only in the first minutes after a start or a sign-in at the computer, never while a session is open. A server policy that sets it still wins.
- Coming from 1.5.0, read the [1.6.0-rc.1 notes](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.1) first: the first update on macOS is by hand.

## What's new since 1.6.0-rc.1

### Rules from the server

- An enrolled computer whose console is on HTTPS follows the **Features** and **Allowed IP ranges** of its organization's policy. A feature turned off there (file transfer, copy and paste, sound, session recording, and printing to the operator's printer, which has a switch of its own) is off in every session, whatever the computer's own settings and the operator's account say, and the person at the computer can't switch it back on in the session window. On and not set leave a feature to the computer's own setting. With allowed IP ranges, a session from any other address is refused with "Your ip is blocked by the peer". The computer reads its policy every five minutes, and the rules still count after a restart before it reads it again.
- The installed app blocks USB storage and optical drives on Windows, Linux and macOS when the server's USB and drive rules say so, and puts the system's settings back when the rule goes or the app is removed. It reports per kind whether it follows the rules, and the console counts the reports. Rules a system can't follow yet, such as "Only listed devices" on Windows, are reported as not supported.
- When the server stops setting the update policy, the computer's own update settings apply again.

### Sessions

- Sessions are recorded to the server when its recording rules ask for it, and the session window shows that a session is recorded.
- A signed-in desktop app connects with the device password set in the console, without showing it.
- Idle stretches of controlled sessions are reported, so the server can leave them out of the bill.
- The session window shows the hoster's name and logo and the Powered by NeoDesk badge, and the title bars, support screens and tray show the hoster's square icon.
- When the person at the other computer stopped accepting connections, the app says it is paused instead of offline. While this computer is paused, it tells the server, so the console shows it as paused.
- The session bar says what the helper does instead of always "viewing and controlling", and its sentence stays steady while the helper uses the mouse.

### Approval and joining

- After an administrator approves a waiting computer, Home and the tray say Ready and the computer comes online within seconds. Before, they could keep saying "Waiting for an administrator to approve this computer" for up to two minutes. The NeoDesk server 4.0.0-rc.1 also tells the computer the moment it is approved.
- **Set up by hand** imports and exports a server configuration.
- A join link that moves an installed computer to another server asks for Unlock first, and the computer signs out of the old server's account.
- A failed join keeps the code and the server and says once what to do.

### Formats and texts

- Dates, times, numbers, sizes, rates and durations follow the system's region and its 24-hour setting. Sizes are decimal ("48 kB", "3,4 MB"), and the app's size limits match the server's.
- The app names its buttons as the console does, and the refusal of a session that asks each time is translated.
- The Language select shows the system language instead of Default.

### Fixes

- macOS installs updates by itself again, also for release candidates.
- The app reads Desktop's release list from a file on the latest release, finds releases that newer ones pushed off the first page, fetches updates from GitHub only with a trusted certificate, waits longer after each failed check, and removes leftover installers from the temp folder.
- The Linux service restarts after a crash and stops only NeoDesk's own processes. The service unit stays in /usr/lib/systemd/system in every package.
- Language, theme and other window settings are kept after the next start on Linux and macOS.
- Home says when the server signed the app out, with Sign in.
- An ID typed quickly or pasted with a tab, line break or direction mark connects.
- Clearer messages when the server or the other computer can't be reached, when an invite is refused, and when the other side ends the session.
- The settings commands end with exit code 1 when they change nothing, and `--import-config` needs administrator rights like the others.
- On GNOME without the AppIndicator extension the app says that the tray icon is missing.
- On Linux the signed-in person's own config file no longer holds the computer's key pair or the stored permanent password. The root service keeps them, an update takes the old copies out, and the computer keeps its ID and key.
- `neodesk --assign --token <token>` sets `--strategy_name` and `--note` through the server's assign route, with an administrator's access token. The options a NeoDesk server has no assignment for (`--user_name`, `--address_book_*`, `--device_group_name`, `--device_username`, `--device_name`) are refused with a message.
- Session notes are gone: the Note entry in the session toolbar, the note at the end of a session and its setting. A NeoDesk server has no place for notes, so none was ever saved.
- Switch sides no longer posts a grant the server has no route for. Switching sides works as before.
- The quality monitor is as wide as its longest label, so labels such as "Geschwindigkeit" show in full in every language.
- A helper's picture may be up to 48,000 bytes, the same limit the server uses.

## Known issues

- The builds for macOS are not notarised, so macOS warns at the first start and asks for the privacy permissions again after each update.
- On macOS it is not checked yet that the signed-in person's own config file no longer holds the computer's key pair and stored permanent password, as on Linux. The two-factor secret was not part of the check on either system.
- NeoDesk Desktop and an installed NeoDesk Companion share the computer's ID and the names of their service pipes. Install only one of them on a computer.
