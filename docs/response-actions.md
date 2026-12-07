# Device response actions on the client

How the NeoDesk client carries out the response actions a NeoDesk server
sends: end sessions, lock the screen, message the user, block new
sessions, isolate from the network, and the heartbeat nudge. The wire
format is the server's (WIRE-RESPONSE.md, version 5); this page says what
the client does with it and where. The code is in `src/response/`.

## Where it runs

Everything runs in the device's server process, the one that seals the
heartbeat and opens the sealed answer:

| Build | Server process | Lists |
|---|---|---|
| Windows Desktop and the installed Companion | the service's, as LocalSystem in the signed-in person's session | all six |
| Linux Headless | root | nudge, end sessions, block, lock, isolate |
| Linux Desktop | the signed-in person's (root at the sign-in screen) | nudge, end sessions, block; lock while it runs as root |
| macOS Desktop and Companion | the signed-in person's | nudge, end sessions, block |
| An incoming-only app that isn't the installed Companion | the person's | nudge only |

Isolation on Linux is listed only by Headless: on Linux Desktop the
server process changes between root and the person when someone signs in,
and the person's process could neither keep nor lift root's rules. macOS
isolation (a pf anchor of the root service) and the message window outside
Windows aren't built yet: the rules for pf are written and tested as text
(`rules.rs`), but the root service doesn't take the sealed answer.

The capabilities are `heartbeat_nudge_v1`, `response_end_sessions_v1`,
`response_block_sessions_v1`, `response_lock_screen_v1`,
`response_message_v1` and `response_isolate_v1`.

## The nudge

The ID server sends `NdHeartbeatNow` (`RendezvousMessage` member 1001).
Over UDP the client takes it only from the ID server's address; over TCP
and WebSocket on its own connection. It wakes the heartbeat loop, which
sends a sealed heartbeat with telemetry at once. At most one nudged
heartbeat goes per 5 seconds; a nudge inside that gap is remembered and
answered when it ends. Results of response actions go out with the next
heartbeat as soon as they are ready, at most 3 seconds later.

## One-shot commands

`response.end_sessions`, `response.lock_screen` and `response.message`
come in `telemetry_commands` of the sealed answer only. The client checks,
in this order: `v`, the members and their limits, with no control or
format characters (Unicode Cf) in a message (`invalid_command`), the
device id (`wrong_device`), the key fingerprint (`wrong_key`) and the
expiry by the server's clock: `server_time` of the answer plus the time
since it arrived on the monotonic clock (`expired`). Each action runs once
per `action_id`: the ledger `<app>_response_actions.json` next to the
config (owner-only) keeps the result until the command's expiry plus 24
hours, and a command sent again gets that result.

- End sessions closes every incoming connection as the console's
  disconnect list does and waits up to 8 seconds for them to close. It
  reports the number and their kinds.
- Lock screen: Windows calls `LockWorkStation` in the signed-in session
  and checks that the session is locked; Linux runs
  `loginctl lock-session` for each graphical session logind knows.
- The message window (Windows): `WTSSendMessageW` from the service into
  the signed-in session, on top, with one OK button, the title and the
  text as plain text, "From your IT" with the organization's name above
  the text in the device's language, and the system's own OK label. It
  reports `running` when shown, `done` on OK, `timeout` after
  `wait_seconds`. A second message waits for the first; more than five
  waiting are refused `busy`. The window's close box counts as OK:
  Windows has no message box without one.

## Lasting state

`response_state` is read from every sealed answer and kept in
`<app>_response.json` next to the config (owner-only). The rules of the
wire format's section 5 are in `state.rs` and tested there with a fake
clock and a fake firewall: newest revision wins, the isolation waits 10
minutes (monotonic clock) for a sealed answer that carries its revision
and rolls back with `server_unreachable` without one, a confirmed
isolation holds without the server, `until` counts from the server's
time, three sealed answers without a state over 5 minutes release with
`server_silent`. `response_report` goes into every verified heartbeat.

At the start of the server process the saved state goes back in force
before the rendezvous connections open, with the addresses saved, without
asking DNS. A restart inside the confirmation window starts the 10 minutes
anew; `until` counts from the saved end on the wall clock, since the
monotonic clock doesn't survive a restart.

### Block new sessions

While in force every new incoming session is refused at its login with
the reason `sessions_blocked`, the server's reason for the same refusal,
which the apps show as "Blocked by your IT"; direct and relayed. Running
sessions go on. Pause is locked as the servers are: only an administrator
of the device pauses while a state is in force, and the answer to a paused
heartbeat carries the state like any other heartbeat's.

### Isolation

Each platform's rules carry NeoDesk's own name, and the removal takes
exactly those:

- Linux: the nftables table `inet neodesk_isolation` (one transaction
  replaces it), else iptables chains `NEODESK_ISO_IN`, `NEODESK_ISO_OUT`,
  `NEODESK_ISO_FWD` with one jump each from INPUT, OUTPUT and FORWARD,
  IPv4 and IPv6. Forwarded traffic (containers, VMs) is dropped too.
- Windows: Windows Firewall block rules named `NeoDesk-isolation-<n>-<i>`.
  A block rule wins over every allow rule, so NeoDesk adds only block
  rules: everything to every address outside the allow list, and the
  allowed addresses on their other ports. Answers to the device's own
  connections pass as Windows Firewall tracks them. A new set goes in
  before the old one goes out. Windows Filtering Platform filters were
  the other choice; firewall rules can be listed, read and removed with
  the system's own tools by an administrator, and need no native code.
  When the Windows Firewall service doesn't run or a network profile is
  off (as when another product took over the firewall), the device
  refuses to isolate with `firewall_unavailable`.
- macOS (rules only): the pf anchor `com.apple/neodesk.isolation`, every
  rule `quick`, pf enabled with a reference of NeoDesk's own.

What stays open: loopback; DHCP (UDP 67/68, DHCPv6 546/547) and ICMPv6
neighbour discovery and router advertisements; DNS (UDP and TCP 53) to
the resolvers the system is configured with, read again every 15
seconds; each allowed address on its allowed ports. The allow list gets
the device's own API, ID and relay servers and the manager of the Wazuh
agent NeoDesk installed on top, with the ports of the same role. A `null` list (an isolation the server took over from the device's report) keeps the list in force; with none in force the device doesn't isolate. Names
are resolved when the list is applied and every 5 minutes; addresses a
name no longer resolves to stay allowed until the next isolation. If the
server's own `api` or `signal` entries don't resolve, nothing is
isolated (`server_unresolved`). A failure while applying removes what was
added and reports `failed`: the device is never half isolated.

Connections opened before the isolation: on Linux their packets out are
dropped (the output chain allows only the allow list); on Windows a
connection Windows Firewall already let through keeps going.

While isolated the client takes sessions through the relay only, and the
home window and the Companion show "Isolated by your IT" with the
organization's name and the end time (option `nd-isolation-note`).

### The local way out

An administrator of the device releases the block and the isolation:

```sh
neodesk --release-response            # Linux and macOS as root, Windows elevated
```

The server process does it and reports `released_by: local_admin` with
its next heartbeat; on Linux and macOS the command releases the rules
itself when the service doesn't run. The uninstallers' `--lift-resource-rules`
removes the rules too, and an administrator's `--import-config` releases
first. While a block or an isolation is in force the device's API, ID and
relay servers change only through an administrator of the device (the
window's settings, a server's strategy and a policy can't change them),
and such a change releases both first.
