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
| `nd-audit-file` | Writes the audit file. Switching it on is the file's first line, switching it off its last. |
| `nd-audit-file-names` | File transfers carry the folder and the largest file's name. Without it a transfer has its direction, file count and bytes only: file names are personal data. |

```sh
sudo neodesk --option nd-audit-file Y
```

While the file is off the app makes no folder, builds no event and doesn't
look at the stored password.

## What is written

| Type | When |
|---|---|
| `client.session.started` | The app let a caller in, written when the answer that lets it in goes out: kind (remote, file, terminal, port_forward, camera), view only or control, how it came (relay, p2p, direct) and through which ID and relay server, how it was let in (permanent or one-time password, click, unattended, server_vouched, switch_sides), the second factor, the NeoDesk account when the server vouched for it. |
| `client.session.ended` | The session ended: duration and why (peer_left, local_user, server_disconnect, timeout, idle, policy, service_stopped, switch_sides, error). `session_host_stopped` when the service saw the process that handled the session go away first. |
| `client.session.refused` | A login was refused: wrong_password, too_many_tries, second_factor_failed, ip_not_allowed, id_not_allowed, blocked_by_policy, feature_disabled, user_denied, timeout, peer_left, wrong_id, privacy_mode, window_not_open, recording_unavailable, unsupported_display, other. |
| `client.file_transfer` | A file transfer job ended: done, failed or cancelled, the files and bytes that moved, the direction; names with the switch. A request that moves nothing writes no line. File lists put on the clipboard write nothing. |
| `client.terminal.opened`, `client.terminal.closed` | A terminal opened, or closed (by request or because its shell ended). |
| `client.elevation` | The caller asked to run the app with administrator rights. Only a client that isn't installed gets this request, and such a client writes no file, so this line is rare. |
| `client.unattended_changed` | The permanent password was set, changed or removed (never its value), or the accept mode or the password kind changed (by name; a value the app doesn't know is written as changed without it). |
| `client.server_changed` | The ID, relay or API server changed, old and new as `host[:port]` or `scheme://host[:port]`: no user, password, path or query. A value that isn't such an address is written as changed without values. |
| `client.audit_changed` | One of the two switches changed. |
| `client.service.started`, `client.service.stopped` | The NeoDesk service started or stopped, with the app's version. |
| `client.audit.dropped` | Events the app couldn't write (queue full, disk full or failing, the file's lock held too long, a line that couldn't be encoded), with their number, once writing works again. The count survives a restart. |

Every line says who saw the event in `neodesk.event.observed_by`: `service`
for the privileged service itself, `session_host` for a record the service
took from the app process in the signed-in person's session (Linux and
macOS). The caller's ID and name (`from_id`, `from_name`) are what the
caller claims; the address is the connection's as the device saw it (the
relay's for a relayed session).

No line carries a password, key, token, one-time code, password hash,
clipboard content, terminal input or output, or file content. Every text is
cleaned before it is written: the user and password of a URL and the values
of query parameters named like credentials (`token=`, `key=`, `password=`,
...) are taken out.

"Written" means written and synced to the disk. Whether the Wazuh agent
read it is not known to the app.

## Where

| System | Path | Owner and rights |
|---|---|---|
| Windows | `C:\ProgramData\NeoDesk Audit\device-audit.json` | Owner Administrators; a protected list: SYSTEM and Administrators, nobody else. |
| macOS | `/Library/Logs/NeoDesk Audit/device-audit.json` | root, folder 0750, file 0640. |
| Linux | `/var/lib/neodesk-audit/device-audit.json` | root, folder 0750, file 0640. Under `/var/lib`, which only root may write; `/var/log` can be group-writable. |

The app makes the folder with these rights in the call that creates it.
Whatever it finds at the path that it didn't make that way (another owner
or mode, any other entry in the list, a link, a junction, a file) is moved
aside under a random name, unopened and unchanged, and a new folder is made.
The app holds the folder open and does everything inside it through that
handle (on Windows it holds it without delete sharing, so nobody can
rename or replace it), and checks before every batch that the path still
names it.

The file is rotated at 10 MB to `.1` and `.2` (three files), never twice
within five minutes. A rotation that fails is tried again a minute later;
meanwhile the file grows to 20 MB at most, and lines that don't fit whole
are counted as dropped. A line is written whole or not at all; half a line
left by a crash is ended with a line break before the next one. The file
never shrinks. Wazuh's agent opens files on Windows with delete sharing, so
the rename works there too.

The Wazuh agent's configuration:

```xml
<localfile>
  <log_format>json</log_format>
  <location>/var/lib/neodesk-audit/device-audit.json</location>
  <only-future-events>no</only-future-events>
</localfile>
```

## Who writes, and the limits

Only a process with full rights writes the file, and it decides whether a
line is written by reading the switch at that moment:

- **Windows:** the NeoDesk service and the server process it starts, both
  LocalSystem.
- **Linux and macOS:** incoming sessions are handled by the session host,
  the app process in the signed-in person's session, which runs as that
  person. It hands each event to the root service over the service's local
  channel; the root service takes them only from the session host it
  started, and only events of a session. Changes of settings and the
  service's start and stop are written by the root service from its own
  state. The channel takes frames of at most 4 MiB and 64 connections, and
  refuses an audit record from any other process before parsing it.
- **NeoDesk Headless:** its server process runs as root and writes itself.
- **A client that isn't installed** (run without installing, on any
  system) has no privileged part: it writes nothing and makes no folder.
  Its sessions and elevation requests leave no device trail; the NeoDesk
  server's own events cover what goes through the server.

What others can do to the trail:

| System or mode | Forge | Suppress or damage |
|---|---|---|
| Windows, installed | SYSTEM and Administrators. A remote peer only through what it claims about itself (ID, name). | A standard user can fill the disk (`C:\ProgramData` is writable for users): writes fail, and the lost events are counted and reported once writing works again. A folder a user made at the path before is moved aside. |
| Windows, not installed | Nothing is written. | Nothing is written. |
| Linux and macOS, Desktop and Companion | Root. The session host's records are marked `observed_by: session_host`: the service can't check them. The signed-in person can't make the session host write other events (it refuses debuggers, `PR_SET_DUMPABLE` 0 and `PT_DENY_ATTACH`), and the service refuses records from any other process. | The signed-in person can end their own session host; the service writes the end of its open sessions with `session_host_stopped`, but events it hadn't handed over yet are lost without a count. A full disk, as on Windows. On macOS, admins can write `/Library/Logs`; a folder they put at the path is moved aside. |
| Linux, Headless | Root. | A full disk. Events still queued when the process is killed. |
| Android and iOS | No device audit file. | No device audit file. |

Outgoing sessions from this device are not written.
