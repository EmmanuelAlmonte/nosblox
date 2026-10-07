"""Offline synthetic counterexamples; no requests, tool installs or upstream execution."""
import copy
import io
import json
import os
from pathlib import Path
import stat
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

import malware_scan as malware
import port_scan as scan


class ScanTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="nosblox-port-scan-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)

    def file(self, name, data=b"synthetic"):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path

    def archive(self, names):
        path = self.root / "test.zip"
        with zipfile.ZipFile(path, "w") as handle:
            for name in names:
                handle.writestr(name, b"synthetic bytes")
        return path

    def response(self, digest="a" * 64, **stats):
        return {"data": {"id": digest, "attributes": {"sha256": digest,
                       "last_analysis_stats": stats or {"undetected": 60, "malicious": 0}}}}

    def test_draft_is_valid_and_unresolved_pin_blocks_readiness(self):
        value = scan.descriptor()
        scan.validate_descriptor(value)
        value["release"]["metadataSha256"] = "UNRESOLVED"
        with self.assertRaisesRegex(ValueError, "UNRESOLVED"):
            scan.validate_descriptor(value, ready=True)

    def test_descriptor_rejects_unknown_claim_and_shell_command(self):
        value = scan.descriptor()
        value["safe"] = True
        with self.assertRaises(ValueError):
            scan.validate_descriptor(value)
        value = scan.descriptor()
        value["build"]["command"] = ["cmd", "/c", "anything"]
        with self.assertRaises(ValueError):
            scan.validate_descriptor(value)

    def test_port_input_is_allowlisted(self):
        for value in ("../ports/skate", "main", "https://example.com", ""):
            with self.assertRaises(ValueError):
                scan.descriptor(value)

    def test_static_findings_have_paths_lines_and_counts(self):
        self.file("source/build.rs", b'unsafe { extern "C" {} }\nCommand::new("helper");\n')
        self.file("source/updater.py", b"import urllib.request\nos.replace(a,b)\nimport winreg\n")
        result = scan.static_report(self.root / "source")
        self.assertEqual(result["filesScanned"], 2)
        self.assertEqual(result["buildScripts"], ["build.rs"])
        for category in ("network", "process", "self_update", "registry_autorun", "unsafe", "ffi"):
            self.assertGreater(result["counts"][category], 0)
            self.assertIn("line", result["findings"][category][0])

    def test_socket_stage_contains_no_upstream_code_or_config(self):
        self.file("source/Cargo.toml", b'[workspace]\nmembers=["crates/a"]\n')
        self.file("source/Cargo.lock", b'version = 4\n')
        self.file("source/crates/a/Cargo.toml", b'[package]\nname="a"\nversion="1.0.0"\n')
        self.file("source/tools/requirements-setup.txt", b"pyinstaller==6.19.0\n")
        for name in ("build.rs", "socket.json", ".cargo/config.toml", "run.exe", "tools/setup.py", "package.json"):
            self.file("source/" + name, b"hostile input never executed")
        stage = self.root / "stage"
        stage.mkdir()
        records = scan.stage_socket(self.root / "source", stage)
        self.assertEqual({r["path"] for r in records}, {"Cargo.toml", "Cargo.lock", "crates/a/Cargo.toml", "tools/requirements.txt"})
        self.assertEqual(len(scan.files(stage)), 4)

    def test_socket_stage_rejects_dynamic_requirements(self):
        self.file("source/Cargo.lock", b'version = 4\n')
        self.file("source/tools/requirements-setup.txt", b"--extra-index-url https://example.com\n")
        stage = self.root / "stage"
        stage.mkdir()
        with self.assertRaisesRegex(ValueError, "exact"):
            scan.stage_socket(self.root / "source", stage)

    def test_socket_missing_secret_fails_before_any_subprocess(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(scan.subprocess, "run") as run:
            result = scan.socket(self.root, self.root)
        self.assertEqual(result["checks"]["socket"]["status"], "failed")
        self.assertIn("SOCKET_CLI_API_TOKEN", result["checks"]["socket"]["detail"])
        run.assert_not_called()

    def test_socket_structured_policy_report_and_redacted_diagnostics(self):
        self.file("source/Cargo.lock", b"version = 4\n")
        out = self.root / "out"
        out.mkdir()
        def command(argv, output, **kwargs):
            output.write_text('{"ok":true,"data":{"id":"synthetic"}}\n' +
                              '{"ok":true,"data":{"healthy":true,"alerts":{}}}\n')
            output.with_suffix(".stderr.txt").write_text("diagnostic synthetic-secret")
            self.assertEqual(argv[:3], ["socket", "scan", "create"])
            self.assertNotIn("--reach", argv)
            self.assertNotIn("--auto-manifest", argv)
            self.assertNotEqual(kwargs["cwd"], self.root / "source")
            return scan.check("passed", {"exitCode": 0})
        with patch.dict(os.environ, {"SOCKET_CLI_API_TOKEN": "synthetic-secret"}), \
             patch.object(scan, "pinned_head"), patch.object(scan, "run_check", side_effect=command):
            report = scan.socket(self.root / "source", out)
        self.assertEqual(report["checks"]["socket"]["status"], "passed")
        self.assertNotIn("synthetic-secret", (out / "socket.stderr.txt").read_text())
        self.assertEqual(len(json.loads((out / "socket.json").read_text())["documents"]), 2)

    def test_secret_scanner_output_is_redacted_before_evidence_is_written(self):
        output = self.root / "scanner.json"
        fake = SimpleNamespace(returncode=1, stdout='{"error":"synthetic-secret"}', stderr="synthetic-secret")
        with patch.object(scan.subprocess, "run", return_value=fake):
            result = scan.run_check(["socket", "scan"], output, redactions=("synthetic-secret",))
        self.assertEqual(result["status"], "failed")
        self.assertNotIn("synthetic-secret", output.read_text())
        self.assertNotIn("synthetic-secret", output.with_suffix(".stderr.txt").read_text())

    def test_source_parses_cargo_deny_stderr_and_audit_counts(self):
        self.file("source/Cargo.toml", b"[workspace]\nmembers=[]\n")
        self.file("source/Cargo.lock", b"version = 4\n")
        out = self.root / "out"
        out.mkdir()
        def command(argv, output, **kwargs):
            if argv[1] == "audit":
                scan.write_json(output, {"vulnerabilities": {"count": 0}, "warnings": {}})
                output.with_suffix(".stderr.txt").write_text("")
            else:
                output.write_text("")
                output.with_suffix(".stderr.txt").write_text('{"severity":"warning"}\n')
                self.assertIn("--locked", argv)
                self.assertIn(str(scan.ROOT / "deny.toml"), argv)
            return scan.check("passed", {"exitCode": 0})
        with patch.object(scan, "pinned_head"), patch.object(scan, "run_check", side_effect=command):
            report = scan.source(self.root / "source", out)
        self.assertEqual(report["checks"]["cargo-audit"]["counts"]["vulnerabilities"], 0)
        self.assertEqual(report["checks"]["cargo-deny"]["counts"]["diagnostics"], 1)
        self.assertEqual(report["checks"]["cargo-deny"]["status"], "passed")

    def test_defender_updates_signatures_and_detection_blocks(self):
        executable = self.file("program-files/Windows Defender/MpCmdRun.exe")
        calls = []
        def run(argv, **kwargs):
            calls.append(argv)
            return SimpleNamespace(returncode=0 if len(calls) == 1 else 2, stdout="synthetic", stderr="")
        with patch.dict(os.environ, {"ProgramFiles": str(self.root / "program-files"), "ProgramData": str(self.root / "program-data")}), \
             patch.object(malware.subprocess, "run", side_effect=run):
            report = malware.defender([self.root], self.root)
        self.assertEqual(calls[0], [str(executable), "-SignatureUpdate"])
        self.assertIn("-DisableRemediation", calls[1])
        self.assertEqual(report["status"], "failed")
        self.assertEqual(report["counts"]["failedScans"], 1)

    def test_upstream_release_matches_pinned_statement_not_just_mutable_checksum(self):
        program = b"synthetic exe"
        statement = {"schema": 1, "repository": "SK8-ENGINE/skate-3-rust-engine", "revision": scan.COMMIT,
                     "tag": "experimental", "build": 45, "files": {"skate3rust.exe": __import__("hashlib").sha256(program).hexdigest()}}
        metadata = json.dumps(statement).encode()
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w") as archive:
            archive.writestr("package/release.json", metadata)
            archive.writestr("package/skate3rust.exe", b"different exe")
        archive_bytes = buffer.getvalue()
        value = copy.deepcopy(scan.descriptor())
        value["release"]["metadataSha256"] = __import__("hashlib").sha256(metadata).hexdigest()
        value["release"]["zipBytes"] = len(archive_bytes)
        checksum = __import__("hashlib").sha256(archive_bytes).hexdigest() + "  " + value["release"]["zip"]
        def download(url, destination, maximum):
            data = metadata if destination.name.endswith(".json") else checksum.encode() if destination.name.endswith(".sha256") else archive_bytes
            destination.write_bytes(data)
            return len(data)
        with patch.object(malware, "descriptor", return_value=value), patch.object(malware, "download", side_effect=download):
            with self.assertRaisesRegex(ValueError, "program bytes"):
                malware.upstream_release(self.root)

    def test_zip_extracts_synthetic_files_and_hashes_every_member(self):
        records = malware.extract_zip(self.archive(["package/a.exe", "package/support/helper.txt"]), self.root / "extracted")
        self.assertEqual(len(records), 2)
        self.assertTrue(all(len(r["sha256"]) == 64 for r in records))

    def test_zip_rejects_traversal_ads_device_and_ambiguous_paths(self):
        for number, name in enumerate(("../outside.exe", "/absolute.exe", "C:/outside.exe", "a:stream", "NUL.exe", "x/CON", "a./x", "x\\evil", "a//b")):
            with self.subTest(name=name):
                archive = self.archive([name])
                # zipfile normalizes Windows separators when creating an archive;
                # restore the hostile on-disk name in both ZIP headers for this probe.
                if "\\" in name:
                    archive.write_bytes(archive.read_bytes().replace(name.replace("\\", "/").encode(), name.encode()))
                destination = self.root / f"extracted-{number}"
                with self.assertRaises(ValueError):
                    malware.extract_zip(archive, destination)
        self.assertFalse((self.root / "outside.exe").exists())

    def test_zip_rejects_case_collisions(self):
        with self.assertRaisesRegex(ValueError, "case-colliding"):
            malware.extract_zip(self.archive(["A.exe", "a.exe"]), self.root / "extracted")

    def test_zip_rejects_symlinks(self):
        path = self.root / "test.zip"
        with zipfile.ZipFile(path, "w") as handle:
            info = zipfile.ZipInfo("link")
            info.create_system = 3
            info.external_attr = (stat.S_IFLNK | 0o777) << 16
            handle.writestr(info, "../outside")
        with self.assertRaisesRegex(ValueError, "Link"):
            malware.extract_zip(path, self.root / "extracted")

    def test_zip_expansion_is_bounded_before_extracting(self):
        with patch.object(malware, "MAX_TREE", 2), self.assertRaisesRegex(ValueError, "budget"):
            malware.extract_zip(self.archive(["large.exe"]), self.root / "extracted")

    def test_virustotal_unknown_and_empty_analyses_are_not_passed(self):
        self.assertEqual(malware.vt_status(None, "a" * 64)[0], "not run")
        self.assertEqual(malware.vt_status(self.response(undetected=0), "a" * 64)[0], "not run")

    def test_virustotal_flags_and_wrong_identity_block(self):
        self.assertEqual(malware.vt_status(self.response(malicious=1, undetected=60), "a" * 64)[0], "failed")
        self.assertEqual(malware.vt_status(self.response(suspicious=1), "a" * 64)[0], "failed")
        with self.assertRaises(ValueError):
            malware.vt_status(self.response(), "b" * 64)

    def test_virustotal_upload_false_never_uploads_unknown_files(self):
        path = self.file("program.exe")
        with patch.dict(os.environ, {"VIRUSTOTAL_API_KEY": "synthetic", "VIRUSTOTAL_UPLOAD": "false"}), \
             patch.object(malware.VirusTotal, "request", return_value=None) as request, \
             patch.object(malware.VirusTotal, "upload") as upload:
            result = malware.virustotal([("built/program.exe", path)], self.root)
        self.assertEqual(result["status"], "not run")
        self.assertEqual(result["counts"]["unknown"], 1)
        request.assert_called_once()
        upload.assert_not_called()

    def test_virustotal_upload_true_waits_then_rechecks_hash(self):
        path = self.file("program.exe")
        digest = scan.sha256(path)
        with patch.dict(os.environ, {"VIRUSTOTAL_API_KEY": "synthetic", "VIRUSTOTAL_UPLOAD": "true"}), \
             patch.object(malware.VirusTotal, "request", side_effect=[None, self.response(digest)]) as request, \
             patch.object(malware.VirusTotal, "upload") as upload:
            result = malware.virustotal([("built/program.exe", path)], self.root)
        self.assertEqual(result["status"], "passed")
        self.assertEqual(request.call_count, 2)
        upload.assert_called_once_with(path)

    def test_virustotal_duplicate_bytes_share_lookup_but_all_paths_are_reported(self):
        a, b = self.file("a.exe"), self.file("b.exe")
        with patch.dict(os.environ, {"VIRUSTOTAL_API_KEY": "synthetic"}), \
             patch.object(malware.VirusTotal, "request", return_value=self.response(scan.sha256(a))) as request:
            result = malware.virustotal([("a.exe", a), ("b.exe", b)], self.root)
        request.assert_called_once()
        self.assertEqual(result["counts"]["files"], 2)
        self.assertEqual(result["counts"]["uniqueHashes"], 1)

    def test_build_hashes_are_recomputed_and_extra_files_rejected(self):
        self.file("build/package/skate3rust.exe")
        self.file("build/package/LICENSE")
        scan.write_json(self.root / "build/package/source-recipe.json", scan.descriptor())
        scan.write_json(self.root / "build/build-hashes.json", scan.inventory(self.root / "build/package"))
        self.assertEqual(len(malware.verify_build(self.root / "build")), 3)
        self.file("build/package/skate3rust.exe", b"changed")
        with self.assertRaisesRegex(ValueError, "inventory"):
            malware.verify_build(self.root / "build")
        self.file("build/package/skate3update.exe")
        scan.write_json(self.root / "build/build-hashes.json", scan.inventory(self.root / "build/package"))
        with self.assertRaisesRegex(ValueError, "Unreviewed"):
            malware.verify_build(self.root / "build")

    def evidence(self):
        inputs = self.root / "inputs"
        for job, names in scan.REQUIRED.items():
            report = scan.record(job)
            report["checks"] = {n: scan.check("passed", {"files": 1}) for n in names}
            directory = "build" if job == "build" else f"{job}-report"
            scan.write_json(inputs / directory / f"{job}-result.json", report)
        out = self.root / "out"
        out.mkdir()
        return inputs, out, {job: "success" for job in scan.REQUIRED}

    def test_aggregate_complete_evidence_still_requires_human_review(self):
        inputs, out, outcomes = self.evidence()
        self.assertEqual(scan.aggregate(inputs, out, outcomes), 0)
        report = json.loads((out / "port-scan-report.json").read_text())
        self.assertEqual(report["counts"]["passed"], 12)
        self.assertIn("human review required", report["outcome"])

    def test_aggregate_missing_failed_job_or_wrong_pin_blocks(self):
        inputs, out, outcomes = self.evidence()
        outcomes["build"] = "failure"
        self.assertEqual(scan.aggregate(inputs, out, outcomes), 1)
        outcomes["build"] = "success"
        path = inputs / "source-report/source-result.json"
        result = json.loads(path.read_text())
        result["commit"] = "b" * 40
        scan.write_json(path, result)
        self.assertEqual(scan.aggregate(inputs, out, outcomes), 1)
        path.unlink()
        self.assertEqual(scan.aggregate(inputs, out, outcomes), 1)

    def test_workflow_parses_and_security_job_contracts_hold(self):
        # Offline-only optional YAML parser; workflow execution needs no PyYAML.
        try:
            import yaml
        except ImportError:
            self.skipTest("No offline YAML parser available")
        raw = (scan.ROOT.parent / ".github/workflows/port-scan.yml").read_text()
        workflow = yaml.load(raw, Loader=yaml.BaseLoader)
        self.assertEqual(set(workflow["on"]), {"workflow_dispatch"})
        self.assertEqual(workflow["on"]["workflow_dispatch"]["inputs"]["virustotal_upload"]["default"], "false")
        jobs = workflow["jobs"]
        self.assertEqual(set(jobs), {"source", "socket", "build", "malware", "report"})
        for name, job in jobs.items():
            self.assertGreater(int(job["timeout-minutes"]), 0)
            self.assertEqual(job["permissions"], {"contents": "read"})
            self.assertNotIn("env", job)
            for step in job["steps"]:
                if "uses" in step:
                    self.assertRegex(step["uses"], r"^[A-Za-z0-9/-]+@[a-f0-9]{40}$")
                text = json.dumps(step)
                self.assertNotIn("actions/cache", text)
                if name in ("source", "build", "report"):
                    self.assertNotIn("secrets.", text)
                if step.get("with", {}).get("repository"):
                    self.assertEqual(step["with"]["ref"], scan.COMMIT)
                if step.get("uses", "").startswith("actions/checkout@"):
                    self.assertEqual(step["with"]["persist-credentials"], "false")
        self.assertEqual(jobs["malware"]["needs"], "build")
        self.assertEqual(jobs["report"]["if"], "always()")


if __name__ == "__main__":
    unittest.main()
