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

## What is written

| Type | When |
|---|---|
| `client.session.started` | The app let a caller in, written after the answer that lets it in was sent: kind (remote, file, terminal, port_forward, camera), view only or control, how it came (relay, p2p, direct) and through which ID and relay server, how it was let in (permanent or one-time password, click, unattended, server_vouched, switch_sides), the second factor, the NeoDesk account when the server vouched for it. |
| `client.session.ended` | The session ended: duration and why (peer_left, local_user, server_disconnect, timeout, idle, policy, service_stopped, switch_sides, error). `session_host_stopped` when the session host's connection to the root service closed before the session's end came. |
| `client.session.refused` | A login was refused: wrong_password, too_many_tries, second_factor_failed, ip_not_allowed, id_not_allowed, blocked_by_policy, feature_disabled, user_denied, timeout, peer_left, wrong_id, privacy_mode, window_not_open, recording_unavailable, unsupported_display, other. |
| `client.file_transfer` | A file transfer job of this device ended: done, failed or cancelled, with the files and bytes this device read or wrote, the direction, and names with the switch. Written from this device's own job, never from what the peer reports. A request that starts no job writes nothing; file lists put on the clipboard write nothing. |
| `client.terminal.opened`, `client.terminal.closed` | A terminal opened, or closed (by request or because its shell ended). |
| `client.elevation` | The caller asked to run the app with administrator rights. Only a client that isn't installed gets this request, and such a client writes no file, so this line is rare. |
| `client.unattended_changed` | The permanent password was set, changed or removed (never its value), or the accept mode or the password kind changed (by name; a value the app doesn't know is written as changed without it). |
| `client.server_changed` | The ID, relay or API server changed, old and new as a host: a DNS name or an IP address with an optional port and scheme. A value that isn't such a host is written as changed, without values. |
| `client.audit_changed` | One of the two switches changed. |
| `client.service.started`, `client.service.stopped` | The NeoDesk service started or stopped, with the app's version. |
| `client.audit.dropped` | Events the app couldn't write (queue full, disk full or failing, the file's lock held too long, a line that couldn't be encoded), with their number, once writing works again. |

Every line says who saw the event in `neodesk.event.observed_by`: `service`
for the privileged service itself, `session_host` for a record the service
took from the app process in the signed-in person's session (Linux and
macOS). The caller's ID and name (`from_id`, `from_name`) are what the
caller claims, written as it sent them, cut to 2048 bytes; the address is
the connection's as the device saw it (the relay's for a relayed session).
File names are written as they are named.

No line carries a password, key, token, one-time code, password hash,
clipboard content, terminal input or output, or file content. Server values
are written only as hosts, so a credential in a server setting never
reaches a line.

"Written" means written and synced to the disk. Whether the Wazuh agent
read it is not known to the app.

## Where

| System | Path | Owner and rights |
|---|---|---|
| Windows | `C:\Program Files\NeoDesk Audit\device-audit.json` (the 64-bit Program Files) | Owner Administrators; a protected list: SYSTEM and Administrators, nobody else. |
| macOS | `/Library/Logs/NeoDesk Audit/device-audit.json` | root, folder 0750, file 0640. |
| Linux | `/var/lib/neodesk-audit/device-audit.json` | root, folder 0750, file 0640. |

The folder lives where only administrators can create anything. Before the
app creates or uses it, it checks the parent chain up to the root: every
folder owned by root (on Windows SYSTEM, Administrators or TrustedInstaller),
writable by nobody else (the `admin` group of macOS counts as
administrators), no link or reparse point. It makes a missing folder with
these rights in the call that creates it.

When the check fails, or what is at the path isn't a folder of the app's
with exactly these rights (another owner or mode, any other entry in the
list, a link, a file), the app writes nothing and changes nothing: it
doesn't move, repair, chmod or chown anything. It logs once
"audit file unavailable: <reason>" (`parent_writable`, `parent_owner`,
`parent_link`, `wrong_rights`, `wrong_owner`, `link`, `not_a_folder`,
`file_not_ours`, ...) and looks again every minute. Whoever put it there
removes it.

The app holds the folder open while it writes. On Linux and macOS every
file operation inside it goes through that handle and the app checks before
every batch that the path still names it; on Windows it holds the folder
without delete sharing, so nobody can rename or replace it. Files inside
must be the app's, regular, with a single link.

The file is rotated at 10 MB to `.1` and `.2` (three files), never twice
within five minutes. A rotation that fails is tried again a minute later;
meanwhile the file grows to 20 MB at most, and lines that don't fit whole
are counted as dropped. A line is written whole or not at all; half a line
left by a crash is ended with a line break before the next one. The file
never shrinks. Wazuh's agent opens files on Windows with delete sharing, so
the rename works there too.

The Wazuh agent's configuration (the path of the device's system):

```xml
<localfile>
  <log_format>json</log_format>
  <location>/var/lib/neodesk-audit/device-audit.json</location>
  <only-future-events>no</only-future-events>
</localfile>
```

## Who writes, and the limits

Only the privileged process of an installed client writes the file, and it
decides whether a line is written by reading the switch under the file's
lock:

- **Windows:** the NeoDesk service and the server process it starts, both
  LocalSystem.
- **Linux and macOS:** incoming sessions are handled by the session host,
  the app process in the signed-in person's session, which runs as that
  person. It hands each event to the root service over an audit channel of
  the service's own (frames of at most 64 KiB, one connection per session
  host, accepted only from the session host the service started), whatever
  its own copy of the switch says; the service decides. Changes of settings
  and the service's start and stop are written by the root service from its
  own state. When the session host's connection closes, the service ends the
  sessions it knew from it.
- **NeoDesk Headless:** its server process runs as root and writes itself.
- **A client that isn't installed** (run without installing, on any system,
  also as root or elevated) writes nothing and makes no folder. Its sessions
  and elevation requests leave no device trail; the NeoDesk server's own
  events cover what goes through the server.

What others can do to the trail:

| System or mode | Forge | Suppress or damage |
|---|---|---|
| Windows, installed | SYSTEM and Administrators. A remote peer only through what it claims about itself (ID, name). | A standard user can fill the disk; writes fail, and the lost events are counted and reported once writing works again. An administrator can put a wrong folder at the path: the app writes nothing and logs why until it is removed. |
| Windows, not installed | Nothing is written. | Nothing is written. |
| Linux and macOS, Desktop and Companion | Root. Session-host records are marked `observed_by: session_host`: the service can't check them. The signed-in person can't make the session host write other events (it refuses debuggers, `PR_SET_DUMPABLE` 0 and `PT_DENY_ATTACH`), and the audit channel takes no other process. | The signed-in person can end their own session host; its open sessions end with `session_host_stopped`, but events it hadn't handed over are lost without a count. A full disk, as on Windows. On macOS an administrator's folder at the path stops the file until it is removed. |
| Linux, Headless | Root. | A full disk. Events still queued when the process is killed. |
| Android and iOS | No device audit file. | No device audit file. |

Outgoing sessions from this device are not written.
