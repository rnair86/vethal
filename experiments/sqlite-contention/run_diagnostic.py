"""Run the four-run collisions diagnostic for PR 8.

Full mode runs collisions four times for ten minutes each in this order:
  1. normal checkpoints
  2. checkpoints in the parent (--passive-checkpoint)
  3. normal checkpoints
  4. checkpoints in the parent (--passive-checkpoint)

Each run starts a separate probe process (probe.py) before the benchmark, then
saves the benchmark console, saves.csv, checkpoints.csv when present, and the
probe's probe.csv and io.csv under evidence/diagnostic-round/runN.

--trial-seconds N runs only the first configuration for N seconds and stops
both processes, writing to evidence/diagnostic-round/trial instead. It is for
checking the logs, not for a gate result.

All timestamps in the new logs use UTC Unix time; the benchmark console now
prints epoch_unix_ms for the test start, so saves.csv and checkpoints.csv can be
mapped onto the same clock.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

EXP_DIR = Path(__file__).resolve().parent
EXE = EXP_DIR / "target" / "release" / "sqlite-contention.exe"
CORPUS = EXP_DIR / "target" / "rg.jsonl"
WORK_DIR = EXP_DIR / "target"
EVIDENCE = EXP_DIR / "evidence" / "diagnostic-round"
PROBE_FILE = "target/diag-probe.bin"
STOP_FILE = "target/diag-probe.stop"


def remove_file(path):
    try:
        path.unlink()
    except FileNotFoundError:
        pass


def wait_for_probe_ready(out_dir, timeout=20.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        probe = out_dir / "probe.csv"
        io = out_dir / "io.csv"
        if probe.exists() and io.exists():
            try:
                with open(probe, "r", encoding="utf-8") as probe_handle:
                    p_first = probe_handle.readline()
                with open(io, "r", encoding="utf-8") as io_handle:
                    i_first = io_handle.readline()
                if p_first.startswith("cycle") and i_first.startswith("sample"):
                    return
            except OSError:
                pass
        time.sleep(0.05)
    raise RuntimeError("probe did not create probe.csv and io.csv headers")


def stop_probe(process, out_dir):
    (EXP_DIR / STOP_FILE).write_text("stop\n", encoding="utf-8")
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)
    remove_file(EXP_DIR / STOP_FILE)
    if process.returncode not in (0, None):
        error_text = ""
        console = out_dir / "probe-console.txt"
        if console.exists():
            error_text = console.read_text(encoding="utf-8", errors="replace")[-2000:]
        raise RuntimeError(
            f"probe exited {process.returncode}: {error_text}"
        )


def append_exit(path, code):
    with open(path, "a", encoding="utf-8") as handle:
        handle.write(f"exit={code}\n")


def run_one(label, mode, out_dir, trial_seconds=None):
    if out_dir.exists() and any(out_dir.iterdir()):
        raise RuntimeError(
            f"output directory already has files: {out_dir.relative_to(EXP_DIR)}"
        )
    out_dir.mkdir(parents=True, exist_ok=True)
    remove_file(EXP_DIR / STOP_FILE)
    remove_file(EXP_DIR / PROBE_FILE)

    probe_console = out_dir / "probe-console.txt"
    probe_args = [
        sys.executable,
        str(Path("probe.py")),
        "--out-dir",
        str(out_dir.relative_to(EXP_DIR)),
        "--probe-file",
        PROBE_FILE,
        "--stop-file",
        STOP_FILE,
    ]
    meta = [
        f"label={label}",
        f"mode={mode}",
        f"trial_seconds={trial_seconds if trial_seconds is not None else ''}",
    ]
    started = time.time_ns()
    with open(probe_console, "w", encoding="utf-8") as probe_err:
        probe = subprocess.Popen(
            probe_args,
            cwd=EXP_DIR,
            stdout=probe_err,
            stderr=probe_err,
        )
    try:
        wait_for_probe_ready(out_dir)
        probe_ready = time.time_ns()
        meta.append(f"probe_ready_unix_ns={probe_ready}")

        console_path = out_dir / "console.txt"
        harness_args = [
            str(EXE),
            "--workload",
            "collisions",
            "--work-dir",
            "target",
            "--corpus",
            "target/rg.jsonl",
        ]
        if mode == "parent":
            harness_args.insert(2, "--passive-checkpoint")
        harness_started = time.time_ns()
        meta.append(f"harness_started_unix_ns={harness_started}")
        with open(console_path, "w", encoding="utf-8") as console_out:
            harness = subprocess.Popen(
                harness_args,
                cwd=EXP_DIR,
                stdout=console_out,
                stderr=subprocess.STDOUT,
            )
            if trial_seconds is None:
                code = harness.wait()
            else:
                deadline = time.time() + trial_seconds
                while time.time() < deadline and harness.poll() is None:
                    time.sleep(0.1)
                if harness.poll() is None:
                    subprocess.run(
                        ["taskkill", "/PID", str(harness.pid), "/T", "/F"],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                        check=False,
                    )
                    try:
                        harness.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        harness.kill()
                        harness.wait(timeout=5)
                    meta.append("trial_killed=true")
                code = harness.returncode
        harness_finished = time.time_ns()
        meta.append(f"harness_finished_unix_ns={harness_finished}")
        meta.append(f"exit_code={code}")
        append_exit(console_path, code)
    finally:
        if "probe" in locals() and probe.poll() is None:
            try:
                stop_probe(probe, out_dir)
            except Exception:
                if probe.poll() is None:
                    probe.kill()
                    probe.wait(timeout=5)
                raise
    probe_stopped = time.time_ns()
    meta.append(f"probe_stopped_unix_ns={probe_stopped}")

    raw_match = None
    text = console_path.read_text(encoding="utf-8", errors="replace")
    for line in text.splitlines():
        match = re.search(r"raw=(.+)$", line)
        if match:
            raw_match = match.group(1).strip()
    if raw_match:
        raw_dir = (EXP_DIR / raw_match).parent
        saves = raw_dir / "saves.csv"
        if saves.exists():
            shutil.copy2(saves, out_dir / "saves.csv")
        checkpoints = raw_dir / "checkpoints.csv"
        if checkpoints.exists():
            shutil.copy2(checkpoints, out_dir / "checkpoints.csv")
        meta.append(f"raw_dir={raw_dir.relative_to(EXP_DIR).as_posix()}")
    if trial_seconds is None:
        if "epoch_unix_ms=" not in text:
            raise RuntimeError(f"{label}: console is missing epoch_unix_ms")
        if not (out_dir / "saves.csv").exists():
            raise RuntimeError(f"{label}: saves.csv was not copied")
    meta.append("status=complete")
    (out_dir / "meta.txt").write_text("\n".join(meta) + "\n", encoding="utf-8")

    probe_console_text = probe_console.read_text(
        encoding="utf-8", errors="replace"
    )
    if not probe_console_text.strip():
        remove_file(probe_console)


def ensure_build():
    env = os.environ.copy()
    env["CARGO_NET_OFFLINE"] = "true"
    result = subprocess.run(
        ["cargo", "build", "--release"],
        cwd=EXP_DIR,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    if result.returncode != 0:
        sys.stdout.write(result.stdout)
        raise RuntimeError("cargo build --release failed")
    if not EXE.exists():
        raise RuntimeError("release executable missing after build")
    if not CORPUS.exists():
        raise RuntimeError("target/rg.jsonl corpus missing")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--trial-seconds",
        type=int,
        default=None,
        help="run only configuration 1 briefly to check logs, then stop",
    )
    args = parser.parse_args()
    ensure_build()
    if args.trial_seconds is not None:
        run_one(
            "trial",
            "normal",
            EVIDENCE / "trial",
            trial_seconds=args.trial_seconds,
        )
        print("trial complete: evidence/diagnostic-round/trial")
        return
    plans = [
        ("run1", "normal"),
        ("run2", "parent"),
        ("run3", "normal"),
        ("run4", "parent"),
    ]
    for index, (label, mode) in enumerate(plans, start=1):
        print(f"starting {label} ({mode}) at {time.strftime('%H:%M:%S')}")
        run_one(label, mode, EVIDENCE / label)
        print(f"finished {label} ({mode}) at {time.strftime('%H:%M:%S')}")
    print("diagnostic runs complete: evidence/diagnostic-round/run1..run4")


if __name__ == "__main__":
    main()
