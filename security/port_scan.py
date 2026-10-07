"""Trusted remote scan orchestration. Standard library only; never import upstream."""
import argparse
from datetime import datetime, timezone
import hashlib
import html
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

PORT = "skate-3-rust-engine"
REPOSITORY = "https://github.com/SK8-ENGINE/skate-3-rust-engine"
COMMIT = "af5640486253bd940d9b21c5029a9f835cd3e087"
COMMAND = ["cargo", "build", "--release", "--locked", "--target",
           "x86_64-pc-windows-msvc", "-p", "skate-game", "--bin", "skate3rust",
           "--no-default-features"]
EXECUTABLE = "target/x86_64-pc-windows-msvc/release/skate3rust.exe"
ROOT = Path(__file__).resolve().parent
REQUIRED = {
    "source": ["source-pin", "cargo-audit", "cargo-deny", "static-report"],
    "socket": ["socket"],
    "build": ["build", "package-hashes", "updater-omission"],
    "malware": ["build-integrity", "upstream-checksum", "defender", "virustotal"],
}
PATTERNS = {
    "network": r"\b(?:reqwest|ureq|hyper|socket2|UdpSocket|TcpStream|TcpListener|urllib|requests|WinHttp|InternetOpen|URLDownloadToFile)\b|https?://",
    "process": r"Command\s*::\s*new|\b(?:CreateProcess\w*|ShellExecute\w*|subprocess|Popen|Start-Process|os\.system)\b|\.spawn\s*\(",
    "self_update": r"skate3update|\bupdater\b|self[_-]?update|replace[_-]?exe|os\.replace|\.update-transaction|MoveFileEx\w*|rename\s*\(",
    "registry_autorun": r"\b(?:winreg|RegSetValue\w*|RegCreateKey\w*|HKEY_\w+|RegistryKey|New-ItemProperty|Set-ItemProperty)\b|CurrentVersion[\\/]+Run|Startup[\\/]|schtasks",
    "unsafe": r"\bunsafe\b",
    "ffi": r'extern\s+"[^\"]+"|\b(?:libloading|LoadLibrary\w*|GetProcAddress|ctypes|cffi)\b|#\[link\b',
}


def write_json(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def exact_keys(value, keys):
    if not isinstance(value, dict) or set(value) != set(keys):
        raise ValueError("Unknown or missing descriptor fields")


def relative_path(value):
    if not isinstance(value, str) or not value or "\\" in value or ":" in value:
        raise ValueError("Invalid relative path")
    path = PurePosixPath(value)
    if path.is_absolute() or any(p in ("", ".", "..") for p in value.split("/")):
        raise ValueError("Escaping or ambiguous path")
    return path


def descriptor(port=PORT, ready=False):
    if port != PORT:
        raise ValueError("Unsupported port; only skate-3-rust-engine is reviewed")
    value = json.loads((ROOT / "ports" / f"{PORT}.json").read_text(encoding="utf-8"))
    validate_descriptor(value, ready)
    return value


def validate_descriptor(value, ready=False):
    exact_keys(value, ["schemaVersion", "id", "repository", "commit", "licence",
                       "checkedAt", "release", "build", "knownRisks"])
    if type(value["schemaVersion"]) is not int:
        raise ValueError("schemaVersion must be an integer")
    if (value["schemaVersion"], value["id"], value["repository"], value["commit"],
        value["licence"]) != (1, PORT, REPOSITORY, COMMIT, "GPL-3.0-only"):
        raise ValueError("Descriptor differs from reviewed port identity")
    release = value["release"]
    exact_keys(release, ["tag", "build", "metadata", "metadataSha256", "zip", "checksum", "zipBytes"])
    expected = {"tag": "experimental", "build": 45, "metadata": "release-45.json",
                "zip": "skate3rust-windows-x64-build-45.zip",
                "checksum": "skate3rust-windows-x64-build-45.zip.sha256", "zipBytes": 91542810}
    if any(release[k] != v for k, v in expected.items()):
        raise ValueError("Release differs from inspected build 45")
    digest = release["metadataSha256"]
    if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}|UNRESOLVED", digest):
        raise ValueError("Invalid release metadata SHA-256")
    if ready and digest == "UNRESOLVED":
        raise ValueError("release-45.json SHA-256 is UNRESOLVED; coordinator must measure it before scanning release bytes")
    build = value["build"]
    exact_keys(build, ["command", "toolchain", "artifacts", "optionalArtifacts", "excluded", "updaterMitigation"])
    if build["command"] != COMMAND or build["artifacts"] != [EXECUTABLE]:
        raise ValueError("Unreviewed build command or output")
    if build["optionalArtifacts"] != [EXECUTABLE.removesuffix(".exe") + ".pdb"]:
        raise ValueError("Unreviewed optional output")
    if build["excluded"] != ["support/skate3update.exe", "release.json", "support/skate3setup.exe", "Python/Tk", "steam-relay"]:
        raise ValueError("Missing updater/Python packaging mitigation")
    for path in build["artifacts"] + build["optionalArtifacts"]:
        relative_path(path)
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", value["checkedAt"]):
        raise ValueError("Missing inspection date")
    if not isinstance(value["knownRisks"], list) or not value["knownRisks"] or any(
        not isinstance(note, str) or not note.strip() for note in value["knownRisks"]
    ) or any(not isinstance(build[k], str) or not build[k].strip() for k in ("toolchain", "updaterMitigation")):
        raise ValueError("Missing risk disclosure")


