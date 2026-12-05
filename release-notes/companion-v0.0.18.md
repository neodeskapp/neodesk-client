NeoDesk Companion 0.0.18 goes with the NeoDesk server 4.0.0-rc.3. The Companion has an ID of its own next to NeoDesk Desktop, sessions seal each direction under its own key, the Companion on macOS follows the resource rules, and a person on Remote Desktop sees and hears about a session.

## Updating from 0.0.17

- Installed Companions take this version from the server they are paired with, once the server has imported it. Update the server to 4.0.0-rc.3 first.
- **Windows 10 or newer** (Windows Server 2016 or newer) is needed from this release on, and the MSI refuses older Windows. This release doesn't run on Windows 7 or 8: keep those computers on 0.0.17.
- **The Companion's ID:** a Companion installed alone keeps its ID. One that shares a computer with NeoDesk Desktop moves to an ID of its own. If the Companion was the app the server had under the computer's ID, its device keeps its name, folder, policies and token under the new ID, and Desktop shows as a new device. If Desktop had the ID, the Companion joins as a new device and may need its invite again.
- macOS and Linux: the Companion has its own launchd jobs (`sk.neode.neodesk-companion_service`, `_server`) and sockets (`/tmp/neodesk-companion-*`) instead of Desktop's. A Companion installed before moves to them by itself once the update is done; the log is `/var/log/neodesk-companion-move.log`.
- **Direct IP access to an installed Companion stops working**: it refuses unencrypted sessions, and direct IP sessions are never encrypted.
- An `https://` API address keeps its port: `https://host:21114` is called on 21114, where 0.0.17 dropped the port and went to 443. An address typed that way for a server behind a proxy on 443 needs to be `https://host`.
- A Companion your server built with its own name and that was installed from its zip with `--silent-install` becomes a managed Companion with this update, as with the MSI.
- Against a 3.6.0 or 3.7.0-rc.1 server this Companion shows its ticket files as 0 B and chat doesn't open. Remote sessions work. See [Apps and server versions](https://neode.sk/docs/operations/updating#apps-and-server-versions).

## What's new since companion-v0.0.17

### Next to NeoDesk Desktop

- The Companion and Desktop can be installed on one computer and join the server as two devices. Installing, updating or removing one leaves the other running.
- `neodesk://` links: on Windows, with Desktop installed, Desktop opens them and hands support invites, joins, **Get help** and **My tickets** on to the Companion; with only the Companion installed, the Companion opens them. On a Mac each app hands the other's links on, whichever one macOS starts.

### Session encryption

- Both changes to session encryption fix security problems of every earlier release: [GHSA-h8vq-m7m7-49gm](https://github.com/neodeskapp/neodesk/security/advisories/GHSA-h8vq-m7m7-49gm) (one key for both directions) and [GHSA-j72h-5fph-5rh2](https://github.com/neodeskapp/neodesk/security/advisories/GHSA-j72h-5fph-5rh2) (a session going on without encryption).
- Each direction of a remote session, and of the Companion's connection to the server, has its own encryption key when the other side supports it: NeoDesk Desktop or the Companion from this release on, the NeoDesk server 4.0.0-rc.3, or a RustDesk client that has it. Sessions with older apps and servers work as before, with the old scheme.
- When the server's **Oldest key exchange** is set to version 1, the Companion refuses sessions with apps that know only the old scheme and says why.

### Resource rules

- The installed Companion follows the monitor, disk and usage rules, as far as each system allows, and reports what it can't with the reason. On Windows it reads them over HTTP too; on macOS and Linux only from a server it reaches over HTTPS.
- macOS: removable and external disks read-only, hidden volumes (out of Finder), the highest screen resolution, the screen power schedule, allowed programs and disk health. Bandwidth per user isn't possible on macOS and is reported as not supported, as are CPU, memory and disk space limits.
- Windows and Linux: the monitor limits (on Wayland only the brightness), read-only removable disks, hidden partitions, disk health, CPU and memory per user, bandwidth per user on Linux, disk space per user and allowed programs.
- With **Log USB storage** or **Log disc drive use** on, the computer reports each USB drive plugged in and each disc put in. The server lists them under Activity.

### Remote Desktop on Windows

- When the person works over Remote Desktop and the computer's own screen shows the sign-in screen, a session shows the person's desktop right away, and the person gets the notification and the bar there and can allow, chat and stop. The sign-in screen is still there under **Windows sessions**.

### Builds with your server's name

- Companions your server builds with its own name open the Companion's home with Get help, Messages and My tickets when they run without installing, as the generic Companion does since 0.0.17.

### Restarts

- The Companion tells the server how long the computer has been running, so whoever restarted it from a session hears that it is back also after a restart of less than 30 seconds.

### macOS

- Notifications, such as new chat messages, show in the notification center. macOS asks once for permission.

### Fixes

- The session bar names the company of the server's current branding, also on a computer that was joined to another server before.

### Builds

- Built with Rust 1.100.1, with the current OpenSSL and time fixes, and without the unmaintained users library.

## Known issues

- On a Mac next to NeoDesk Desktop 1.6.0-rc.4, a Companion older than this one shares Desktop's launchd jobs until it updates.
