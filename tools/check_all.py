#!/usr/bin/env python3
"""Run CI's checks locally, reading the steps from .github/workflows/ci.yml so the two cannot drift.

  tools/check_all.py                 every job that can run here
  tools/check_all.py --job core      only the named job (repeatable)
  tools/check_all.py --list          print what would run and what is left to CI

Jobs run side by side in lanes; the jobs of one lane share build outputs, so they run in order. The
steps of a job run in CI's order and stop at the first failure, as in CI. Pinned tools that CI
installs with `cargo install` or `pip` go to a private folder, never to ~/.cargo or the system.

A full run in which every step passed on a clean tree writes the stamp
<git common dir>/dry-checked/<commit>. tools/hooks/pre-push asks for it. What only CI can run (Lean,
the LinuxCNC and KRL interpreters) is listed at the end and is not covered by the stamp.

Needs ruby (its standard YAML reader; tools/check_dependabot_policy.rb needs it too), cargo and node.
Exit: 0 every step passed, 1 a step failed, 2 usage or environment error.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ".github/workflows/ci.yml"
TOOLCHAIN = "1.88.0"

# Jobs that share target/, web/pkg-node, web/node_modules or sdk/ts are in one lane.
LANES = [
    ["core", "bench", "verify-runner"],
    ["wasm", "ts-sdk", "docs-site", "docs"],
    ["python-sdk", "spec-vectors", "formal-assurance", "cloud", "license-issuer", "services-cloud",
     "security", "test-weakening"],
]
CI_ONLY_JOBS = {
    "linuxcnc": "needs the LinuxCNC interpreter (tools/linuxcnc_check.sh)",
    "krl": "needs a JRE and the external grammar (tools/krl_check.sh)",
}
CI_ONLY_STEPS = {
    "check executable Lean proof fixtures": "needs the Lean toolchain (formal/)",
}


def load_workflow(path):
    r = subprocess.run(["ruby", "-ryaml", "-rjson", "-e", "puts JSON.generate(YAML.load_file(ARGV[0]))", str(path)],
                       capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"cannot read {path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def plan(workflow):
    """-> (jobs, skipped): {job: [step]} with step {name, cmd, dir, env}, and [(what, why)]."""
    jobs, skipped = {}, []
    for job, spec in workflow["jobs"].items():
        if job in CI_ONLY_JOBS:
            skipped.append((job, CI_ONLY_JOBS[job]))
            continue
        steps = []
        for step in spec.get("steps", []):
            name = step.get("name") or step.get("uses") or step["run"].split("\n")[0]
            if "run" not in step:
                if "lean-action" in step.get("uses", ""):
                    skipped.append((f"{job}: {name}", "needs the Lean toolchain (formal/)"))
                continue
            if name in CI_ONLY_STEPS:
                skipped.append((f"{job}: {name}", CI_ONLY_STEPS[name]))
                continue
            if name == "gate summary":  # only prints the outcome of CI's own steps
                continue
            if "${{" in step["run"]:
                raise RuntimeError(f"{job}: {name}: the command uses a workflow expression; pass it through env")
            steps.append({"name": name, "cmd": step["run"], "dir": step.get("working-directory", "."),
                          "env": step.get("env") or {}})
        jobs[job] = steps
    known = {j for lane in LANES for j in lane}
    unknown = sorted(set(jobs) - known)
    if unknown:
        raise RuntimeError(f"jobs in no lane of tools/check_all.py: {', '.join(unknown)}")
    return jobs, skipped


def step_env(step, base):
    env = dict(base)
    for key, value in step["env"].items():
        value = str(value).replace("${{ github.workspace }}", str(ROOT))
        if "${{" not in value:  # the rest describe a GitHub event, which a local run has none of
            env[key] = value
    return env


def prepare(tools):
    """The environment of every step: a private venv and cargo install root first on PATH."""
    venv = tools / "venv"
    if not (venv / "bin/python").exists():
        subprocess.run([sys.executable, "-m", "venv", str(venv)], check=True)
    env = dict(os.environ)
    env.pop("CARGO_TARGET_DIR", None)
    env.update({
        "PATH": f"{tools / 'cargo/bin'}:{venv / 'bin'}:{env['PATH']}",
        "CARGO_INSTALL_ROOT": str(tools / "cargo"),
        "CARGO_TERM_COLOR": "never",
        "CARGO_BUILD_JOBS": env.get("CARGO_BUILD_JOBS") or str(max(2, (os.cpu_count() or 4) // len(LANES))),
        "RUSTUP_TOOLCHAIN": TOOLCHAIN,
        "RUSTC_WRAPPER": "",  # CI has none, and sccache refuses the incremental mutation builds
        "GITHUB_STEP_SUMMARY": os.devnull,
    })
    return env


def run_lane(lane, jobs, env, logs, rows, lock):
    for job in lane:
        failed = False
        for n, step in enumerate(jobs.get(job, []), 1):
            if failed:
                with lock:
                    rows.append((job, step["name"], "NOT RUN", 0, None))
                continue
            log, start = logs / f"{job}-{n:02d}.log", time.time()
            with open(log, "w") as out:
                code = subprocess.run(["bash", "-e", "-c", step["cmd"]], cwd=ROOT / step["dir"],
                                      env=step_env(step, env), stdout=out, stderr=subprocess.STDOUT,
                                      stdin=subprocess.DEVNULL).returncode
            failed = code != 0
            verdict = "FAIL" if failed else "PASS"
            with lock:
                rows.append((job, step["name"], verdict, int(time.time() - start), log))
                print(f"{verdict}  {int(time.time() - start):4d}s  {job}: {step['name']}", flush=True)


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--job", action="append", default=[])
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args(argv)
    try:
        jobs, skipped = plan(load_workflow(ROOT / WORKFLOW))
    except (RuntimeError, OSError) as e:
        print(f"check_all: {e}", file=sys.stderr)
        return 2
    wrong = [j for j in args.job if j not in jobs]
    if wrong:
        print(f"check_all: no such job here: {', '.join(wrong)}", file=sys.stderr)
        return 2
    if args.job:
        jobs = {j: s for j, s in jobs.items() if j in args.job}
    if args.list:
        for job, steps in jobs.items():
            for step in steps:
                print(f"{job}: {step['name']}")
        for what, why in skipped:
            print(f"CI only: {what} ({why})")
        return 0

    common = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir"))
    head, dirty = git("rev-parse", "HEAD"), git("status", "--porcelain")
    logs = Path(tempfile.mkdtemp(prefix="dry-check-"))
    print(f"check_all: logs in {logs}", flush=True)
    env, rows, lock = prepare(common / "dry-check-tools"), [], threading.Lock()
    lanes = [threading.Thread(target=run_lane, args=(lane, jobs, env, logs, rows, lock)) for lane in LANES]
    for t in lanes:
        t.start()
    for t in lanes:
        t.join()

    bad = [r for r in rows if r[2] != "PASS"]
    ran = len(rows) == sum(len(s) for s in jobs.values())
    print()
    for job, name, verdict, _, log in bad:
        print(f"{verdict}  {job}: {name}" + (f"  ({log})" if log else ""))
        if log:
            print("\n".join("    " + l for l in log.read_text(errors="replace").splitlines()[-15:]))
    for what, why in skipped:
        print(f"CI only  {what} ({why})")
    if bad or not ran:
        print(f"check_all: {len(bad)} of {len(rows)} steps did not pass")
        return 1
    print(f"check_all: all {len(rows)} steps passed")
    if args.job:
        print("check_all: only some jobs ran, no stamp written")
    elif dirty or git("status", "--porcelain") or git("rev-parse", "HEAD") != head:
        print("check_all: the tree was not clean or HEAD moved during the run, no stamp written")
    else:
        (common / "dry-checked").mkdir(exist_ok=True)
        stamp = {"at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
                 "steps": [f"{j}: {n}" for j, n, *_ in sorted(rows, key=lambda r: r[:2])],
                 "ci_only": [w for w, _ in skipped]}
        (common / "dry-checked" / head).write_text(json.dumps(stamp, indent=1) + "\n")
        print(f"check_all: stamp written for {head[:12]}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
