NeoDesk Desktop 1.6.0 is the remote support app of NeoDesk 4: it connects to your own NeoDesk server, takes remote sessions on Windows, macOS and Linux and controls other computers. It goes with the NeoDesk server [4.0.0](https://github.com/neodeskapp/neodesk/releases/tag/v4.0.0). This release also carries NeoDesk Headless 1.6.0, the service-only app for servers without a desktop, in the same signed `SHA256SUMS`.

## Updating

- From 1.6.0-rc.4: install over it, or let the app update itself. Update the server to 4.0.0 first: the Wazuh agent jobs, the response actions and the refused permanent password below need it.
- From NeoDesk Client 1.5.0 or an earlier candidate: read the "Updating" parts of [1.6.0-rc.2](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.2), [1.6.0-rc.3](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.3) and [1.6.0-rc.4](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.4) too: Windows 10 is the minimum, installed apps refuse unencrypted sessions (so direct IP access to them stops working), and an `https://` API address keeps its port.
- **The permanent password follows the server.** Where the server switches unattended access off for the device, Desktop refuses its permanent password on every path, the logon screen included, without comparing it: the caller hears "This computer takes no permanent password: its IT switched unattended access off". The one-time password and **Allow** keep working, and the home page and **Settings › Password** say why. It is off for an organization whose **Session approval** is "Always ask", whatever the device's access rule says; one set to "Attended", unless the device's access rule has unattended access on; and where the organization sets nothing, an access rule an administrator saved with unattended access unticked (the access rule sheet's default). A device in several organizations is off when any of them says off. Check your organizations and access rules before you update, or computers nobody sits at stop taking their permanent password. A server older than 4.0.0 sends no decision, and Desktop behaves as before. Only the server's sealed answer sets the decision; a strategy or the configuration sync can't. It holds across restarts and while the server can't be reached. On a computer that left NeoDesk, an administrator clears it with `neodesk --clear-unattended-access` from an elevated prompt; with the service stopped on Linux or macOS it still clears, but the audit file may miss the line.
- Against a 3.6.0 or 3.7.0-rc.1 server this app shows no network traffic, its file lists show 0 B, downloads stop after 64 KiB, connection mode changes are refused, script time limits are ignored and chat doesn't open. Remote sessions work. See [Apps and server versions](https://neode.sk/docs/operations/updating#apps-and-server-versions).

## What's new since 1.6.0-rc.4

### Wazuh

- The server can install, enrol, upgrade, take over and remove the Wazuh agent on the computer as a fleet task, on Linux (as root) and Windows (the installed service). The app checks every package's hash, never installs a version above the manager's, and leaves an agent it doesn't manage alone unless the server asks it to take it over.
- With the server's configuration-check policy, Wazuh checks that the app uses the server's ID server, relay and key and keeps unattended access off where the server says so.
- The device audit file: the installed app writes incoming sessions, refusals, file transfers, terminals, elevation requests and changes to unattended access and the server to a file the computer's own Wazuh agent reads. The server switches it on.

### Response actions

- The app carries out what the server sends: end sessions, block new sessions, lock the screen (Windows), a message to the person (Windows), and isolation from the network (Windows, with Windows Firewall). Lasting states (block, isolation) are reported back with every heartbeat and end by themselves when the server goes silent.
- The server can ask the app for a heartbeat at once, so an action reaches it within seconds.

### Servers without a desktop

- Its packages come with this release: `neodesk-headless_1.6.0_amd64.deb` and `_arm64.deb`, the `.rpm` files, a portable archive for any Linux with systemd, and `neodesk-headless-1.6.0-windows-x86_64.zip` with `install.ps1` for Windows Server 2019 and later. See [Servers without a desktop](https://docs.neode.sk/console/servers-without-a-desktop/).
- On Linux it runs the Wazuh agent jobs and the response actions, isolation with nftables included.
- It doesn't follow "unattended access off": nobody is there to click Allow.

## Known issues

- Sessions already running when unattended access is switched off keep running; the setting covers new logins (neodeskapp/neodesk#1040).
- macOS: no Wazuh agent jobs (neodeskapp/neodesk#885), no lock screen or isolation, and the message window only on Windows (neodeskapp/neodesk#977). The device audit file isn't switched on from the server for macOS and Linux desktops (neodeskapp/neodesk#925).
- On a Mac, a Companion older than 0.0.18 next to this release shares Desktop's launchd jobs until it updates.
