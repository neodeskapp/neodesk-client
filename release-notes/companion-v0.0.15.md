## What's new since companion-v0.0.14

- The Companion now follows the **Features** and **Allowed IP ranges** of its organization's policy. A feature turned off there (file transfer, copy and paste, sound, session recording, and printing to the operator's printer, which has a switch of its own from the NeoDesk server 3.7.75 on) is off in every session, whatever the computer's own settings and the operator's account say, and the person at the computer can't switch it back on in the session window. On and not set leave a feature to the computer's own setting. With allowed IP ranges, a session from any other address is refused with "Your ip is blocked by the peer". The rules count for sessions that start after the Companion reads its policy, which it does every five minutes, and still count after a restart before it reads it again.

## Known issues

- The installed Companion and NeoDesk Desktop share the names of their service pipes. Install only one of them on a computer.
