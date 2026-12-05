The fourth release candidate of NeoDesk Desktop 1.6.0. It goes with the NeoDesk server 4.0.0-rc.3. Sessions and the connection to the server seal each direction under its own key, Desktop and the Companion can share a computer with an ID each, the resource rules are followed on every system that allows it, and the app tells you when a computer you restarted is back online.

## Updating from 1.6.0-rc.3

- **Windows 10 or newer** (Windows Server 2016 or newer) is needed from this release on, and the MSI refuses older Windows. NeoDesk Desktop 1.5.0 stays the version for Windows 7 and 8.
- Update the server to 4.0.0-rc.3 first. The ID of a Companion next to Desktop, the drive logs, the back-online mail and the notice after a fast restart need it.
- **Direct IP access to an installed NeoDesk app stops working**: installed apps refuse unencrypted sessions now, and direct IP sessions are never encrypted. Against a program that runs without being installed, Desktop asks before a direct IP session goes on unencrypted, also for port forwarding.
- Desktop ends a session whose device fails its signature check, with the reason, instead of going on without encryption. A stock RustDesk device whose new key its server hasn't taken yet gets one refused attempt: it registers the key again, and the next attempt is encrypted.
- An `https://` API address keeps its port: `https://host:21114` is called on 21114, where 1.6.0-rc.3 dropped the port and went to 443. An address typed that way for a server behind a proxy on 443 needs to be `https://host`. The builtin option `allow-https-21114` no longer does anything.
- With the NeoDesk Companion on the same computer: the two apps are two devices with an ID each. If the Companion was the app the server had under the computer's ID, its device moves to its own ID with its name, folder and policies, and Desktop shows as a new device (waiting for approval under managed enrollment). Desktop opens `neodesk://` links and hands support invites, joins, **Get help** and **My tickets** on to the Companion.
- Against a 3.6.0 or 3.7.0-rc.1 server this app shows no network traffic, its file lists show 0 B, downloads stop after 65 kB, connection mode changes are refused, script time limits are ignored and chat doesn't open. Remote sessions work. See [Apps and server versions](https://neode.sk/docs/operations/updating#apps-and-server-versions).

## What's new since 1.6.0-rc.3

### Session encryption

- Both changes to session encryption fix security problems of every earlier release: [GHSA-h8vq-m7m7-49gm](https://github.com/neodeskapp/neodesk/security/advisories/GHSA-h8vq-m7m7-49gm) (one key for both directions) and [GHSA-j72h-5fph-5rh2](https://github.com/neodeskapp/neodesk/security/advisories/GHSA-j72h-5fph-5rh2) (a session going on without encryption).
- Each direction of a remote session, and of the app's connection to the server, has its own encryption key when the other side supports it: NeoDesk Desktop or the Companion from this release on, the NeoDesk server 4.0.0-rc.3, or a RustDesk client that has it. Sessions with older apps and servers work as before, with the old scheme.
- When the server's **Oldest key exchange** is set to version 1, Desktop refuses sessions with apps that know only the old scheme, as controller and as the controlled computer, and says why.

### Desktop and the Companion on one computer

- The Companion takes an ID of its own, so both apps can be installed on one computer and join the server as two devices.
- Each app has its own service pipes on Windows, and its own launchd jobs and sockets on macOS and Linux. Installing, updating or removing one leaves the other running.
- `neodesk://` links: on Windows the computer's entry starts Desktop when it is installed, and removing either app moves the links to the other instead of deleting them. On a Mac, where macOS may start either app, each app hands the other's links on.

### Resource rules

- Desktop follows the monitor, disk and usage rules, as far as each system allows, when it is installed and its server is reached over HTTPS. What a system can't do is reported as not supported, with the reason, and the console shows it.
- Monitors: the most screens on at once, the highest resolution, the highest brightness of built-in screens and the screen power schedule. Windows follows all of them, and so does Linux on X11; on Wayland only the brightness. macOS follows the resolution and the power schedule.
- Disks: removable disks read-only (on macOS external disks too), hidden partitions (drive letters on Windows, mount points on Linux, volumes under /Volumes on macOS), disk health reported, disk encryption checked.
- Usage limits per signed-in user: CPU and memory on Windows and Linux, bandwidth on Linux, disk space on Windows and on Linux file systems with user quotas, allowed programs on all three. Bandwidth per user can't be held on Windows or macOS, CPU, memory and disk space can't on macOS.
- With **Log USB storage** or **Log disc drive use** on, the computer reports each USB drive plugged in and each disc put in. The server lists them under Activity.

### Back online after a restart

- After **Restart remote device** in a session, the app says when that computer is back online: a notification on Windows, Linux and macOS, and a note in the main window. The watch keeps running after the session tab is closed and ends when the app quits.
- Signed in to the server, the restart dialog offers **Also send me an email**. When no mail can come, the app says why: no address on the account, the server sends no mail, the server is too old or can't be reached, or the computer is outside your account's scope.
- The app tells the server how long the computer has been running, so the notice also comes after a restart of less than 30 seconds.

### Remote Desktop on Windows

- When the person at a Windows computer works over Remote Desktop and the computer's own screen shows the sign-in screen, a session shows that person's desktop right away, and the person gets the notification and the bar. The sign-in screen is still there under **Windows sessions**.

### macOS

- Notifications, such as the back-online notice and new chat messages, show in the notification center. macOS asks once for permission.
- A Mac updated from NeoDesk Client 1.5.0 keeps the unlock PIN of the settings: the background service takes it over from the person's settings.

### Builds

- Built with Rust 1.100.1, with the current OpenSSL and time fixes, and without the unmaintained users library.

## Known issues

- On a Mac, a Companion older than 0.0.18 next to this release shares Desktop's launchd jobs until it updates.
