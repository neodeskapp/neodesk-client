import getpass
import hashlib
import os
import plistlib
import re
import shlex
import socket
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
MACOS_SOURCE = (REPOSITORY_ROOT / "src/platform/macos.rs").read_text(
    encoding="utf-8"
)
DAEMON_SCRIPT = (
    REPOSITORY_ROOT / "src/platform/privileges_scripts/update.scpt"
).read_text(encoding="utf-8")
MANUAL_SCRIPT = MACOS_SOURCE.split(
    'const PRIVILEGED_UPDATE_BODY: &str = r#"', 1
)[1].split('"#;', 1)[0]


DMG_TOOLS = MACOS_SOURCE.split('const PRIVILEGED_DMG_TOOLS: &str = r#"', 1)[1].split(
    '"#;', 1
)[0]
APP_NAME = "NeoDesk Desktop"
BUNDLE_ID = "sk.neode.neodesk.desktop"


def render_script(script, arguments, result="sh", macos_version=None):
    script = script.replace("ND_DMG_TOOLS", DMG_TOOLS).replace("RustDesk", APP_NAME)
    if macos_version is not None:
        # Choose the disk tool without requiring a runner for each OS version.
        script = script.replace("/usr/bin/sw_vers -productVersion", f"echo {macos_version}")
    if result == "sh":
        script = re.sub(r"do shell script sh with prompt .*", "return sh", script)
    else:
        script = script.split("  set sh to", 1)[0] + f"  return {result}\nend run\n"
    command = subprocess.check_output(
        ["osascript", "-e", script, *arguments], text=True, timeout=10,
    )
    return command


def write_bundle_id(app, bundle_id):
    if bundle_id is None:
        return
    info = app / "Contents/Info.plist"
    info.parent.mkdir(parents=True)
    info.write_bytes(plistlib.dumps({"CFBundleIdentifier": bundle_id}))


