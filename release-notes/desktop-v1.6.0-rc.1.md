The NeoDesk apps have new names. NeoDesk Client is now **NeoDesk Desktop**, and the Support Agent, the receiver app and NeoDesk Quick Support are now one app, **NeoDesk Companion**, with its own [`companion-v*` releases](https://github.com/neodeskapp/neodesk-client/releases). This candidate updates NeoDesk Client 1.5.0 in place on Windows, macOS and Linux: the computer keeps its ID, its server and its settings. It also lets staff the server vouches for connect without asking, when the organization's policy allows it.

## The new names

| Before | Now |
|---|---|
| NeoDesk Client | NeoDesk Desktop |
| NeoDesk Support Agent, receiver app, NeoDesk Quick Support | NeoDesk Companion |

- The file names of Desktop's packages stay as they were (`neodesk-1.6.0-rc.1-windows-x86_64.msi` and so on), and so do the Linux package `neodesk`, the program `/usr/bin/neodesk` and the service `neodesk.service`.
- The macOS bundle identifier stays `sk.neode.neodesk`.
- The Companion's releases are tagged `companion-v*` (before: `support-v*`) and continue its numbers: [companion-v0.0.13](https://github.com/neodeskapp/neodesk-client/releases/tag/companion-v0.0.13) comes out with this candidate.

## Updating from 1.5.0

Tested on GitHub's runners from the released 1.5.0 packages, with a NeoDesk server 3.6.0 in the same job.

- **Windows, MSI:** run the new MSI, or let NeoDesk's own update do it. It replaces NeoDesk Client: the app moves to `C:\Program Files\NeoDesk Desktop`, the service is now "NeoDesk Desktop", the Start menu folder, shortcuts and the entry in Settings › Apps say NeoDesk Desktop, and the old folder, service and entry are gone. A desktop shortcut you had left out stays left out. `neodesk://` links open the new app.
- **Windows, exe install:** the new exe installs over the old one in the same way, also with `--silent-install`, and keeps the settings.
- **macOS:** the app is now `NeoDesk Desktop.app`. The update inside 1.5.0 can't install it, because 1.5.0 looks for `NeoDesk Client.app` in the disk image. Download the dmg, drag NeoDesk Desktop to Applications and start it once. At that first start NeoDesk Desktop removes `NeoDesk Client.app`. If NeoDesk ran with its background service, the home page offers to install it again; that asks for the administrator password once, moves the service to the new app and removes the old one. The builds are not notarised, and macOS asks for Screen Recording, Accessibility and Input Monitoring again after every update.
- **Linux:** nothing to do. apt, dnf and zypper update the package `neodesk` as usual, and the launcher entry now says NeoDesk Desktop.
- **Everywhere:** the settings folder named after the app is copied to the new name at the first start (on Linux the service's settings move from `/root/.config/neodeskclient` to `/root/.config/neodeskdesktop`). The old folder stays, so 1.5.0 started again still finds its settings.

## What's new since 1.5.0

### Staff the server vouches for

- When the organization's policy allows unattended access, a helper the server confirms for this computer and this session connects without the person clicking Allow, also at the lock screen. The computer checks the rule with its own copy of the policy first. The person sees a notification with the helper's name and company.
- NeoDesk Desktop follows the organization's session approval too: with "ask always" every session needs the person's Allow, and a login with a password is refused.
- Both need a server newer than 3.6.0 that answers the caller check; with 3.6.0 nothing changes.

### Branding of your IT provider

- A server in custom branding mode shows its name, logo, accent colour and contact details in the app, and the main window and the About page show a "Powered by NeoDesk" badge that links to neode.sk.
- A server in NeoDesk mode looks as before: NeoDesk's name, logo and colours, and no badge, even when the server still has custom values saved.
- A server that doesn't send a mode yet keeps showing its own branding, now with the badge.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://img.rath.li/neodeskapp/neodesk-client/branding/client-main-branded-dark-2d25cf75.png">
  <img src="https://img.rath.li/neodeskapp/neodesk-client/branding/client-main-branded-light-80baa605.png" width="700" alt="NeoDesk Desktop's main window on Windows for the made-up provider Fernhill IT: its logo and name in the title bar, Help from Fernhill IT with a phone number, an email address and a website under the ID and password, and the Powered by NeoDesk badge at the bottom of the left column">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://img.rath.li/neodeskapp/neodesk-client/branding/client-about-branded-dark-8b348cbd.png">
  <img src="https://img.rath.li/neodeskapp/neodesk-client/branding/client-about-branded-light-1821f640.png" width="700" alt="The About page in NeoDesk Desktop's settings with Fernhill IT's logo and name in the title bar, the version, ID, fingerprint and licence, and the Powered by NeoDesk badge under the copyright">
</picture>

### Packages

- The Linux packages no longer look for libraries in a folder of the build machine first.
- Stable releases can also be packaged for the AUR, Chocolatey and Scoop, and their winget manifests submitted. The pushes wait for their keys; nothing is published there yet.
- `packaging/flatpak` has the metainfo, desktop file and icon a Flathub build needs.

### Against phone scams

- NeoDesk Desktop warns once about phone scams where nobody answers for the caller: before the first session nobody vouches for, at the first session with the one-time password and before the first permanent password. Managed computers, quick support and sessions the server vouches for never see it.
- Privacy mode and blocking the person's input are off by default for a caller the server doesn't vouch for on a computer no server manages. For vouched sessions and managed computers nothing changes.
- The connection window has a Report abuse link to neode.sk/abuse. Nothing about the session goes along.

### Quick support and the Companion's window

- Every quick support screen shows the host of the support link next to the company.
- A quick support start that fails now says why and offers Try again. Before, most errors left the window on "Connecting" for good.

### macOS background service

- The background service now starts. macOS ran it through a shell that cut the path at the space in "NeoDesk Client.app", so it never started in 1.5.0 either, and a Mac had only the part that runs in the signed-in person's session. After you install the service from NeoDesk Desktop's home page, the Mac can be reached at the login window too.
- Installing the service no longer stops halfway when it removes the old `NeoDesk Client.app`.

### Texts

- NeoDesk's own texts are translated into every language the app has, and English and German use one set of terms.
- The installers and packages use the same terms. The MSI now shows in German on a German Windows and in English everywhere else.

## What still works from before

- Quick support files named `NeoDesk-QuickSupport-<server>-<code>.exe` start a quick support session as before; `NeoDesk-Companion-<server>-<code>.exe` does too.
- An install-time file with `receiver=Y` from an earlier silent install is read as before; new ones say `companion=Y`.
- The MSI properties stay SERVER, KEY, API, TOKEN and GROUP.
- Consoles of NeoDesk 3.6.0 keep building Companion bundles: `support-build.yml` stays, with the old artifact and file names.

## Known issues

- The update inside 1.5.0 fails on macOS, so the first update there is by hand (above).
- The builds for macOS are not notarised, so macOS warns at the first start and asks for the privacy permissions again after each update.
- On Linux and macOS, the computer's key, the stored permanent password and the two-factor secret are still in the signed-in person's own config file. On Windows they stay in NeoDesk's service.
- The German MSI was not yet installed on a German Windows in a test.
