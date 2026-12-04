NeoDesk Companion 0.0.18 goes with the NeoDesk server 4.0.0-rc.3. Companions your server builds with its own name now open the Companion's home before they are installed, sessions seal each direction under its own key with new servers and apps, and macOS shows the Companion's notifications in the notification center.

## Updating from 0.0.17

- Nothing to do. Installed Companions take this version from the server they are paired with, once the server has imported it.
- Against a 3.6.0 or 3.7.0-rc.1 server this Companion shows its ticket files as 0 B and chat doesn't open. Remote sessions work. See [Apps and server versions](https://neode.sk/docs/operations/updating#apps-and-server-versions).

## What's new since companion-v0.0.17

### Builds with your server's name

- Companions your server builds with its own name open the Companion's home with Get help, Messages and My tickets when they run without installing, as the generic Companion does since 0.0.17.

### Session encryption

- Each direction of a remote session, and of the Companion's connection to the server, has its own encryption key when the other side supports it: NeoDesk Desktop or the Companion from this release on, the NeoDesk server 4.0.0-rc.3, or a RustDesk client that has it. Sessions with older apps and servers work as before, with the old scheme.

### Restarts

- The Companion tells the server how long the computer has been running, so whoever restarted it from a session hears that it is back also after a restart of less than 30 seconds. That needs the NeoDesk server 4.0.0-rc.3.

### macOS

- Notifications, such as new chat messages, show in the notification center. macOS asks once for permission.

## Known issues

- The installed Companion and NeoDesk Desktop share the computer's ID and the names of their service pipes. Install only one of them on a computer.
