#!/usr/bin/env python3
"""Run CI's checks locally, reading the steps from .github/workflows/ci.yml so the two cannot drift.

  tools/check_all.py                 every job that can run here
  tools/check_all.py --job core      only the named job (repeatable)
  tools/check_all.py --list          print what would run and what is left to CI

The steps that need no build and take seconds (CHEAP) run first, the format check of a mixed step too; if one
fails, every one of them is still run and listed, and nothing else starts. Only one run a worktree.

Then jobs run side by side in lanes; the jobs of one lane share build outputs, so they run in order. The
steps of a job run in CI's order and stop at a failure unless CI continues there. The Rust version is
CI's; Node and Python are the local ones. Pinned tools that CI installs with `cargo install` or `pip`
go to a private folder, never to ~/.cargo or the system.

A full run in which every step passed writes the stamp
<git common dir>/dry-checked/<commit>, if the tree was clean at the start and at the end and HEAD did not move.
A file changed and put back during the run is not seen. tools/hooks/pre-push asks for it. What only CI can run (Lean,
the LinuxCNC and KRL interpreters) is listed at the end and is not covered by the stamp.

Needs ruby (its standard YAML reader; tools/check_dependabot_policy.rb needs it too), cargo and node.
Exit: 0 every step passed, 1 a step failed, 2 usage or environment error.
"""
import argparse
import fcntl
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

# Jobs that write web/pkg-node, web/node_modules, sdk/ts or docs/site are in the first lane; core is
# one of them, because a workspace test builds web/pkg-node. Cargo itself locks target/.
LANES = [
    ["core", "wasm", "ts-sdk", "docs-site", "docs"],
    ["python-sdk", "verify-runner", "cloud", "bench"],
    ["test-weakening", "spec-vectors", "services-cloud", "license-issuer", "security", "formal-assurance"],
]
SETUP_ACTIONS = ("actions/cache", "actions/checkout", "actions/setup-node", "actions/setup-python",
                 "dtolnay/rust-toolchain")
CI_ONLY_JOBS = {
    "linuxcnc": "needs the LinuxCNC interpreter (tools/linuxcnc_check.sh)",
    "klipper": "builds Klipper, on Linux only (tools/klipper_check.sh)",
    "krl": "needs a JRE and the external grammar (tools/krl_check.sh)",
}
FORMAT = re.compile(r"cargo fmt( --all)? --check")
CHEAP = re.compile(FORMAT.pattern + r"|python3 tools/metrics\.py check|python3 tools/check_system\.py|"
                   r"base=\$\(bash tools/test_weakening_base\.sh\)\n\s*python3 tools/check_test_weakening\.py .*(\\\n.*)*")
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
        for key in ("defaults", "container", "services"):
            if key in spec or key in workflow:
                raise RuntimeError(f"{job}: tools/check_all.py does not support `{key}`")
        for step in spec.get("steps", []):
            name = step.get("name") or step.get("uses") or step["run"].split("\n")[0]
            if "run" not in step:
                if "lean-action" in step["uses"]:
                    skipped.append((f"{job}: {name}", "needs the Lean toolchain (formal/)"))
                elif not step["uses"].startswith(SETUP_ACTIONS):
                    skipped.append((f"{job}: {name}", "is a GitHub action"))
                continue
            if "shell" in step:
                raise RuntimeError(f"{job}: {name}: tools/check_all.py does not support `shell`")
            if name in CI_ONLY_STEPS:
                skipped.append((f"{job}: {name}", CI_ONLY_STEPS[name]))
                continue
            if name == "gate summary":  # only prints the outcome of CI's own steps
                continue
            if "${{" in step["run"]:
                raise RuntimeError(f"{job}: {name}: the command uses a workflow expression; pass it through env")
            env = {**(workflow.get("env") or {}), **(spec.get("env") or {}), **(step.get("env") or {})}
            for key, value in env.items():
                if re.search(r"\$\{\{(?!\s*github\.)", str(value)):
                    raise RuntimeError(f"{job}: {name}: {key} uses an expression a local run cannot give")
            steps.append({"name": name, "cmd": step["run"], "dir": step.get("working-directory", "."),
                          "env": env,
                          "go_on": bool(step.get("continue-on-error"))})
        jobs[job] = steps
    known = {j for lane in LANES for j in lane}
    unknown = sorted(set(jobs) - known)
    if unknown:
        raise RuntimeError(f"jobs in no lane of tools/check_all.py: {', '.join(unknown)}")
    return jobs, skipped


def toolchain(workflow):
    """The one Rust version CI pins."""
    found = {str(step["with"]["toolchain"]) for spec in workflow["jobs"].values() for step in spec.get("steps", [])
             if step.get("uses", "").startswith("dtolnay/rust-toolchain")}
    if len(found) != 1:
        raise RuntimeError(f"expected one Rust toolchain in {WORKFLOW}, found {sorted(found)}")
    return found.pop()


