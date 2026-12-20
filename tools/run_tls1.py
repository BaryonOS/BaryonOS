#!/usr/bin/env python3
"""N03 TLS1 slice A native TEST runner (K and B decisions on #1017; QEMU only).

Boots the `test-net-service-tls1*` roster: the ring-3 network service (the
only NIC holder), the TLS principal with the embedded public TEST fixture,
the Key Service RANDOM lease and one TEST consumer. QEMU's libslirp user
network is the only L2 neighbour; it runs inside a private, loopback-only
user/network/mount/PID namespace, where 192.0.2.1:8443 reaches the host TEST
peer (services/net-tls/examples/tls1_test_peer.rs) on namespace loopback.

Cases: `positive` (one mutually authenticated TLS 1.3 exchange), `wrong-cert`
(unrelated TEST CA), `wrong-name` and `wrong-pin` (genuine TEST peer with
a different expected DNS name or SPKI pin, respectively), `no-time` (absent
TEST time) and `bad-time-signature` (altered signed TEST seconds). Both time
failures must prevent connection. A pass needs the kernel-ended raw QEMU exit 33, every
required marker, no FAIL/PANIC line and a peer log matching the case.

Evidence limit: TEST time and TEST CA, QEMU and TCG only. Not T1, not N03
acceptance, no public PKI, physical NIC or internet claim.
"""
from __future__ import annotations
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shutil
import socket
import subprocess
import sys
import time
import uuid

from common import ROOT, BUILD, TARGET, environment, firmware, qemu_machine, sha256, source_hash
from build_users import inspect_user
from evidence_paths import qemu_report_command, report_error
from run_fpu import private_path, publish_json, load_json
from run_system import check_esp
from run_network_service import BOOT, FORBIDDEN, execute_native, record_streams
import network_slirp_oracle as slirp

CASES = {
    "positive": ("test-net-service-tls1", "genuine", "POSITIVE"),
    "wrong-cert": ("test-net-service-tls1-wrong-cert", "other-ca", "WRONG_CERT"),
    "wrong-name": ("test-net-service-tls1-wrong-name", "genuine", "WRONG_NAME"),
    "wrong-pin": ("test-net-service-tls1-wrong-pin", "genuine", "WRONG_PIN"),
    "no-time": ("test-net-service-tls1-no-time", "genuine", "NO_TIME"),
    "bad-time-signature": ("test-net-service-tls1-bad-time-signature", "genuine", "BAD_TIME_SIGNATURE"),
}
PORT, PROBE_PORT = 8443, 8444
FIXTURES = ROOT / "sdk/examples/tls-principal/fixtures"
NET_TLS = ROOT / "services/net-tls"
HOST_TARGET = BUILD / "net-tls-host"
TOOLCHAIN = "1.100.0"
MARKER = re.compile(r"^TLS1:([A-Z_]+):([A-Z_0-9]+):(\d+)$")
# Principal refusal reasons (sdk/examples/tls-principal/src/link.rs `Refused`).
REFUSED = {"positive": 0, "wrong-cert": 8, "wrong-name": 9, "wrong-pin": 10,
           "no-time": 2, "bad-time-signature": 2}


def required(case):
    return BOOT + ("TLS1:STACK:ZERO_WRITE:PASS", "TLS1:MANIFEST:PASS", f"TLS1:CASE:{CASES[case][2]}", "TLS1:PASS", "M1:PASS")


def fields(lines):
    """`TLS1:<ROLE>:<NAME>:<decimal>` markers, each at most once."""
    found = {}
    for line in lines:
        match = MARKER.match(line)
        if match:
            key = f"{match[1]}:{match[2]}"
            if key in found:
                raise ValueError("Duplicate marker " + key)
            found[key] = int(match[3])
    return found


