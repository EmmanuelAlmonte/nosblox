#!/usr/bin/env python3
"""Merge local and SSH nosblox diagnostics (docs/design/diagnostics.md 7).

Runs `nosblox diag export` on the requested hosts, merges every record
by `ts`, prints one line per record:

    ts host comp lvl ev corr key=value ...

and writes the merged JSON Lines to --out (default: diag-trace-<UTC time>.jsonl in
the current folder). Python 3 standard library only.

    python diag-trace.py --since 30m
    python diag-trace.py --since 2h --corr 8bbff5a5c0de4e0f9a1b2c3d4e5f6071
    python diag-trace.py --hosts local,other-mac --grep switch.,session.

A host that cannot be reached is reported on stderr and the merge goes on.
"""

import argparse
import base64
import datetime
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path, PureWindowsPath

LOCAL_CHECKOUT = Path(__file__).resolve().parents[3]
CLI_NAME = "nosblox.exe" if os.name == "nt" else "nosblox"
# Envelope keys: printed in the fixed columns, not again as key=value.
ENVELOPE = ("ts", "host", "comp", "lvl", "ev", "corr", "pid", "seq")
TIMEOUT_S = 120


def export_args(args):
    out = ["diag", "export"]
    for flag, value in (("--since", args.since), ("--corr", args.corr), ("--grep", args.grep)):
        if value:
            out += [flag, value]
    return out


def run_local(args):
    catalog = Path(args.catalog or os.environ.get("NOSBLOX_CATALOG_DIR") or LOCAL_CHECKOUT)
    target = Path(os.environ.get("CARGO_TARGET_DIR") or catalog / "target")
    built = target / "debug" / CLI_NAME
    exe = args.exe or os.environ.get("NOSBLOX_CLI") or (built if built.is_file() else shutil.which(CLI_NAME) or built)
    # A relative path is taken from the current folder (Windows would search PATH).
    if os.path.exists(exe):
        exe = os.path.abspath(exe)
    env = dict(os.environ)
    env["NOSBLOX_CATALOG_DIR"] = str(catalog.resolve())
    command = [exe]
    if args.data_dir:
        command += ["--data-dir", args.data_dir]
    command += export_args(args)
    return subprocess.run(command, env=env, capture_output=True, timeout=TIMEOUT_S)


def remote_command(settings, args):
    arguments = export_args(args)
    if settings.get("data_dir"):
        arguments[0:0] = ["--data-dir", settings["data_dir"]]
    if settings.get("platform") == "windows":
        catalog = settings.get("catalog")
        if not catalog or not PureWindowsPath(catalog).is_absolute():
            raise ValueError("a Windows SSH source needs its absolute catalog path")
        exe = settings.get("exe") or str(PureWindowsPath(catalog, "target", "debug", "nosblox.exe"))
        def literal(value):
            return "'" + value.replace("'", "''") + "'"
        command = (f"$env:NOSBLOX_CATALOG_DIR={literal(catalog)}; & {literal(exe)} "
                   + " ".join(map(literal, arguments)) + "; exit $LASTEXITCODE")
        encoded = base64.b64encode(command.encode("utf-16-le")).decode("ascii")
        return f"powershell.exe -NoProfile -NonInteractive -EncodedCommand {encoded}"

    # Quote literal overrides. Expand the remote account's home for the default.
    configured = settings.get("catalog")
    catalog = shlex.quote(configured) if configured else '"$HOME/dev/nosblox"'
    exe = shlex.quote(settings["exe"]) if settings.get("exe") else f'{catalog}/target/debug/nosblox'
    return f'NOSBLOX_CATALOG_DIR={catalog} {exe} {shlex.join(arguments)}'


def run_remote(host, args):
    remote = remote_command(args.sources.get(host, {}), args)
    command = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "--", host, remote]
    return subprocess.run(command, capture_output=True, timeout=TIMEOUT_S)


def collect(host, args):
    """The records `diag export` printed on `host`; [] (with a warning) on failure."""
    try:
        done = run_local(args) if host == "local" else run_remote(host, args)
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        print(f"diag-trace: {host}: {error}", file=sys.stderr)
        return []
    if done.returncode != 0:
        reason = done.stderr.decode("utf-8", "replace").strip().splitlines()
        print(
            f"diag-trace: {host}: exit {done.returncode}: {reason[0] if reason else ''}",
            file=sys.stderr,
        )
        return []
    records = []
    for line in done.stdout.decode("utf-8", "replace").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            record = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(record, dict):
            record.setdefault("host", host)
            records.append(record)
    return records


def sort_key(record):
    def number(key):
        value = record.get(key)
        return value if isinstance(value, int) else 0

    return (
        str(record.get("ts", "")),
        str(record.get("host", "")),
        str(record.get("comp", "")),
        number("pid"),
        number("seq"),
    )


def text(value):
    if isinstance(value, str):
        return value if value and not any(c.isspace() for c in value) else json.dumps(value)
    return json.dumps(value, separators=(",", ":"))


def line_of(record):
    columns = [
        str(record.get(key, "-") or "-") for key in ("ts", "host", "comp", "lvl", "ev", "corr")
    ]
    extras = [f"{key}={text(value)}" for key, value in record.items() if key not in ENVELOPE]
    return " ".join(columns + extras)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--since", help="RFC 3339 time or span back from now (30m, 2h)")
    parser.add_argument("--corr", help="invite ID, session ID or op to follow")
    parser.add_argument("--grep", help="event prefix(es), comma-separated (switch.,session.)")
    parser.add_argument(
        "--hosts",
        default="local",
        help="comma-separated local and SSH host names (default: local)",
    )
    parser.add_argument("--host-config", type=Path, help="JSON object of settings keyed by SSH host")
    parser.add_argument("--out", help="merged JSON Lines file to write")
    parser.add_argument("--exe", help="local nosblox CLI (default: checkout build or PATH)")
    parser.add_argument("--catalog", help="local catalog (default: this checkout)")
    parser.add_argument("--data-dir", help="local nosblox data folder (default: its own)")
    args = parser.parse_args(argv)
    args.sources = {}
    if args.host_config:
        try:
            args.sources = json.loads(args.host_config.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            parser.error(str(error))
        keys = {"platform", "catalog", "exe", "data_dir"}
        if not isinstance(args.sources, dict) or any(
            not isinstance(settings, dict) or settings.keys() - keys
            or not all(isinstance(value, str) for value in settings.values())
            or settings.get("platform", "posix") not in {"posix", "windows"}
            for settings in args.sources.values()
        ):
            parser.error("expected host objects with string platform, catalog, exe and data_dir settings")

    merged = []
    for host in [h.strip() for h in args.hosts.split(",") if h.strip()]:
        records = collect(host, args)
        print(f"diag-trace: {host}: {len(records)} records", file=sys.stderr)
        merged.extend(records)
    merged.sort(key=sort_key)

    out = args.out or datetime.datetime.now(datetime.timezone.utc).strftime(
        "diag-trace-%Y%m%dT%H%M%SZ.jsonl"
    )
    with open(out, "w", encoding="utf-8", newline="\n") as handle:
        for record in merged:
            handle.write(json.dumps(record, ensure_ascii=False, separators=(",", ":")) + "\n")
    stdout = sys.stdout
    if hasattr(stdout, "reconfigure"):
        stdout.reconfigure(encoding="utf-8", errors="replace")
    for record in merged:
        print(line_of(record))
    print(f"diag-trace: {len(merged)} records written to {out}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