class MacosUpdateScriptTests(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "requires macOS AppleScript")
    def test_both_transactions_choose_the_disk_tool_for_the_running_macos(self):
        digest = "0" * 64
        transactions = (
            (MANUAL_SCRIPT, [APP_NAME, "0", "update.dmg", "test", "1", digest, BUNDLE_ID]),
            (DAEMON_SCRIPT, ["test", "0", "update.dmg", digest]),
        )
        for script, args in transactions:
            modern = render_script(script, args, macos_version="27.0")
            self.assertIn("/usr/sbin/diskutil image attach --readOnly", modern)
            self.assertIn("/usr/sbin/diskutil eject force", modern)
            legacy = render_script(script, args, macos_version="15.0")
            self.assertIn("/usr/bin/hdiutil attach -readonly", legacy)
            self.assertIn("/usr/bin/hdiutil detach", legacy)
            self.assertNotIn("/usr/sbin/diskutil", legacy)

    @unittest.skipUnless(sys.platform == "darwin", "requires macOS AppleScript")
    def test_daemon_update_rejects_stale_ipc_sockets(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            for check in ("check_service", "check_agent"):
                with self.subTest(check=check), socket.socket(
                    socket.AF_UNIX, socket.SOCK_STREAM
                ) as listener:
                    path = str(Path(directory) / check)
                    listener.bind(path)
                    listener.listen(1)
                    script = DAEMON_SCRIPT.replace("/tmp/neodesk-service/ipc_service", path)
                    script = script.replace("/tmp/neodesk-$uid/ipc", path)
                    command = render_script(script, ["test", "0", "", ""], check)
                    command = "launchctl() { echo 'state = running'; }; " + command
                    args = ["/bin/sh", "-c", command]
                    self.assertEqual(subprocess.call(args, timeout=10), 0)
                    listener.setblocking(False)
                    with self.assertRaises(BlockingIOError):
                        connection, _ = listener.accept()
                        connection.close()
                    listener.close()
                    self.assertNotEqual(subprocess.call(args, timeout=10), 0)

    @unittest.skipUnless(sys.platform == "darwin", "requires macOS AppleScript")
    def test_both_update_transactions(self):
        for transaction in ("manual", "launchd"):
            for scenario in (
                "success", "wrong_hash", "wrong_mount", "wrong_staged",
                "attach_failed", "eject_failed", "rollback",
            ):
                with self.subTest(transaction=transaction, scenario=scenario):
                    self.check_transaction(transaction, scenario)

    def check_transaction(self, transaction, scenario):
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            root = Path(directory)
            installed = root / "Applications" / (APP_NAME + ".app")
            verified = root / "verified"
            candidate = root / "candidate.app"
            dmg = root / "update file.dmg"
            trace = root / "calls"
            launch_agents = root / "Library" / "LaunchAgents"
            launch_agents.mkdir(parents=True)
            launch_daemons = root / "Library" / "LaunchDaemons"
            launch_daemons.mkdir()
            for plist in (
                launch_agents / "sk.neode.neodesk_server.plist",
                launch_daemons / "sk.neode.neodesk_service.plist",
            ):
                plist.write_text("original")
            write_bundle_id(installed, BUNDLE_ID)
            write_bundle_id(candidate, "example.other" if scenario == "wrong_mount" else BUNDLE_ID)
            (installed / "marker").write_text("original")
            (candidate / "marker").write_text("update")
            service = candidate / "Contents" / "MacOS" / "service"
            service.parent.mkdir()
            service.write_text("#!/bin/sh\nexit " + ("1" if scenario == "rollback" else "0") + "\n")
            service.chmod(0o755)
            dmg.write_bytes(b"fixture DMG")
            digest = hashlib.sha256(dmg.read_bytes()).hexdigest()
            if scenario == "wrong_hash":
                digest = "0" * 64

            def stub(name, command):
                path = root / name
                path.write_text("#!/bin/sh\nset -e\n" + command + "\n")
                path.chmod(0o755)
                return shlex.quote(str(path))

            def record(action):
                return f"echo {action} >> {shlex.quote(str(trace))}; "

            cp = shlex.quote(str(candidate))
            attach = stub("attach", record("attach")
                          + f'/bin/cp -R {cp} "$ND_TEST_MOUNT/{APP_NAME}.app"; '
                          + 'touch "$ND_TEST_MOUNT/.mounted"; '
                          + ("exit 1" if scenario == "attach_failed" else "exit 0"))
            eject = stub("eject", record("eject")
                         + ("exit 1" if scenario in ("attach_failed", "eject_failed")
                            else 'rm "$ND_TEST_MOUNT/.mounted"'))
            copy = stub("ditto", record("copy")
                        + '/usr/bin/ditto "$@"; '
                        + ('/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier example.other" '
                           '"$2/Contents/Info.plist"' if scenario == "wrong_staged" else "true"))
            cleanup_stat = stub("stat", 'if [ -e "$3/.mounted" ]; then echo 2; else echo 1; fi')
            no_op = stub("no-op", "true")
            chown = stub(
                "chown",
                'if [ "$3" = "$ND_TEST_INSTALLED" ]; then exit 1; fi'
                if transaction == "manual" and scenario == "rollback" else "true",
            )
            mktemp = stub("mktemp", f"mkdir {shlex.quote(str(verified))}; echo {shlex.quote(str(verified))}")

            if transaction == "manual":
                script = MANUAL_SCRIPT
                args = [APP_NAME, "0", str(dmg), getpass.getuser(), "1", digest, BUNDLE_ID]
            else:
                script = DAEMON_SCRIPT
                args = [getpass.getuser(), "0", str(dmg), digest]
            script = script.replace("/Applications/", str(installed.parent) + "/")
            script = script.replace("/Library/LaunchAgents/", str(launch_agents) + "/")
            script = script.replace("/Library/LaunchDaemons/", str(launch_daemons) + "/")
            command = render_script(script, args)
            # Replace only the effects that require root or a mounted volume.
            # Keep argument construction, validation, the trap and both swaps.
            command = re.sub(
                r'/usr/bin/hdiutil attach(?: -readonly -nobrowse -mountpoint "\$dmg_mount" "\$verified_dmg")',
                attach, command,
            )
            command = re.sub(
                r'/usr/sbin/diskutil image attach --readOnly --nobrowse --mountPoint "\$dmg_mount" "\$verified_dmg"',
                attach, command,
            )
            command = command.replace('/usr/bin/hdiutil detach "$dmg_mount" -force', eject)
            command = command.replace('/usr/sbin/diskutil eject force "$dmg_mount"', eject)
            for original, replacement in {
                "/usr/bin/mktemp": mktemp,
                "/usr/sbin/chown": no_op,
                "/usr/bin/ditto": copy,
                "/usr/bin/stat": cleanup_stat,
                "/usr/sbin/lsof": no_op,
                ' -S "/tmp/neodesk-$uid/ipc"': f' -e "{dmg}"',
            }.items():
                command = command.replace(original, replacement)
            command = re.sub(
                r" -S ['\"]?/tmp/neodesk-service/ipc_service['\"]?",
                f' -e "{dmg}"', command,
            )
            # Functions intercept commands without an absolute path.
            prefix = (
                f"chown() {{ {chown} \"$@\"; }}; "
                f"ditto() {{ {copy} \"$@\"; }}; "
                "xattr() { true; }; pgrep() { return 1; }; "
                "sleep() { /bin/sleep 0.05; }; launchctl() { echo 'state = running'; }; "
            )
            result = subprocess.run(
                ["/bin/sh", "-c", prefix + command],
                env={**os.environ, "ND_TEST_MOUNT": str(verified / "mount"),
                     "ND_TEST_INSTALLED": str(installed)},
                text=True, capture_output=True, timeout=10,
            )
            steps = trace.read_text().splitlines() if trace.exists() else []
            expected = {
                "success": ["attach", "copy", "eject", "copy"],
                "wrong_hash": [],
                "wrong_mount": ["attach", "eject"],
                "wrong_staged": ["attach", "copy", "eject"],
                "attach_failed": ["attach", "eject"],
                "eject_failed": ["attach", "copy", "eject", "eject"],
                "rollback": ["attach", "copy", "eject", "copy"],
            }
            self.assertEqual(steps, expected[scenario], result.stderr)
            if scenario == "success":
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual((installed / "marker").read_text(), "update")
            else:
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual((installed / "marker").read_text(), "original")
            if scenario in ("attach_failed", "eject_failed"):
                self.assertTrue((verified / "mount" / ".mounted").exists())
                self.assertIn(str(verified / "mount"), result.stderr)
            else:
                self.assertFalse(verified.exists())


if __name__ == "__main__":
    unittest.main()