def files(root, ignored=()):
    root = Path(root).resolve(strict=True)
    found = []
    for directory, dirs, names in os.walk(root, followlinks=False):
        dirs[:] = sorted(d for d in dirs if d not in ignored)
        for name in dirs + sorted(names):
            path = Path(directory) / name
            if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
                raise ValueError("Links are forbidden in scan inputs")
            path.resolve(strict=True).relative_to(root)
        found.extend(Path(directory) / name for name in sorted(names))
        if len(found) > 20000:
            raise ValueError("Scan input exceeds 20000 files")
    return sorted(found)


def sha256(path):
    with Path(path).open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def inventory(root):
    return [{"path": p.relative_to(Path(root).resolve()).as_posix(), "bytes": p.stat().st_size,
             "sha256": sha256(p)} for p in files(root)]


def check(status, counts=None, detail=""):
    return {"status": status, "counts": counts or {}, "detail": detail}


def record(job):
    return {"schemaVersion": 1, "port": PORT, "commit": COMMIT, "job": job,
            "createdAt": datetime.now(timezone.utc).isoformat(),
            "runId": os.environ.get("GITHUB_RUN_ID"),
            "workflowCommit": os.environ.get("GITHUB_SHA"), "checks": {}}


def pinned_head(upstream):
    result = subprocess.run(["git", "-C", str(upstream), "rev-parse", "HEAD"],
                            capture_output=True, text=True, timeout=30, check=True)
    if result.stdout.strip() != COMMIT:
        raise ValueError("Upstream HEAD differs from exact pinned commit")
    dirty = subprocess.run(["git", "-C", str(upstream), "status", "--porcelain", "--untracked-files=no"],
                           capture_output=True, text=True, timeout=30, check=True)
    if dirty.stdout.strip():
        raise ValueError("Tracked upstream files differ from pinned source")


