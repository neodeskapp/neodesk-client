## What's new since 1.6.0-rc.1

- After an administrator approves a waiting computer in the console, Home and the tray say Ready and the computer comes online within seconds. Before, they could keep saying "Waiting for an administrator to approve this computer" for up to two minutes. While it waits, NeoDesk asks the server every 5 seconds for the first five minutes, then every 30 seconds, and after half an hour every two minutes. With the NeoDesk server 3.7.31 or later the server also tells the computer the moment it is approved.

## Known issues

- The update inside 1.5.0 fails on macOS, so the first update there is by hand (see [1.6.0-rc.1](https://github.com/neodeskapp/neodesk-client/releases/tag/desktop-v1.6.0-rc.1)).
- The builds for macOS are not notarised, so macOS warns at the first start and asks for the privacy permissions again after each update.
- On Linux and macOS, the computer's key, the stored permanent password and the two-factor secret are still in the signed-in person's own config file. On Windows they stay in NeoDesk's service.
- The German MSI was not yet installed on a German Windows in a test.
