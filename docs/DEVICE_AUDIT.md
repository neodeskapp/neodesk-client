# Device audit file

NeoDesk Desktop, the Companion and NeoDesk Headless can write what happens
on the device to a local file of JSON lines, one event per line. A Wazuh
agent on the same device reads it, so sessions show up on that device's
agent even when they never touched a NeoDesk server (a direct connection to
the device's port, a foreign ID server).

The events, their fields and a sample line each are described in
`libs/hbb_common/src/audit/device-events.json`. The lines have the envelope
of the NeoDesk server's Wazuh events (`integration: neodesk`,
`neodesk.schema: 1`) with `neodesk.event.origin: device`.

## Switches

Both are config options, off unless set to `Y`. A NeoDesk server sets them
through a strategy's `config_options`; while its strategy sets them they are
managed options and nobody on the device changes them. On the device only
an administrator sets them (`--option`, or the app unlocked like for the
other locked settings); a person without those rights can't switch them
off. A change counts from the next event, without a restart.

| Option | What it does |
|---|---|
| `nd-audit-file` | Writes the audit file. Switching it off is the file's last line. |
| `nd-audit-file-names` | File transfers carry the folder and the largest file's name. Without it a transfer has its direction, file count and total size only: file names are personal data. |

```sh
sudo neodesk --option nd-audit-file Y
```

## What is written

| Type | When |
|---|---|
| `client.session.started` | An incoming session was let in: caller ID, name and address, kind (remote, file, terminal, port_forward, camera), view only or control, how it came (relay, p2p, direct) and through which ID and relay server, how it was let in (permanent or one-time password, click, unattended, server_vouched, switch_sides), the second factor, the NeoDesk account when the server vouched for it. |
| `client.session.ended` | The session ended: duration and why (peer_left, local_user, server_disconnect, timeout, idle, policy, service_stopped, switch_sides, error). |
| `client.session.refused` | A login was refused: wrong_password, too_many_tries, second_factor_failed, ip_not_allowed, id_not_allowed, blocked_by_policy, feature_disabled, user_denied, timeout, peer_left, wrong_id, privacy_mode, window_not_open, recording_unavailable, other. |
| `client.file_transfer` | A file transfer job: direction, count, total size; names with the switch. |
| `client.terminal.opened`, `client.terminal.closed` | A terminal in a terminal session. |
| `client.elevation` | The caller asked to run the app with administrator rights (Windows, not installed). |
| `client.unattended_changed` | The permanent password was set, changed or removed (never its value), or `approve-mode` or `verification-method` changed. |
| `client.server_changed` | The ID, relay or API server changed, with old and new value. |
| `client.audit_changed` | One of the two switches changed. |
| `client.service.started`, `client.service.stopped` | The NeoDesk service started or stopped, with the app's version. |
| `client.audit.dropped` | Events the app couldn't write (queue full, disk full or failing), with their number, once writing works again. |

No line carries a password, key, token, one-time code, password hash,
clipboard content, terminal input or output, or file content.

## Where

| System | Path | Owner and rights |
|---|---|---|
| Windows | `C:\ProgramData\NeoDesk Audit\device-audit.json` | Owner Administrators; only SYSTEM and Administrators have rights on the folder and its files. |
| macOS | `/Library/Logs/NeoDesk Audit/device-audit.json` | root, folder 0750, file 0640. |
| Linux | `/var/log/neodesk-audit/device-audit.json` | root, folder 0750, file 0640. |

Desktop, the Companion and Headless write the same path on one device. The
file is rotated at 10 MB to `.1` and `.2` (three files), never twice within
five minutes; until it may rotate it grows to 20 MB at most, and events
beyond that are counted as dropped. A line is written whole or not at all;
half a line left by a crash is ended with a line break before the next one.
The file never shrinks.

The Wazuh agent's configuration:

```xml
<localfile>
  <log_format>json</log_format>
  <location>/var/log/neodesk-audit/device-audit.json</location>
  <only-future-events>no</only-future-events>
</localfile>
```

## Who writes, and the limits

Only a process with full rights writes the file:

- **Windows:** the NeoDesk service and the server process it starts, both
  LocalSystem. A client that is not installed (run without installing)
  writes nothing.
- **Linux and macOS:** incoming sessions are handled by the server process
  in the signed-in person's session, which runs as that person. It hands
  each event to the root service over the service's local channel; the root
  service takes them only from the server process it started, and only
  events of a session. Changes of settings and the service's start and stop
  are written by the root service from its own state.
- **NeoDesk Headless:** its server process runs as root and writes itself.

What a person without administrator rights can still do:

- **Windows (installed):** nothing to the file or its events. They can fill
  the disk (`C:\ProgramData` is writable for users), which makes writes fail;
  the lost events are counted and reported when writing works again.
- **Linux and macOS:** end their own session host process (it runs as
  them; the service starts it again). Events of a session it was handling
  and not yet handed over are lost without a count. They can't make it write
  other events: it refuses debuggers (`PR_SET_DUMPABLE` 0, `PT_DENY_ATTACH`),
  and the root service refuses events from any other process and refuses
  settings and service events from it. They can fill a disk they share with
  the file, as on Windows.
- **Every system:** the caller's ID and name are what the caller says of
  itself; the address is the connection's (the relay's for a relayed
  session).

Outgoing sessions from this device are not written.