def run_check(command, output, cwd=None, timeout=1200, redactions=()):
    # Fixed argv from trusted code. No shell, scripts or commands from JSON fields.
    output = Path(output)
    if redactions:
        # Secret-bearing scanner output is held in memory and redacted before
        # any evidence file is written, including timeout diagnostics.
        def redact(raw):
            if isinstance(raw, bytes):
                raw = raw.decode("utf-8", errors="replace")
            for token in redactions:
                raw = (raw or "").replace(token, "[REDACTED]")
            return raw or ""
        try:
            result = subprocess.run(command, cwd=cwd, capture_output=True, text=True,
                                    errors="replace", timeout=timeout, check=False)
        except subprocess.TimeoutExpired as error:
            output.write_text(redact(error.stdout), encoding="utf-8")
            output.with_suffix(".stderr.txt").write_text(redact(error.stderr), encoding="utf-8")
            raise
        output.write_text(redact(result.stdout), encoding="utf-8")
        output.with_suffix(".stderr.txt").write_text(redact(result.stderr), encoding="utf-8")
        return check("passed" if result.returncode == 0 else "failed", {"exitCode": result.returncode}, "Raw output retained in artifact")
    with output.open("w", encoding="utf-8") as handle, output.with_suffix(".stderr.txt").open("w", encoding="utf-8") as errors:
        result = subprocess.run(command, cwd=cwd, stdout=handle, stderr=errors,
                                timeout=timeout, check=False)
    return check("passed" if result.returncode == 0 else "failed",
                 {"exitCode": result.returncode}, "Raw output retained in artifact")


def static_report(upstream):
    upstream = Path(upstream).resolve()
    matches = {category: [] for category in PATTERNS}
    compiled = {k: re.compile(v, re.IGNORECASE) for k, v in PATTERNS.items()}
    scripts = []
    scanned = 0
    total = 0
    extensions = {".rs", ".py", ".ps1", ".bat", ".cmd", ".toml", ".c", ".h", ".cpp", ".js", ".mjs"}
    for path in files(upstream, ignored=(".git", "target")):
        if path.name == "build.rs":
            scripts.append(path.relative_to(upstream).as_posix())
        if path.suffix.lower() not in extensions:
            continue
        total += path.stat().st_size
        if path.stat().st_size > 8 * 1024 * 1024 or total > 200 * 1024 * 1024:
            raise ValueError("Static text budget exceeded; coverage incomplete")
        text = path.read_text(encoding="utf-8", errors="replace")
        scanned += 1
        for number, line in enumerate(text.splitlines(), 1):
            for category, pattern in compiled.items():
                occurrences = len(pattern.findall(line))
                if occurrences:
                    matches[category].append({"path": path.relative_to(upstream).as_posix(),
                                              "line": number, "occurrences": occurrences,
                                              "text": line[:300]})
    return {"filesScanned": scanned, "buildScripts": scripts, "findings": matches,
            "counts": {k: sum(x["occurrences"] for x in v) for k, v in matches.items()},
            "limitations": "Text heuristics include comments and false positives; no whole-program analysis, dependency source coverage or malware verdict."}


def source(upstream, out):
    report = record("source")
    try:
        pinned_head(upstream)
        report["checks"]["source-pin"] = check("passed", {"commits": 1})
        report["manifestHashes"] = {p.relative_to(upstream).as_posix(): sha256(p)
                                   for p in files(upstream, ignored=(".git",)) if p.name in ("Cargo.toml", "Cargo.lock")}
        findings = static_report(upstream)
        write_json(out / "static-report.json", findings)
        report["checks"]["static-report"] = check("passed", {"files": findings["filesScanned"],
            "buildScripts": len(findings["buildScripts"]), **findings["counts"]}, "Report generated; findings require human review")
        # Prevent upstream exception files from weakening our policy. Only metadata is
        # evaluated; cargo-audit reads a lockfile, cargo-deny never compiles the port.
        for p in files(upstream, ignored=(".git",)):
            if p.name in ("deny.exceptions.toml", ".deny.exceptions.toml"):
                raise ValueError("Unreviewed upstream cargo-deny exception file")
        for name, command in {
            "cargo-audit": ["cargo", "audit", "--file", str(upstream / "Cargo.lock"), "--json"],
            "cargo-deny": ["cargo", "deny", "--manifest-path", str(upstream / "Cargo.toml"),
                           "--locked", "--format", "json", "check", "--config", str(ROOT / "deny.toml")],
        }.items():
            try:
                report["checks"][name] = run_check(command, out / f"{name}.json")
                raw = (out / f"{name}.json").read_text(encoding="utf-8")
                if name == "cargo-audit":
                    audit = json.loads(raw)
                    report["checks"][name]["counts"]["vulnerabilities"] = audit["vulnerabilities"]["count"]
                    report["checks"][name]["counts"]["warnings"] = sum(len(v) for v in audit.get("warnings", {}).values())
                else:
                    # cargo-deny emits JSON diagnostics on stderr, including a
                    # successful run with zero diagnostics. Preserve raw streams.
                    raw += (out / f"{name}.stderr.txt").read_text(encoding="utf-8")
                    diagnostics = []
                    for line in raw.splitlines():
                        if line.lstrip().startswith("{"):
                            diagnostics.append(json.loads(line))
                    write_json(out / f"{name}.json", {"diagnostics": diagnostics})
                    report["checks"][name]["counts"]["diagnostics"] = len(diagnostics)
                    report["checks"][name]["counts"]["errors"] = sum(d.get("fields", {}).get("severity") == "error" or d.get("severity") == "error" or d.get("type") == "error" for d in diagnostics)
            except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
                report["checks"][name] = check("failed", detail=type(error).__name__)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        report["error"] = str(error)
    return report