def step_env(step, base):
    env = dict(base)
    for key, value in step["env"].items():
        value = str(value).replace("${{ github.workspace }}", str(ROOT))
        if "${{" not in value:  # the rest describe a GitHub event, which a local run has none of
            env[key] = value
    return env


def prepare(tools, rust):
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
        "RUSTUP_TOOLCHAIN": rust,
        "RUSTC_WRAPPER": "",  # CI has none, and sccache refuses the incremental mutation builds
        "GITHUB_STEP_SUMMARY": os.devnull,
    })
    return env


def cheap_first(jobs):
    """-> ([(job, step)] to run before all others, {job: [step]} left). A step that does more than check the
    format stays where it is, whole, and only its format lines are also run first."""
    first, rest = [], {}
    for job, steps in jobs.items():
        rest[job] = []
        for step in steps:
            if CHEAP.fullmatch(step["cmd"].strip()):
                first.append((job, step))
                continue
            rest[job].append(step)
            lines = [x for x in step["cmd"].splitlines() if FORMAT.fullmatch(x.strip())]
            if lines:
                first.append((job, {**step, "name": f"{step['name']} (format, run early)", "cmd": "\n".join(lines)}))
    return first, rest


def run_step(job, step, log, env, rows, lock):
    """Run one step, record it, and say whether it failed."""
    start = time.time()
    with open(log, "w") as out:
        try:
            code = subprocess.run(["bash", "-e", "-c", step["cmd"]], cwd=ROOT / step["dir"],
                                  env=step_env(step, env), stdout=out, stderr=subprocess.STDOUT,
                                  stdin=subprocess.DEVNULL).returncode
        except OSError as e:  # for example a step folder that does not exist
            out.write(f"{e}\n")
            code = 1
    verdict = "FAIL" if code else "PASS"
    with lock:
        rows.append((job, step["name"], verdict, int(time.time() - start), log, None))
        print(f"{verdict}  {int(time.time() - start):4d}s  {job}: {step['name']}", flush=True)
    return code != 0


def not_run(job, step, why, rows, lock):
    with lock:
        rows.append((job, step["name"], "NOT RUN", 0, None, why))


def run_lane(lane, jobs, env, logs, rows, lock):
    for job in lane:
        stop = None
        for n, step in enumerate(jobs.get(job, []), 1):
            if stop:
                not_run(job, step, stop, rows, lock)
            elif run_step(job, step, logs / f"{job}-{n:02d}.log", env, rows, lock) and not step.get("go_on"):
                stop = f"{job}: {step['name']} failed"


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--job", action="append", default=[])
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args(argv)
    try:
        workflow = load_workflow(ROOT / WORKFLOW)
        (jobs, skipped), rust = plan(workflow), toolchain(workflow)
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

    gitdir = Path(git("rev-parse", "--path-format=absolute", "--git-dir"))
    with open(gitdir / "dry-check.lock", "a") as held:   # the lock goes with the process, however it ends
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("check_all: another run is active in this worktree", file=sys.stderr)
            return 2
        return run(args, jobs, skipped, rust)


def moved():
    """What changes when HEAD moves, also when it comes back."""
    return git("rev-parse", "HEAD"), git("reflog", "show", "--format=%H %gs", "HEAD")


def run(args, jobs, skipped, rust):
    common = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir"))
    before, dirty = moved(), git("status", "--porcelain")
    head = before[0]
    logs = Path(tempfile.mkdtemp(prefix="dry-check-"))
    print(f"check_all: logs in {logs}", flush=True)
    env, rows, lock = prepare(common / "dry-check-tools", rust), [], threading.Lock()
    first, rest = cheap_first(jobs)
    failed = [run_step(job, step, logs / f"first-{n:02d}-{job}.log", env, rows, lock) for n, (job, step) in enumerate(first, 1)]
    if any(failed):
        for job, steps in rest.items():
            for step in steps:
                not_run(job, step, "a cheap step failed", rows, lock)
    else:
        lanes = [threading.Thread(target=run_lane, args=(lane, rest, env, logs, rows, lock)) for lane in LANES]
        for t in lanes:
            t.start()
        for t in lanes:
            t.join()

    bad = [r for r in rows if r[2] != "PASS"]
    ran = len(rows) == len(first) + sum(len(s) for s in rest.values())
    print()
    for job, name, verdict, _, log, why in bad:
        print(f"{verdict}  {job}: {name}  ({log or why})")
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
    elif dirty or git("status", "--porcelain") or moved() != before:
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
