"""Set up one real, interactive BO2Rust match from Windows PC 1."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import datetime
import inspect
import ipaddress
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time


PIN = "f443a9e8ab88746ebd1ef143594d020a846de08e"
SSH = ["ssh", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
       "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=10", "-o", "ServerAliveCountMax=2"]


def machine_action(action):
    """Runs on PC 1 and, over SSH, in each Mac owner's account."""
    import json
    import os
    from pathlib import Path
    import re
    import sys
    import time
    import uuid

    data = (
        Path(os.environ["LOCALAPPDATA"])
        if sys.platform == "win32"
        else Path.home() / "Library" / "Application Support"
    ) / "nosblox"
    operation = action["op"]
    if operation == "probe" and sys.platform == "darwin":
        import ctypes
        import plistlib
        import subprocess

        registry = plistlib.loads(subprocess.check_output([
            "/usr/sbin/ioreg", "-a", "-n", "Root", "-d", "1",
        ], timeout=5))
        roots = registry if isinstance(registry, list) else [registry]
        if any(session.get("CGSSessionScreenIsLocked")
               for root in roots for session in root.get("IOConsoleUsers", [])
               if session.get("kCGSSessionOnConsoleKey")):
            raise RuntimeError("Unlock the macOS desktop before the live playtest")

        graphics = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        graphics.CGMainDisplayID.restype = ctypes.c_uint32
        graphics.CGDisplayIsActive.argtypes = [ctypes.c_uint32]
        graphics.CGDisplayIsAsleep.argtypes = [ctypes.c_uint32]
        display = graphics.CGMainDisplayID()
        if not graphics.CGDisplayIsActive(display) or graphics.CGDisplayIsAsleep(display):
            raise RuntimeError("Wake the display before the live playtest")
    if operation in ("probe", "host", "guest"):
        directory = data / "desktop" / "playtest"
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        request_id = uuid.uuid4().hex
        request = directory / "request.json"
        temp = directory / f"request-{request_id}.tmp"
        result = directory / f"result-{request_id}.json"
        payload = {"id": request_id, "expires": int(time.time()) + 60, "action": action}
        try:
            # Publish only complete requests, and never replace another run's request.
            with temp.open("x", encoding="utf-8") as out:
                json.dump(payload, out)
            os.link(temp, request)
            # Checking the approved runtime on disk can outlast the usual
            # short readiness probe when a machine is under build load.
            deadline = time.monotonic() + (60 if operation == "probe" else 235)
            while time.monotonic() < deadline:
                if result.is_file():
                    report = json.loads(result.read_text(encoding="utf-8"))
                    if not report["ok"]:
                        raise RuntimeError(f"{operation}: {report['code']}")
                    return report["data"]
                time.sleep(0.4)
            raise RuntimeError(f"{operation}: launcher did not respond")
        finally:
            # Remove a request only if the app has not consumed this exact file.
            try:
                if os.path.samefile(request, temp):
                    request.unlink(missing_ok=True)
            except FileNotFoundError:
                pass
            temp.unlink(missing_ok=True)
            result.unlink(missing_ok=True)

    session_id = action["session"]
    if not re.fullmatch(r"[0-9-]{1,80}", session_id):
        raise RuntimeError("Invalid session ID")
    folder = data / "ports" / "bo2rust" / "sessions" / session_id

    def read(name):
        try:
            return json.loads((folder / name).read_text(encoding="utf-8"))
        except (FileNotFoundError, json.JSONDecodeError):
            return {}

    try:
        pointer = json.loads((folder.parent.parent / "current-session.json").read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError):
        pointer = {}
    running = (
        pointer.get("id") == session_id
        and read("session-view.json").get("presence", {}).get("running") is True
        and read("state.json").get("phase") == "ready"
    )
    connection = read("control/current.json")
    lobby = read("lobby-state.json") if action["host"] else {}
    if operation == "start":
        if not running or lobby.get("phase") != "lobby" or sorted(
            player["seat"] for player in lobby.get("players", [])
        ) != action["seats"]:
            raise RuntimeError("Host roster changed before Start")
        if lobby.get("host") != connection.get("player"):
            raise RuntimeError("PC 1 no longer owns Start")
        (folder / "playtest-start.marker").touch(exist_ok=False)
        return {}

    seat = connection.get("player")
    spawned = False
    rendered = False
    capture = folder / "playtest-captured.marker"
    witness = folder / "playtest-captured-2.marker"
    if running and witness.is_file() and seat:
        log = folder / "logs" / "client-lobby-host-1.stdout.log"
        try:
            with log.open("rb") as stream:
                stream.seek(max(0, log.stat().st_size - 256 * 1024))
                tail = stream.read().splitlines()
        except FileNotFoundError:
            tail = []
        spawn = f"CLIENT_FRONTEND_MATCH_SPAWNED player={seat} match=2 mode={action['mode']}".encode()
        frame_report = re.compile(
            rb"CLIENT_FRONTEND_CAPTURED player=" + str(seat).encode() + rb" frames=([0-9]{1,10})"
        )
        spawned = spawn in tail
        rendered = spawned and capture.is_file() and any(
            int(report[1]) >= 30 for line in tail if (report := frame_report.fullmatch(line))
        )
    return {"seat": seat, "server": connection.get("server"), "state": connection.get("state"),
            "lobby": lobby, "spawned": spawned, "rendered": rendered}


