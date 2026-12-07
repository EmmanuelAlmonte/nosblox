"""Source-safe portability checks for the diagnostic merger."""

import argparse
import base64
import importlib.util
import json
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("trace", Path(__file__).with_name("diag-trace.py"))
trace = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trace)


class TraceTests(unittest.TestCase):
    def test_local_defaults_to_checkout_and_respects_a_shared_target(self):
        with tempfile.TemporaryDirectory(prefix="diag trace ") as work:
            target = Path(work) / "target"
            exe = target / "debug" / trace.CLI_NAME
            exe.parent.mkdir(parents=True)
            exe.touch()
            args = argparse.Namespace(exe=None, catalog=None, data_dir=work,
                                      since="30m", corr=None, grep="switch.")
            with patch.dict(os.environ, {"CARGO_TARGET_DIR": str(target)}, clear=True), patch.object(subprocess, "run") as run:
                trace.run_local(args)
            command = run.call_args.args[0]
            self.assertEqual(Path(command[0]).resolve(), exe.resolve())
            self.assertEqual(command[1:], ["--data-dir", work, "diag", "export", "--since", "30m", "--grep", "switch."])
            self.assertEqual(run.call_args.kwargs["env"]["NOSBLOX_CATALOG_DIR"], str(trace.LOCAL_CHECKOUT))

    def test_remote_shells_keep_paths_and_arguments_whole(self):
        args = argparse.Namespace(since=None, corr="fixture with a space", grep=None)
        posix = trace.remote_command({"catalog": "/path with space/nosblox"}, args)
        self.assertEqual(shlex.split(posix), ["NOSBLOX_CATALOG_DIR=/path with space/nosblox",
                         "/path with space/nosblox/target/debug/nosblox", "diag", "export", "--corr", args.corr])
        self.assertIn('"$HOME/dev/nosblox"/target/debug/nosblox', trace.remote_command({}, args))
        win = trace.remote_command({"platform": "windows", "catalog": r"D:\A B\Project's checkout"}, args)
        script = base64.b64decode(win.split()[-1]).decode("utf-16-le")
        self.assertIn(r"D:\A B\Project''s checkout\target\debug\nosblox.exe", script)
        self.assertIn("'fixture with a space'", script)

    def test_merges_explicit_hosts_in_timestamp_order(self):
        with tempfile.TemporaryDirectory() as work:
            out = Path(work) / "trace.jsonl"
            with patch.object(trace, "collect", side_effect=[[{"ts": "2", "ev": "local"}], [{"ts": "1", "ev": "remote"}]]):
                self.assertEqual(trace.main(["--hosts", "local,fixture", "--out", str(out)]), 0)
            self.assertEqual([json.loads(line)["ev"] for line in out.read_text().splitlines()], ["remote", "local"])


if __name__ == "__main__":
    unittest.main()
