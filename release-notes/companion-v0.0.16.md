NeoDesk Companion 0.0.16 goes with the NeoDesk server 4.0.0-rc.1. Its macOS builds are signed with a Developer ID and notarised by Apple, so macOS opens them without a warning. The home no longer asks to be added to the console once the server has the computer.

## Updating from 0.0.15

- **macOS:** the signature changes with this version, from the build's own to a Developer ID. macOS ties Screen Recording, Accessibility and Input Monitoring to the signature, so it asks for them once more after this update. Later updates keep them. Gatekeeper names the developer as Linus Rath.
- Windows and Linux: nothing to do. Installed Companions take this version from the server they are paired with, once the server has imported it.

## What's new since companion-v0.0.15

### macOS

- The disk images, the apps in them and the archives are signed with a Developer ID and the hardened runtime, notarised and stapled.

### The home

- The code to add the computer shows only while the server doesn't have it: not added yet, waiting for approval, or removed in the console. Once the computer is added, "Show the code to add this computer" shows the code on purpose.
- The status line and the tray name the support team, or the console's address, instead of the relay's.
- While the computer waits for approval, the status line says so.

### Sessions

- The session bar and the session window say "This session is recorded." from when a recording starts until it stops. Before, a recording that started during a session never showed.
- When the Companion refuses a session because it must be recorded and the recording can't start, it tells the server, which writes the refusal into its audit log. This needs a server newer than 4.0.0-rc.1.
- A browser session that came in with the device password stored in the console shows the account's name with "From the NeoDesk web console". This needs a server newer than 4.0.0-rc.1.

### Rules from the server

- With USB storage blocked, Windows also takes USB drives offline that were plugged in already, and a computer that runs from a USB drive refuses USB rules.
- "Require disk encryption" is checked and reported, and Linux follows the CPU and memory limits per signed-in person.

### Fixes

- After an install over a copy that ran from the download, the server takes the computer's heartbeats at once. Before, it rejected them until the installed service had sent as many as the downloaded copy had.
- Libraries are updated past their published advisories (rustls, openssl and others).

## Known issues

- The program file and the portable archive, started without installing, open a small window with the ID and the code, not the Companion's home with Get help, Messages and My tickets. Install with the installer to get the home.
- The installed Companion and NeoDesk Desktop share the computer's ID and the names of their service pipes. Install only one of them on a computer.