def call(machine, action):
    try:
        if machine is None:
            return machine_action(action)
        worker = inspect.getsource(machine_action) + """
import json
import sys
try:
    print(json.dumps(machine_action(json.load(sys.stdin))))
except (OSError, ValueError, RuntimeError) as err:
    sys.exit(str(err))
"""
        command = shlex.join(["/usr/bin/python3", "-c", worker])
        result = subprocess.run(
            [*SSH, machine, command],
            input=json.dumps(action), capture_output=True, encoding="utf-8", timeout=250,
            check=False,
        )
        if result.returncode:
            raise RuntimeError(result.stderr.strip() or f"SSH exited {result.returncode}")
        return json.loads(result.stdout)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as err:
        raise RuntimeError(f"{machine or 'PC 1'}: {err}") from err


def hold_display_awake(stack, machine):
    # EOF on the SSH pipe stops cat and releases the scoped display assertion.
    command = "/usr/bin/caffeinate -d /bin/sh -c 'echo ready; exec /bin/cat'"
    process = stack.enter_context(subprocess.Popen(
        [*SSH, machine, command], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
    ))
    if process.stdout.readline().strip() != "ready":
        raise RuntimeError(f"{machine}: could not hold the display awake for the playtest")


def firewall(since):
    script = Path(__file__).resolve().parents[1] / "apps/desktop/scripts/firewall-path-check.ps1"
    result = subprocess.run(
        ["pwsh.exe", "-NoProfile", "-File", str(script), "-Since", since, "-Json"],
        capture_output=True, encoding="utf-8", timeout=50, check=False,
    )
    try:
        report = json.loads(result.stdout)
    except ValueError as err:
        detail = result.stderr.strip().splitlines()
        reason = detail[0] if detail else f"PowerShell exited {result.returncode}"
        raise RuntimeError(f"Windows firewall check could not read the rule report: {reason}") from err
    if result.returncode or report["Failures"] or report["Warnings"] or report["Events"]:
        raise RuntimeError("Windows firewall check needs the approved path and zero rule changes")
    print("Windows firewall check passed (zero rule changes).", flush=True)


def spawn_handoff(clients, seats, server):
    if len(clients) != 3 or len(seats) != 3 or len(set(seats)) != 3:
        return False
    lobby = clients[0]["lobby"]
    return (
        lobby.get("phase") == "match"
        and sorted(seats) == sorted(player["seat"] for player in lobby.get("players", []))
        and [client["state"] for client in clients] == ["own", "remote", "remote"]
        and all(
            client["spawned"] and client["rendered"] and client["seat"] == seat and client["server"] == server
            for client, seat in zip(clients, seats)
        )
    )