def stage_socket(upstream, destination):
    upstream = Path(upstream).resolve()
    copied = []
    for path in files(upstream, ignored=(".git",)):
        if path.name not in ("Cargo.toml", "Cargo.lock", "requirements-setup.txt"):
            continue
        if path.stat().st_size > 8 * 1024 * 1024:
            raise ValueError("Manifest size bound exceeded")
        raw = path.read_bytes()
        if path.name in ("Cargo.toml", "Cargo.lock"):
            tomllib.loads(raw.decode("utf-8"))
        else:
            # Pip options, URLs, local paths and include directives are not copied.
            if not all(re.fullmatch(r"[A-Za-z0-9_.-]+==[0-9][A-Za-z0-9_.-]*", line)
                       for line in raw.decode("utf-8").splitlines() if line.strip()):
                raise ValueError("Python requirements are not exact name==version pins")
        relative = path.relative_to(upstream)
        relative_path(relative.as_posix())
        target = destination / relative
        if target.name == "requirements-setup.txt":
            target = target.with_name("requirements.txt")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(raw)
        copied.append({"path": target.relative_to(destination).as_posix(), "sha256": sha256(target)})
    if not any(x["path"] == "Cargo.lock" for x in copied):
        raise ValueError("No root Cargo.lock")
    return copied


def socket(upstream, out):
    report = record("socket")
    try:
        if not (os.environ.get("SOCKET_CLI_API_TOKEN") or os.environ.get("SOCKET_SECURITY_API_TOKEN")):
            raise ValueError("Missing repository secret SOCKET_CLI_API_TOKEN (legacy SOCKET_SECURITY_API_TOKEN is accepted)")
        pinned_head(upstream)
        # Outside checkout: no upstream socket.json, .gitignore, executable, .cargo,
        # npm hooks or scanner config can be discovered via ancestor directories.
        with tempfile.TemporaryDirectory(prefix="nosblox-socket-") as temporary:
            stage = Path(temporary)
            manifests = stage_socket(upstream, stage)
            write_json(out / "socket-inputs.json", manifests)
            report["checks"]["socket"] = run_check(
                ["socket", "scan", "create", "--report", "--json", "--no-interactive", "--no-banner", "--no-spinner",
                 "--repo", PORT, "--branch", "pinned-source", "--commit-hash", COMMIT,
                 "--no-set-as-alerts-page", "."], out / "socket.json", cwd=stage, timeout=900,
                redactions=tuple(os.environ[name] for name in ("SOCKET_CLI_API_TOKEN", "SOCKET_SECURITY_API_TOKEN") if os.environ.get(name)))
            report["checks"]["socket"]["counts"]["manifests"] = len(manifests)
            # Successful exit without structured evidence must not pass.
            raw = (out / "socket.json").read_text(encoding="utf-8")
            decoder = json.JSONDecoder()
            documents = []
            while raw.strip():
                document, end = decoder.raw_decode(raw.lstrip())
                documents.append(document)
                raw = raw.lstrip()[end:]
            reports = [d for d in documents if isinstance(d, dict) and isinstance(d.get("data"), dict)
                       and type(d["data"].get("healthy")) is bool]
            if not reports or not all(d.get("ok") is True and d["data"]["healthy"] for d in reports):
                raise ValueError("Missing structured Socket report")
            write_json(out / "socket.json", {"documents": documents})
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        report["checks"]["socket"] = check("failed", detail=str(error))
    # Scanner diagnostics are evidence, but credentials must never persist in files.
    for path in out.glob("socket*.txt"):
        raw = path.read_text(encoding="utf-8")
        for name in ("SOCKET_CLI_API_TOKEN", "SOCKET_SECURITY_API_TOKEN"):
            token = os.environ.get(name)
            if token:
                raw = raw.replace(token, "[REDACTED]")
        path.write_text(raw, encoding="utf-8")
    path = out / "socket.json"
    if path.exists():
        raw = path.read_text(encoding="utf-8")
        for name in ("SOCKET_CLI_API_TOKEN", "SOCKET_SECURITY_API_TOKEN"):
            token = os.environ.get(name)
            if token:
                raw = raw.replace(token, "[REDACTED]")
        path.write_text(raw, encoding="utf-8")
    return report


