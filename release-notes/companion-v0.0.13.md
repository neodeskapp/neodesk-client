NeoDesk Companion is the new name of the NeoDesk Support Agent, the receiver app and NeoDesk Quick Support: one app for the computers you support. Downloaded from a quick support link it runs the session without installing, and installed it stays with its service, chat and tickets. This first release under the new name continues the Support Agent's numbers after [support-v0.0.12](https://github.com/neodeskapp/neodesk-client/releases/tag/support-v0.0.12) and comes out with NeoDesk Desktop [1.6.0-rc.1](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.1), from the same commit.

## New tag and file names

- Releases are tagged `companion-v*` (before: `support-v*`), titled "NeoDesk Companion <version>".
- The files are named `NeoDesk-Companion-0.0.13-x64.msi`, `-x64.exe`, `-x64.zip`, the same for `arm64`, `NeoDesk-Companion-0.0.13-macOS-arm64.dmg` and `.tar.gz`, the same for `x64`, and `NeoDesk-Companion-0.0.13-Linux-x64.tar.gz` and `-arm64.tar.gz`. The dmg for macOS is new.
- `manifest.json` names the product `neodesk-companion` (before: `neodesk-support`) and lists every file with its platform, architecture and format. It is signed with the same key as before.

## Updating from the Support Agent

Tested on GitHub's runners from the released support-v0.0.12 packages, with a NeoDesk server 3.6.0 in the same job.

- **Windows, MSI:** the new MSI replaces the Support Agent. The app moves to `C:\Program Files\NeoDesk Companion`, the service is now "NeoDesk Companion", and the Start menu folder and the entry in Settings › Apps say NeoDesk Companion. The old folder, service and entry are gone. The settings of a silent install move to the new folder, so an update without properties keeps the computer's server.
- **macOS:** the app is now `NeoDesk Companion.app`. Install it from the dmg and start it once; it then removes `NeoDesk Support Agent.app`. The builds are not notarised, and macOS asks for Screen Recording and Accessibility again after every update.
- **Linux:** the app inside the archive now calls itself NeoDesk Companion.
- **Everywhere:** the computer keeps its ID, its server and its settings. The settings folder named after the app is copied to the new name at the first start, and the old one stays.

## What's new since support-v0.0.12

- When the organization's policy allows unattended access, a helper the server confirms for this computer and this session connects to the installed Companion without the person clicking Allow, also at the lock screen. The Companion checks the rule with its own copy of the policy, keeps no direct listener and takes no password outside a Get help session. The person gets a notification with the helper's name and company, and the home window says when support can connect without asking. This needs a server newer than 3.6.0.
- The Linux archive no longer looks for libraries in a folder of the build machine first.
- macOS: the background service now starts. macOS ran it through a shell that cut the path at the space in the app's name, so it never started before.
- The pairing QR code no longer carries a placeholder instead of the computer's ID while the ID loads, in languages other than English.
- The Companion's texts are translated into every language the app has.
- Connect with a console address that has a port (`http://host:3375`) no longer writes that port into the ID server, which kept the Companion offline.
- A quick support start that fails now says why and offers Try again. Before, most errors left the window on "Connecting" for good.
- Every quick support screen and the Companion's title bar show the host of the server next to the company.
- Settings, Server says an invite set the server up only when one did.
- macOS: the title bar of the quick support and Companion windows no longer sits under the system's window buttons.
- The MSI shows in German on a German Windows.

## Silent install

The MSI takes the same properties as before:

```
msiexec /i NeoDesk-Companion-0.0.13-x64.msi /qn SERVER=support.example.com:21116 KEY=<key> API=https://support.example.com TOKEN=<token> GROUP=12
```

It writes `companion=Y` and the values into `neodesk-install.txt` next to the app. Files from earlier installs that say `receiver=Y` are read as before.

## What still works from before

- Quick support files named `NeoDesk-QuickSupport-<server>-<code>.exe` start a quick support session; the Companion's exe under the name `NeoDesk-Companion-<server>-<code>.exe` does too. On macOS a support link opens the session when the app gets it as a `neodesk://support/...` link.
- Consoles of NeoDesk 3.6.0 import only `support-v*` releases and stay on support-v0.0.12; they keep building Companion bundles through `support-build.yml`. A console after 3.6.0 imports this release under Add computers › Companion.

## Known issues

- The installed Companion and NeoDesk Desktop share the names of their service pipes. Install only one of them on a computer.
- After an administrator approves a new Companion in the console, its window can keep saying it waits for approval for up to two minutes before it says Ready.