def evaluate(case, raw, timed_out, serial, peer):
    """Verdict from the raw exit, the exact serial text and the peer log."""
    if timed_out or raw != 33:
        raise ValueError(f"Kernel did not end the run with raw exit 33 (raw={raw}, timed_out={timed_out})")
    lines = serial.splitlines()
    bad = [line for line in lines if any(word in line for word in FORBIDDEN)]
    if bad:
        raise ValueError("Forbidden transcript line: " + bad[0])
    missing = [marker for marker in required(case) if marker not in lines]
    if missing:
        raise ValueError("Missing marker: " + missing[0])
    values = fields(lines)
    principal = {k.split(":", 1)[1]: v for k, v in values.items() if k.startswith("PRINCIPAL:")}
    if principal.get("REFUSED") != REFUSED[case] or principal.get("PROBE") != 1:
        raise ValueError("Principal refusal/probe evidence differs")
    if (principal.get("TIME") != {"no-time": 2, "bad-time-signature": 3}.get(case, 1)
            or principal.get("FIXTURE") != 1 or principal.get("ERROR_CODE") != 0
            or peer.get("case") != CASES[case][1]):
        raise ValueError("Principal time, fixture or peer profile differs")
    if not 0 < principal.get("STACK_PEAK", 0) <= principal.get("STACK_MAPPED", 0) - 16 * 1024:
        raise ValueError("Missing stack measurement")
    if peer.get("probe_connections") != 0:
        raise ValueError("A connection reached the refused probe port")
    if values.get("NETSVC:OPENED") != int(case not in ("no-time", "bad-time-signature")):
        raise ValueError("Network service TCP open count differs")
    if case == "positive":
        ok = (peer.get("connections") == 1 and peer.get("exchange") is True
              and all(peer.get(name) is True for name in
                      ("client_leaf_exact", "alpn", "request_exact", "close_notify"))
              and "MLKEM768" in peer.get("group", "") and "AES_256_GCM" in peer.get("suite", ""))
    elif case in ("wrong-cert", "wrong-name", "wrong-pin"):
        # The peer records client_leaf_exact immediately after handshake, before reading plaintext.
        ok = (peer.get("connections") == 1 and peer.get("exchange") is False
              and "client_leaf_exact" not in peer and "request_exact" not in peer)
    else:
        ok = peer.get("connections") == 0 and peer.get("exchange") is False
    if not ok:
        raise ValueError("Peer log does not match the case")
    return dict(principal=principal, values=values)


def host_tools(env):
    """Build the host TEST peer and prove the committed fixture is reproducible."""
    host = dict(env, CARGO_TARGET_DIR=str(HOST_TARGET))
    base = ["cargo", f"+{TOOLCHAIN}", "run", "-q", "--locked", "--offline", "--features", "p3-test",
            "--manifest-path", str(NET_TLS / "Cargo.toml"), "--example"]
    check = subprocess.run(base + ["tls1_test_fixture", "--", "--check", str(FIXTURES)], env=host,
                           capture_output=True, text=True, timeout=900, check=False)
    if check.returncode:
        raise ValueError("TEST fixture is not reproducible: " + check.stderr.strip()[-300:])
    subprocess.run(["cargo", f"+{TOOLCHAIN}", "build", "-q", "--locked", "--offline", "--features", "p3-test",
                    "--manifest-path", str(NET_TLS / "Cargo.toml"), "--example", "tls1_test_peer"],
                   env=host, timeout=900, check=True)
    return dict(fixture_check=json.loads(check.stdout), peer=str(HOST_TARGET / "debug/examples/tls1_test_peer"))


def validate_build(frozen, feature):
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature") != feature or manifest.get("source_sha256") != frozen
            or manifest.get("loader_feature") is not None):
        raise ValueError("Build the TLS1 profile on the unchanged current source")
    check_esp(private_path(BUILD / "esp"), manifest)
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    from build import TLS1_PROFILES
    profile = TLS1_PROFILES[feature]
    for name, binary in (("tls_principal", "tls-principal"), ("tls1_consumer", "tls1-consumer")):
        path = TARGET / f"tls-principal-{profile}/x86_64-unknown-none/release/{binary}"
        if (manifest.get("tls1", {}).get(name) != {"sha256": sha256(path), "elf": inspect_user(path)}
                or path.read_bytes() not in kernel):
            raise ValueError("TLS1 user ELF hash/inspection/embedding differs: " + name)
    return manifest


