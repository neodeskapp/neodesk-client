## What's new since 1.6.0-rc.1

- After an administrator approves a waiting computer in the console, Home and the tray say Ready and the computer comes online within seconds. Before, they could keep saying "Waiting for an administrator to approve this computer" for up to two minutes. While it waits, NeoDesk asks the server every 5 seconds for the first five minutes, then every 30 seconds, and after half an hour every two minutes. With the NeoDesk server 3.7.37 or later the server also tells the computer the moment it is approved.

- An enrolled computer whose console is on HTTPS now follows the **Features** and **Allowed IP ranges** of its organization's policy. A feature turned off there (file transfer, copy and paste, sound, session recording, and printing to the operator's printer, which has a switch of its own from the NeoDesk server 3.7.75 on) is off in every session, whatever the computer's own settings and the operator's account say, and the person at the computer can't switch it back on in the session window. On and not set leave a feature to the computer's own setting. With allowed IP ranges, a session from any other address is refused with "Your ip is blocked by the peer". The rules count for sessions that start after the computer reads its policy, which it does every five minutes, and still count after a restart before it reads it again.

## Known issues

- The update inside 1.5.0 fails on macOS, so the first update there is by hand (see [1.6.0-rc.1](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.1)).
- The builds for macOS are not notarised, so macOS warns at the first start and asks for the privacy permissions again after each update.
- On Linux and macOS, the computer's key, the stored permanent password and the two-factor secret are still in the signed-in person's own config file. On Windows they stay in NeoDesk's service.
- The German MSI was not yet installed on a German Windows in a test.