def build(upstream, out):
    report = record("build")
    try:
        pinned_head(upstream)
        report["toolVersions"] = {tool: subprocess.check_output([tool, "--version"], text=True, timeout=30).strip()
                                  for tool in ("rustc", "cargo", "cmake")}
        report["checks"]["build"] = run_check(COMMAND, out / "cargo-build.txt", cwd=upstream, timeout=5100)
        if report["checks"]["build"]["status"] != "passed":
            return report
        pinned_head(upstream)
        package = out / "package"
        package.mkdir()
        # Copy only reviewed outputs. Never execute upstream release or packaging scripts.
        for relative in [EXECUTABLE, EXECUTABLE.removesuffix(".exe") + ".pdb"]:
            source_path = upstream / relative
            if not source_path.exists() and relative.endswith(".pdb"):
                continue
            if source_path.is_symlink() or not source_path.is_file():
                raise ValueError("Missing regular build output")
            source_path.resolve(strict=True).relative_to(upstream.resolve())
            shutil.copyfile(source_path, package / source_path.name)
        shutil.copyfile(upstream / "LICENSE", package / "LICENSE")
        write_json(package / "source-recipe.json", descriptor())
        hashes = inventory(package)
        write_json(out / "build-hashes.json", hashes)
        report["checks"]["package-hashes"] = check("passed", {"files": len(hashes)}, "All packaged outputs; compiler intermediates are not packaged")
        report["checks"]["updater-omission"] = check("passed", {"excludedHelpers": 2}, descriptor()["build"]["updaterMitigation"])
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        report["error"] = str(error)
    return report


def finish(report, out):
    for name in REQUIRED[report["job"]]:
        report["checks"].setdefault(name, check("not run", detail=report.get("error", "Previous step failed")))
    write_json(out / f"{report['job']}-result.json", report)
    return 0 if all(c["status"] == "passed" for c in report["checks"].values()) else 1


