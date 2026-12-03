The third release candidate of NeoDesk Desktop 1.6.0. Its macOS builds are signed with a Developer ID and notarised by Apple, so macOS opens them without a warning. It goes with the NeoDesk server 4.0.0-rc.1; three of its changes need a server newer than that candidate, as noted below.

## Updating from 1.6.0-rc.2

- **macOS:** the signature changes with this candidate, from the build's own to a Developer ID. macOS ties Screen Recording, Accessibility and Input Monitoring to the signature, so it asks for them once more after this update. Later updates keep them. Gatekeeper names the developer as Linus Rath.
- Windows and Linux: nothing to do.

## What's new since 1.6.0-rc.2

### macOS

- The disk images, the apps in them and the portable archives are signed with a Developer ID and the hardened runtime, notarised and stapled. The first start needs no trip to Privacy & Security any more.

### Rules from the server

- With USB storage blocked, Windows also takes USB drives offline that were plugged in already. A drive in use stays, and the computer reports the rule as partly followed.
- A computer that runs from a USB drive refuses USB rules, which would take its system disk away, and says why in its report.
- "Require disk encryption" is checked: the computer reports whether its system disk is encrypted (BitLocker, dm-crypt, FileVault). NeoDesk doesn't turn encryption on.
- Linux follows the CPU and memory limits of the usage limits, per signed-in person. Limits under 10 % CPU or 25 % memory are refused.
- When the Windows drive rules go, the empty policy keys NeoDesk made go too.

### Sessions

- The session bar and the session window at the remote computer say "This session is recorded." from when a recording starts until it stops. Before, a recording that started during a session never showed.
- A session refused because it must be recorded and the recording can't start is titled "Recording can't start", not "Sign-in error". The app also tells the server, which writes the refusal into its audit log. The audit entry needs a server newer than 4.0.0-rc.1.
- A browser session that came in with the device password stored in the console shows the account's name with "From the NeoDesk web console". The name is only shown: the scam warning, privacy mode and Allow treat the caller as before. This needs a server newer than 4.0.0-rc.1; with an older one the app says "Someone unknown", as before.

### Fixes

- After an install over a copy that ran from the download, the server takes the computer's heartbeats at once. Before, it rejected them until the installed service had sent as many as the downloaded copy had.
- The status line and the tray name the support team, or the console's address, instead of the relay's.
- rustls, rustls-webpki, openssl, quinn-proto, bytes, crossbeam-channel and other libraries are updated past their published advisories. None of them could be used against the app by someone who isn't signed in to its server.

## Known issues

- On macOS, an unlock PIN set in NeoDesk Client 1.5.0 may have to be set again after the update.
- On macOS it is not checked yet that the signed-in person's own config file no longer holds the computer's key pair and stored permanent password, as on Linux. The two-factor secret was not part of the check on either system.
- NeoDesk Desktop and an installed NeoDesk Companion share the computer's ID and the names of their service pipes. Install only one of them on a computer.
