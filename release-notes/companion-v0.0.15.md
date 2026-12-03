NeoDesk Companion 0.0.15 goes with the NeoDesk server 4.0.0-rc.1. From this version on, installed Companions update themselves from the server they are paired with, on Windows and macOS. It also speaks the server's new chat and device protocol and follows the organization's feature switches, allowed IP ranges and USB and drive rules. Chat with this version needs the NeoDesk server 4.0.0-rc.1 or later.

## What's new since companion-v0.0.14

### Updates from your server

- An installed Companion on Windows or macOS updates itself from the server it is paired with, never from GitHub. It checks the signature of the server's manifest with a key built into the app and takes only a newer version. A generic Companion takes the official release the server imported, a branded one the build of its own bundle. On macOS this needs the background service, which the Companion's home offers.
- Companions follow the update groups of the console: Pilot or Production, the signed release pinned for their group, and a rollback when the server allows it for the installed version. They report their package and the result of each update.
- Companion 0.0.14 and older can't update from the server yet. Install 0.0.15 once, by hand or with Silent install, and later updates come by themselves.

### Rules from the server

- The Companion follows the **Features** and **Allowed IP ranges** of its organization's policy. A feature turned off there (file transfer, copy and paste, sound, session recording, and printing to the operator's printer, which has a switch of its own) is off in every session, whatever the computer's own settings and the operator's account say, and the person at the computer can't switch it back on in the session window. On and not set leave a feature to the computer's own setting. With allowed IP ranges, a session from any other address is refused with "Your ip is blocked by the peer". The Companion reads its policy every five minutes, and the rules still count after a restart before it reads it again.
- The installed Companion blocks USB storage and optical drives on Windows, Linux and macOS when the server's USB and drive rules say so, puts the system's settings back when the rule goes or the app is removed, and reports whether it follows the rules.

### Other changes

- While the person stopped accepting connections, the Companion tells the server, so the console shows the computer as paused instead of offline.
- Chat and tickets speak the server's chat protocol version 3. Dates, times, numbers and sizes follow the system's region, and the size limits match the server's.
- Button names match the console in every language.
- A join link that moves the Companion to another server asks for Unlock first, and a failed join keeps the code and says once what to do.
- Clearer messages when the server can't be reached or an invite is refused.
- In the quick support window the feedback questions come before the session summary, so they fit the window at normal text size. When a screen has more than fits, a **More below** button shows at its foot and scrolls to the rest.
- A helper's picture may be up to 48,000 bytes, the same limit the server uses.

## Known issues

- The installed Companion and NeoDesk Desktop share the names of their service pipes. Install only one of them on a computer.
- The macOS builds are not notarised.