def aggregate(inputs, out, job_results):
    report = {"schemaVersion": 1, "port": PORT, "commit": COMMIT, "checks": {},
              "createdAt": datetime.now(timezone.utc).isoformat(), "runId": os.environ.get("GITHUB_RUN_ID"),
              "workflowCommit": os.environ.get("GITHUB_SHA"),
              "jobResults": job_results, "knownRisks": descriptor()["knownRisks"],
              "humanDecision": "required; no admission or port execution authorized",
              "interpretation": "Evidence for exact bytes, never safe or malware-free"}
    for job, names in REQUIRED.items():
        path = inputs / f"{job}-report" / f"{job}-result.json"
        if job == "source":
            path = inputs / "source-report" / "source-result.json"
        if job == "build":
            path = inputs / "build" / "build-result.json"
        try:
            if path.is_symlink() or path.stat().st_size > 8 * 1024 * 1024:
                raise ValueError("Invalid evidence file")
            result = json.loads(path.read_text(encoding="utf-8"))
            if (result["schemaVersion"], result["port"], result["commit"], result["job"]) != (1, PORT, COMMIT, job):
                raise ValueError("Wrong evidence identity")
            if set(result["checks"]) != set(names):
                raise ValueError("Incomplete evidence checks")
            for name in names:
                entry = result["checks"][name]
                exact_keys(entry, ["status", "counts", "detail"])
                if entry["status"] not in ("passed", "failed", "not run") or not isinstance(entry["detail"], str):
                    raise ValueError("Malformed evidence status")
                if not isinstance(entry["counts"], dict) or any(type(n) is not int for n in entry["counts"].values()) or any(
                    not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*", key) for key in entry["counts"]
                ):
                    raise ValueError("Malformed evidence counts")
                report["checks"][name] = entry
        except (OSError, ValueError, KeyError, TypeError):
            for name in names:
                report["checks"][name] = check("not run", detail="Missing, malformed or wrong-pin evidence")
        if job_results.get(job) != "success":
            report["checks"][f"{job}-job"] = check("failed" if job_results.get(job) in ("failure", "cancelled") else "not run", detail="GitHub job did not succeed")
    counts = {s: sum(c["status"] == s for c in report["checks"].values()) for s in ("passed", "failed", "not run")}
    report["counts"] = counts
    report["outcome"] = "checks passed; human review required" if counts["failed"] + counts["not run"] == 0 else "blocked"
    write_json(out / "port-scan-report.json", report)
    lines = [f"# Port scan: {PORT}", "", f"Commit: `{COMMIT}`", "", f"Outcome: **{report['outcome']}**",
             "", "Results are evidence for a human decision, never a safe or malware-free verdict.", "",
             "| Check | Status | Counts | Detail |", "| --- | --- | --- | --- |"]
    for name, value in report["checks"].items():
        detail = html.escape(value["detail"][:500]).replace("|", "\\|").replace("\n", " ").replace("\r", " ")
        lines.append(f"| {name} | {value['status']} | " + ", ".join(f"{k}: {n}" for k, n in value["counts"].items()) + f" | {detail} |")
    lines += ["", f"Passed: {counts['passed']}; failed: {counts['failed']}; not run: {counts['not run']}.", "",
              "Static findings, updater omission, Python coverage and source/runtime completeness need human review.",
              "Behaviour sandbox: not run (out of scope). No distribution or launcher admission occurs.", ""]
    (out / "port-scan-summary.md").write_text("\n".join(lines), encoding="utf-8")
    return 1 if counts["failed"] + counts["not run"] else 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["validate", "source", "socket", "build", "malware", "report"])
    parser.add_argument("--port", default=PORT)
    parser.add_argument("--upstream", type=Path, default=Path("upstream"))
    parser.add_argument("--out", type=Path, default=Path("scan-output"))
    parser.add_argument("--inputs", type=Path, default=Path("scan-inputs"))
    parser.add_argument("--ready", action="store_true")
    args = parser.parse_args()
    descriptor(args.port, ready=args.ready)
    if args.mode == "validate":
        print("Descriptor valid" + (" for release scanning" if args.ready else "; unresolved pins still block release scanning"))
        return 0
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.mode == "report":
        return aggregate(args.inputs.resolve(), out, json.loads(os.environ.get("JOB_RESULTS", "{}")))
    if args.mode == "malware":
        from malware_scan import malware
        return finish(malware(args.inputs.resolve(), out), out)
    return finish(globals()[args.mode](args.upstream.resolve(), out), out)


if __name__ == "__main__":
    sys.exit(main())