def isolate(parent_namespaces):
    if (os.getpid() != 1 or any(a == b for a, b in zip(slirp.namespace_ids(), parent_namespaces, strict=True))
            or [name for _, name in socket.if_nameindex()] != ["lo"]):
        raise RuntimeError("The TLS1 runner requires private PID, network and mount namespaces")
    subprocess.run(["ip", "link", "set", "lo", "up"], timeout=5, check=True)
    for family in ("-4", "-6"):
        if subprocess.check_output(["ip", family, "route", "show", "default"], timeout=5).strip():
            raise RuntimeError("The TLS1 namespace has a default route")


def await_peer(stream, timeout):
    """Bound even a partial line from a live peer. The runner is Linux-only."""
    expected = b'{"ready":true}\n'
    deadline = time.monotonic() + timeout
    received = bytearray()
    while len(received) < len(expected):
        left = deadline - time.monotonic()
        if left <= 0 or not select.select([stream], [], [], left)[0]:
            raise TimeoutError("TEST peer readiness deadline")
        chunk = os.read(stream.fileno(), len(expected) - len(received))
        if not chunk:
            raise RuntimeError("Missing TEST peer readiness")
        received.extend(chunk)
        if not expected.startswith(received):
            raise RuntimeError("Unexpected TEST peer readiness")


