#!/usr/bin/env python3
"""Merge nosblox diagnostics from PC 1 and both Macs (docs/design/diagnostics.md 7).

Runs `nosblox diag export` on this PC and over SSH on each Mac, merges every record
by `ts`, prints one line per record:

    ts host comp lvl ev corr key=value ...

and writes the merged JSON Lines to --out (default: diag-trace-<UTC time>.jsonl in
the current folder). Python 3 standard library only.

    python diag-trace.py --since 30m
    python diag-trace.py --since 2h --corr 8bbff5a5c0de4e0f9a1b2c3d4e5f6071
    python diag-trace.py --hosts local --grep switch.,session.

A host that cannot be reached is reported on stderr and the merge goes on.
"""

import argparse
import datetime
import json
import os
import shlex
import subprocess
import sys

# This PC's build and catalog (the lx7 three-machine test checkout).
LOCAL_CHECKOUT = r"C:\Users\emman\Documents\EmmaWorkShop\nosblox-dee5496"
LOCAL_EXE = os.path.join(LOCAL_CHECKOUT, "target", "debug", "nosblox.exe")
# The Macs: the CLI of their shared target folder, the catalog of their checkout.
REMOTE_EXE = "$HOME/dev/nosblox-target/debug/nosblox"
REMOTE_CATALOG = "$HOME/dev/nosblox"
DEFAULT_HOSTS = "local,mac8gb,nosblox-mac"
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
    exe = args.exe or LOCAL_EXE
    # A relative path is taken from the current folder (Windows would search PATH).
    if os.path.exists(exe):
        exe = os.path.abspath(exe)
    env = dict(os.environ)
    env["NOSBLOX_CATALOG_DIR"] = args.catalog or LOCAL_CHECKOUT
    command = [exe]
    if args.data_dir:
        command += ["--data-dir", args.data_dir]
    command += export_args(args)
    return subprocess.run(command, env=env, capture_output=True, timeout=TIMEOUT_S)


def run_remote(host, args):
    # $HOME expands on the Mac; every other word is quoted for its shell.
    words = " ".join(shlex.quote(word) for word in export_args(args))
    remote = f'NOSBLOX_CATALOG_DIR="{REMOTE_CATALOG}" "{REMOTE_EXE}" {words}'
    command = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", host, remote]
    return subprocess.run(command, capture_output=True, timeout=TIMEOUT_S)


def collect(host, args):
    """The records `diag export` printed on `host`; [] (with a warning) on failure."""
    try:
        done = run_local(args) if host == "local" else run_remote(host, args)
    except (OSError, subprocess.TimeoutExpired) as error:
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
        default=DEFAULT_HOSTS,
        help=f"comma-separated: local and SSH host names (default {DEFAULT_HOSTS})",
    )
    parser.add_argument("--out", help="merged JSON Lines file to write")
    parser.add_argument("--exe", help=f"this PC's nosblox CLI (default {LOCAL_EXE})")
    parser.add_argument("--catalog", help="this PC's NOSBLOX_CATALOG_DIR")
    parser.add_argument("--data-dir", help="this PC's nosblox data folder (default: its own)")
    args = parser.parse_args(argv)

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
