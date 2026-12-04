The fourth release candidate of NeoDesk Desktop 1.6.0. It goes with the NeoDesk server 4.0.0-rc.3. Sessions and the connection to the server seal each direction under its own key when the other side is new enough, the app tells you when a computer you restarted is back online, and a Mac updated from 1.5.0 keeps its unlock PIN.

## Updating from 1.6.0-rc.3

- Nothing to do. Update the server to 4.0.0-rc.3 first: the back-online notice by mail and its notice after a fast restart need it. The rest works with 4.0.0-rc.2 as well.
- Against a 3.6.0 or 3.7.0-rc.1 server this app shows no network traffic, its file lists show 0 B, downloads stop after 65 kB, connection mode changes are refused, script time limits are ignored and chat doesn't open. Remote sessions work. See [Apps and server versions](https://neode.sk/docs/operations/updating#apps-and-server-versions).

## What's new since 1.6.0-rc.3

### Session encryption

- Each direction of a remote session, and of the app's connection to the server, has its own encryption key when the other side supports it: NeoDesk Desktop or the Companion from this release on, the NeoDesk server 4.0.0-rc.3, or a RustDesk client that has it. Sessions with older apps and servers work as before, with the old scheme.

### Back online after a restart

- After **Restart remote device** in a session, the app says when that computer is back online: a notification on Windows, Linux and macOS, and a note in the main window. The watch keeps running after the session tab is closed and ends when the app quits.
- Signed in to the server, the restart dialog offers **Also send me an email**. When no mail can come, the app says why: no address on the account, the server sends no mail, the server is too old or can't be reached, or the computer is outside your account's scope.
- The app tells the server how long the computer has been running, so the notice also comes after a restart of less than 30 seconds. That needs the NeoDesk server 4.0.0-rc.3.

### macOS

- Notifications, such as the back-online notice and new chat messages, show in the notification center. macOS asks once for permission.
- A Mac updated from NeoDesk Client 1.5.0 keeps the unlock PIN of the settings: the background service takes it over from the person's settings.

## Known issues

- On macOS it is not checked yet that the signed-in person's own config file no longer holds the computer's key pair and stored permanent password, as on Linux. The two-factor secret was not part of the check on either system.
- NeoDesk Desktop and an installed NeoDesk Companion share the computer's ID and the names of their service pipes. Install only one of them on a computer.
