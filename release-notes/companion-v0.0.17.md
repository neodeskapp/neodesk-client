NeoDesk Companion 0.0.17 goes with the NeoDesk server 4.0.0-rc.1. The program file and the portable archives open the Companion's home with Get help, Messages and My tickets, and offer Install there.

## Updating from 0.0.16

- Nothing to do. Installed Companions take this version from the server they are paired with, once the server has imported it.
- A Companion installed with its MSI without `SERVER=` opens the Companion's home after the update, and its setup asks for an invite. It no longer shows Connect, the pairing code or Pair with code, so the console's pairing codes don't reach it: add it with an invite or a join request.

## What's new since companion-v0.0.16

### The program file and the portable archives

- The program .exe, the zip, the app from the disk image and the Linux tar.gz open the same home as the installed Companion: Get help, Messages and My tickets with your support team's name and logo, after joining the server with an invite. Before, they opened a small window with the ID and the code.
- A note above each page says that support reaches the computer only while the window is open. On Windows its Install button installs the Companion with the server and ID it has; on macOS the note says to move the app to Applications; on Linux there is no package to install.
- Get help, Messages and My tickets work before the install.
- On macOS the app asks for Screen Recording and Accessibility from this home too.

### Fixes

- After Install from a quick support offer, the installed Companion's window opens.

## Known issues

- Companions your server built with its own name still open the small window with the ID and the code when they run without installing (neodeskapp/neodesk#725).
- The installed Companion and NeoDesk Desktop share the computer's ID and the names of their service pipes. Install only one of them on a computer.
