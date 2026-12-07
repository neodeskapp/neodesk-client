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
| Windows Desktop, the installed Companion, Windows Headless | the service's, as LocalSystem | all six |
| Linux Headless | root | nudge, end sessions, block, lock, isolate (with working nftables) |
| Linux Desktop | the signed-in person's (root at the sign-in screen) | nudge, end sessions; lock while it runs as root |
| macOS Desktop and Companion | the signed-in person's | nudge, end sessions |
| An incoming-only app that isn't the installed Companion | the person's | nudge only |

A lasting state (block, isolation) is taken only where the privileged
process owns it. On Linux and macOS desktops the server process runs as the
signed-in person, who could edit the state file, the servers and the
ledger, and it changes between root and the person when someone signs in:
they list neither the block nor the isolation, and the server blocks on its
side alone and says so. macOS isolation (a pf anchor of the root service)
and the message window outside Windows aren't built yet: the rules for pf
are written and tested as text (`rules.rs`), but the root service doesn't
take the sealed answer.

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
- Lock screen: every signed-in session. Windows locks each session
  someone is signed in to (`LockWorkStation` in its own session, the
  system's `rundll32 user32.dll,LockWorkStation` started in the others)
  and checks each is locked; Linux runs `loginctl lock-session` for each
  graphical session and reads logind's `LockedHint` afterwards. The result
  is `done` only when every session is locked, else `failed` with how many
  were.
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
asking DNS. Rules the firewall kept (Windows keeps them over a reboot; on
Linux the boot unit loaded them) stay as they are. When the rules can't go
back yet (the firewall service not up, a failed call), the device tries
again at every tick for five minutes and reports not isolated meanwhile;
only then it gives the isolation up and reports `failed`. A restart inside
the confirmation window starts the 10 minutes anew; `until` counts from
the saved end on the wall clock, since the monotonic clock doesn't survive
a restart. Rules with no saved isolation behind them (a process stopped in
the middle of an isolation, before it saved the state) are removed once
after the start; the server sends the isolation again if it still stands.

A new revision that keeps a confirmed isolation stays confirmed, also when
the list changes: the device's own configured servers and the addresses
already allowed stay in the list, so a new list can't cut it off. When a
new revision fails to apply, the isolation in force goes back as it was;
if that fails too, the device is not isolated and reports so with the
failure's code. A revision that blocks and isolates, where the block took
effect and the isolation didn't, is reported `failed` with the isolation's
code. A command's expiry counts from when the answer arrived, also when a
lasting state of the same answer took its time.

### Block new sessions

While in force every new incoming session is refused at its login with
the reason `sessions_blocked`, the server's reason for the same refusal,
which the apps show as "Blocked by your IT"; direct and relayed, and again
when a login that waited for a second factor or the person's click would
be let in. Running sessions go on. Pause is locked as the servers are: only an administrator
of the device pauses while a state is in force, and the answer to a paused
heartbeat carries the state like any other heartbeat's.

### Isolation

Each platform's rules carry NeoDesk's own name, and the removal takes
exactly those:

- Linux: the nftables table `inet neodesk_isolation` (one transaction
  replaces it), IPv4 and IPv6. Its base chains come before other tables'
  at the same hooks and a drop there is final, so no rule another product
  adds lets traffic past it. Without working nftables Linux doesn't list
  the isolation (iptables isn't used: a rule inserted above a jump would
  pass it). Routed and NATed traffic of containers and VMs is dropped too;
  VMs on a plain bridge (without `br_netfilter`) and macvlan or ipvlan
  containers don't pass the forward hook and aren't covered.
  At boot: every apply also writes the rules to `/var/lib/neodesk/isolation.nft`
  (root only) and every release removes it; the oneshot unit
  `neodesk-isolation.service` (enabled by the Headless packages, ordered
  before `network-pre.target`) loads it before any interface comes up,
  and the service takes over once it runs.
- Windows: Windows Firewall block rules named `NeoDesk-isolation-<n>-<i>`
  in the group "NeoDesk isolation".
  A block rule wins over every allow rule, so NeoDesk adds only block
  rules: everything to every address outside the allow list; to the
  allowed addresses their other ports, the protocols other than TCP and
  UDP that carry traffic (IP-in-IP, GRE, ESP, AH, L2TP, SCTP and others,
  named one by one, since a rule can't say "every protocol but") and ICMP
  but the error messages path MTU discovery needs; inbound every new TCP
  and UDP connection except DHCP's answers, the same ICMP and protocols,
  and neighbour discovery from anywhere but the local link. DNS to a
  link-local IPv6 resolver the system is configured with stays open.
  Answers to the device's own connections pass as Windows Firewall tracks
  them. The rules are in the group "NeoDesk isolation"; one PowerShell
  process adds a set through the firewall's COM interface (fast enough
  for the whole set in a second or two), and a new set goes in before the
  old one goes out. After applying, the device checks that every rule
  is enabled in the active policy store; rules a policy keeps out of force
  (Group Policy or MDM with "Apply local firewall rules: No") are removed
  and the device refuses `firewall_unavailable`, as it does when such a
  policy is set before. Windows Filtering Platform filters were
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

Connections opened before the isolation are cut: on Linux their packets
out are dropped (the output chain allows only the allow list); on Windows
the firewall checks existing connections again against the new rules (the
harness opens a TCP connection to an outside address before isolating and
sees it carry nothing after; measured over IPv4, the runners have no
IPv6).

While isolated the client takes sessions through the relay only, and the
home window and the Companion show "Isolated by your IT" with the
organization's name and the end time (option `nd-isolation-note`).

### The local way out

An administrator of the device releases the block and the isolation:

```sh
neodesk --release-response            # Linux and macOS as root, Windows elevated
```

The server process does it, writes `client.response.released` to the
device audit file, and reports `released_by: local_admin` with its next
heartbeat; on Linux and macOS the command releases the rules
itself when the service doesn't run. The uninstallers' `--lift-resource-rules`
removes the rules too, and an administrator's `--import-config` releases
first. While a block or an isolation is in force the device's API, ID and
relay servers change only through an administrator of the device (the
window's settings, a server's strategy and a policy can't change them),
and such a change releases both first.
