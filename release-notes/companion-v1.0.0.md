NeoDesk Companion 1.0.0 is the app for the computers you support: the person there asks for help, writes to your team and opens tickets, and your team connects. It goes with the NeoDesk server [4.0.0](https://github.com/neodeskapp/neodesk/releases/tag/v4.0.0). The version continues the Companion's line after 0.0.18; nothing changes for that reason.

## Updating from 0.0.18

- Installed Companions on Windows and macOS take this version from the server they are paired with, once the server has imported it (automatically within 6 hours, or **Install › Companion** at once). Update the server to 4.0.0 first.
- **A password set from the console follows the server.** Where the server switches unattended access off for the device, the Companion refuses it, as NeoDesk Desktop 1.6.0 refuses its permanent password; the person's **Allow** keeps working.
- Coming from 0.0.17 or older, read the [0.0.18 notes](https://github.com/neodeskapp/neodesk-client/releases/tag/companion-v0.0.18) too: Windows 10 is the minimum, the Companion takes its own ID next to NeoDesk Desktop, and installed Companions refuse unencrypted sessions.

## What's new since 0.0.18

- **Fleet tasks on a managed Companion.** An installed, managed Companion (installed with the MSI and its server, or your server's own build) reports itself and runs fleet tasks, compliance scans and telemetry commands. On Windows it runs them through its service. On macOS it runs scripts as the signed-in user and compliance scans; install, update, restart and file deployment fail with "This device can't run tasks that need administrator rights" (neodeskapp/neodesk#885).
- **Wazuh:** on Windows the server can install, enrol, upgrade, take over and remove the Wazuh agent through the Companion's service, as with NeoDesk Desktop.
- **Response actions:** on Windows, the installed Companion carries out what the server sends through its service, as NeoDesk Desktop does: end sessions, block new sessions, lock the screen, a message to the person and isolation from the network (Windows Firewall), and a heartbeat at once when the server asks. A Companion that runs without being installed, and the Companion on macOS, take none of them.
- **Device audit file:** the installed Companion on Windows writes its sessions, refusals and setting changes to the file the computer's Wazuh agent reads, when the server switches it on.

## Known issues

- macOS: tasks that need administrator rights, Wazuh agent jobs, lock screen and isolation aren't built yet (neodeskapp/neodesk#885, #977).