def run_tls1(case, timeout, frozen, peer_binary, parent_namespaces):
    feature, leaf, _ = CASES[case]
    isolate(parent_namespaces)
    manifest = validate_build(frozen, feature)
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    code, variables = firmware()
    directory = private_path(BUILD / "run" / ("tls1-" + uuid.uuid4().hex))
    directory.mkdir(parents=True, exist_ok=False)
    shutil.copytree(BUILD / "esp", directory / "esp")
    for path, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.fd")):
        shutil.copy2(path, private_path(directory / name))
    rel = directory.relative_to(ROOT).as_posix()
    command = [qemu, "-machine", qemu_machine(), "-accel", "tcg,thread=single", "-cpu", "qemu64", "-smp", "1",
               "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "stdio",
               "-nic", "none", "-no-reboot",
               "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={rel}/OVMF_CODE.fd",
               "-drive", f"if=pflash,unit=1,format=raw,file={rel}/OVMF_VARS.fd",
               "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{rel}/esp",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               *slirp.arguments(f"{rel}/slirp.pcap")]
    if (Path(qemu).parent / "share").is_dir():
        command += ["-L", str(Path(qemu).parent / "share")]
    report = dict(schema_version=1, passed=False, case=case, kernel_feature=feature,
                  label="TEST time and TEST CA (QEMU only); not T1 and not N03 acceptance",
                  source_sha256=frozen, manifest=manifest, run_directory=rel, timeout_s=timeout,
                  started_utc=datetime.now(timezone.utc).isoformat(), raw_qemu_exit=None, timed_out=False)
    log = directory / "peer.json"
    begin = time.monotonic()
    stage = "git metadata"
    try:
        report["source_commit"] = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True, timeout=10).strip()
        stage = "qemu metadata"
        report["qemu_sha256"] = sha256(Path(qemu))
        report["qemu_version"] = subprocess.check_output(
            [qemu, "--version"], env=env, text=True, timeout=10).strip()
        stage = "peer launch"
        peer = subprocess.Popen([peer_binary, str(FIXTURES), str(PORT), str(PROBE_PORT), leaf, str(timeout), str(log)],
                                stdout=subprocess.PIPE)
        completed = False
        try:
            stage = "peer readiness"
            await_peer(peer.stdout, min(10, timeout))
            stage = "guest execution"
            started = time.monotonic()
            rc, stdout_raw, stderr_raw, timed_out, overflow = execute_native(command, env, timeout=timeout)
            report.update(command=qemu_report_command(command), duration_s=time.monotonic() - started, raw_qemu_exit=rc,
                          timed_out=timed_out, output_overflow=overflow,
                          stdout_sha256=hashlib.sha256(stdout_raw).hexdigest())
            if timed_out:
                report["timeout_stage"] = stage
            stage = "peer shutdown"
            log.with_suffix(".stop").touch()
            if peer.wait(timeout=30) != 0:
                raise RuntimeError("TEST peer exited unsuccessfully")
            completed = True
        finally:
            try:
                try:
                    if peer.poll() is None:
                        peer.kill()
                        peer.wait(timeout=5)
                finally:
                    peer.stdout.close()
            except (OSError, subprocess.SubprocessError) as cleanup:
                if completed:
                    stage = "peer cleanup"
                    raise
                # Preserve the primary exception and avoid command lines or paths.
                report["cleanup_error"] = f"peer cleanup: {type(cleanup).__name__}"
                if isinstance(cleanup, (TimeoutError, subprocess.TimeoutExpired)):
                    report["cleanup_timed_out"] = True
        stage = "evidence"
        stdout, stderr = record_streams(directory, stdout_raw, stderr_raw)
        report.update(stdout=stdout, stderr=stderr)
        evidence = json.loads(private_path(log, regular=True).read_text(encoding="utf-8"))
        report["peer"] = evidence
        report["pcap_sha256"] = sha256(private_path(directory / "slirp.pcap", regular=True))
        if overflow:
            raise ValueError("Native output exceeded bounded pipe storage")
        serial = (directory / "serial.txt").read_bytes().decode("utf-8")
        report["observed"] = evaluate(case, rc, timed_out, serial, evidence)
        if validate_build(frozen, feature) != manifest or source_hash() != frozen:
            raise ValueError("Source/build/user artifacts changed during run")
        report["passed"] = True
    except (ValueError, KeyError, TypeError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        # Process errors can contain private paths and full command lines.
        detail = report_error(error, build=BUILD) if stage == "evidence" and isinstance(error, ValueError) else type(error).__name__
        report["error"] = f"{stage}: {detail}"
        if isinstance(error, (TimeoutError, subprocess.TimeoutExpired)):
            # Preserve the first timeout if peer cleanup also exceeds its limit.
            report.setdefault("timeout_stage", stage)
            if stage == "guest execution":
                report["timed_out"] = True
    if report.get("cleanup_timed_out"):
        report.setdefault("timeout_stage", "peer cleanup")
    report.setdefault("duration_s", time.monotonic() - begin)
    publish_json(directory / "result.json", report)
    publish_json(BUILD / f"tls1-{case}-report.json", report)
    print(json.dumps({"case": case, "passed": report["passed"], "raw_qemu_exit": report["raw_qemu_exit"],
                      "duration_s": round(report["duration_s"], 3),
                      "principal": report.get("observed", {}).get("principal"),
                      "error": report.get("error"), "run_directory": rel}))
    return report


# Runs inside the private namespace; the run's verdict is the exit status.
CHILD = "\n".join([
    "import sys",
    "from run_tls1 import run_tls1",
    "r = run_tls1(sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4], sys.argv[5:])",
    "sys.exit(0 if r['passed'] else 1)",
])

def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", choices=tuple(CASES), default="positive")
    parser.add_argument("--timeout", type=int, default=170)
    parser.add_argument("--no-build", action="store_true")
    args = parser.parse_args(argv)
    if not 1 <= args.timeout <= 180:
        raise ValueError("Native timeout must be bounded 1..180 seconds")
    feature = CASES[args.case][0]
    env = environment()
    tools = host_tools(env)
    if not args.no_build:
        from build import build, ensure_lockfile
        ensure_lockfile()
    frozen = source_hash()
    if not args.no_build:
        build(None, feature, feature)
    probe = subprocess.run(["unshare", "--user", "--map-root-user", "--net", "--mount", "true"],
                           capture_output=True, text=True, timeout=10, check=False)
    if probe.returncode:
        raise RuntimeError("user namespace unavailable: " + probe.stderr.strip())
    command = ["unshare", "--user", "--map-root-user", "--net", "--mount", "--propagation", "private",
               "--pid", "--fork", "--kill-child", "--", sys.executable, "-B", "-c", CHILD,
               args.case, str(args.timeout), frozen, tools["peer"], *slirp.namespace_ids()]
    print(json.dumps({"fixture_check": tools["fixture_check"]}))
    return subprocess.run(command, cwd=Path(__file__).parent, timeout=args.timeout + 60, check=False).returncode


if __name__ == "__main__":
    raise SystemExit(main())