def run(args):
    machines = [None, args.mac_pro, args.mac_air]
    mode_code, mode_label = {
        "domination": ("dom", "Domination"),
        "free-for-all": ("dm", "Free-for-All"),
    }[args.mode]
    with ThreadPoolExecutor(max_workers=3) as pool:
        profiles = list(pool.map(lambda host: call(host, {"op": "probe"}), machines))
        keys = [profile["owner"] for profile in profiles]
        if len(set(keys)) != 3:
            raise RuntimeError("Each machine must have its own test identity")
        for host, profile in zip(machines, profiles):
            if not profile["approved"] or profile["rev"] != PIN:
                raise RuntimeError(f"{host or 'PC 1'} needs the approved BO2Rust build")
            if profile["session"]["running"] and not args.preflight:
                raise RuntimeError(f"{host or 'PC 1'} has a game already open")
        print("Three launchers, identities and approved game builds verified.", flush=True)
        if args.preflight:
            return

        host = call(None, {
            "op": "host", "lan": args.lan_address, "recipients": keys[1:], "mode": args.mode,
        })
        server = host["launch"]["address"]
        print("PC 1 is hosting and sent two private Nosblox invitations.", flush=True)
        guests = list(pool.map(
            lambda pair: call(pair[0], {"op": "guest", "host": keys[0], "invite": pair[1]}),
            zip(machines[1:], host["invites"]),
        ))
        if any(guest["joined"]["state"] != "admitted" or guest["joined"]["server"] != server
               for guest in guests):
            raise RuntimeError("The Macs did not join PC 1's lobby")
        sessions = [item["launch"]["sessionId"] for item in [host, *guests]]

        def observe():
            return list(pool.map(lambda job: call(
                job[0], {
                    "op": "observe", "session": job[1], "host": job[0] is None, "mode": mode_code,
                },
            ), zip(machines, sessions)))

        seats = []
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            clients = observe()
            seats = [client["seat"] for client in clients]
            lobby = clients[0]["lobby"]
            if (all(seats) and len(set(seats)) == 3
                    and all(client["server"] == server for client in clients)
                    and [client["state"] for client in clients] == ["own", "remote", "remote"]
                    and sorted(seats) == sorted(p["seat"] for p in lobby.get("players", []))):
                break
            time.sleep(1)
        else:
            raise RuntimeError("The host roster did not confirm the three expected clients")

        call(None, {"op": "start", "session": sessions[0], "host": True, "seats": sorted(seats)})
        print(f"All three joined the same lobby. Starting {mode_label}.", flush=True)
        deadline = time.monotonic() + 110
        while time.monotonic() < deadline:
            clients = observe()
            if spawn_handoff(clients, seats, server):
                print(f"All three spawned and rendered gameplay (PC 1 seat {seats[0]}, "
                      f"Pro {seats[1]}, Air {seats[2]}). The controls are yours.", flush=True)
                return
            time.sleep(1)
        reasons = []
        for name, client in zip(("PC 1", "Pro", "Air"), clients):
            if not client["spawned"]:
                reasons.append(f"{name} missing live spawn evidence")
            elif not client["rendered"]:
                reasons.append(f"{name} spawned without evidence of 30 presented frames")
        reason = "; ".join(reasons) or "Match roster changed"
        raise RuntimeError("Spawn handoff was not verified. " + reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mac-pro", required=True, help="Existing SSH host alias")
    parser.add_argument("--mac-air", required=True, help="Existing SSH host alias")
    parser.add_argument("--lan-address", required=True, help="PC 1's private LAN IPv4 address")
    parser.add_argument("--mode", choices=("domination", "free-for-all"), default="domination",
                        help="Match mode (default: domination)")
    parser.add_argument("--preflight", action="store_true", help="Check setup without launching")
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("Run this workflow on Windows PC 1")
    for host in (args.mac_pro, args.mac_air):
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", host):
            parser.error("Use an existing SSH host alias")
    try:
        local = ipaddress.IPv4Address(args.lan_address)
    except ipaddress.AddressValueError:
        parser.error("Enter PC 1's LAN IPv4 address")
    if not any(local in ipaddress.IPv4Network(net)
               for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")):
        parser.error("PC 1's LAN address must be private")
    since = datetime.datetime.now().isoformat(timespec="seconds")
    try:
        firewall(since)
        try:
            with ExitStack() as displays:
                if not args.preflight:
                    for host in (args.mac_pro, args.mac_air):
                        hold_display_awake(displays, host)
                run(args)
        finally:
            firewall(since)
    except (RuntimeError, subprocess.SubprocessError) as err:
        sys.exit(str(err))


if __name__ == "__main__":
    main()
