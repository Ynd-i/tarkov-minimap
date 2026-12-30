"""Independently recompute measured process totals from the original sampler rows."""

import csv
import json
import math
import statistics
import sys
from collections import defaultdict
from pathlib import Path


def parse_csv(file):
    with open(file, encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def near(got, target):
    assert math.isclose(got, target, abs_tol=1e-5), (got, target)


def check_trial(folder, rows):
    events = {
        line.split("\t")[1]: int(line.split("\t")[0])
        for line in (folder / "events.tsv").read_text(encoding="utf-8").splitlines()
    }
    cpus = parse_csv(folder / "system.csv")
    counters = parse_csv(folder / "processes.csv")
    engines = parse_csv(folder / "gpu.csv")
    log = (folder / "sampler-log.txt").read_text(encoding="utf-8")
    assert "playerPixel=visible" in log and log.strip().endswith("exit=0")
    root_pid = int(log.split("root=")[-1].split(" ")[0])
    ids = {root_pid}
    electron = folder.name.endswith("-electron")
    if electron:
        status = json.loads((folder / "engine.json").read_text(encoding="utf-8"))
        ids = {int(p["pid"]) for p in status["processes"]}
        assert len(ids) == 4 and root_pid in ids
        assert {p["type"] for p in status["processes"]} == {"Browser", "Tab", "Utility", "GPU"}
    assert len(rows) == 4 and {r["phase"] for r in rows} == {"static", "pan", "move", "tray"}
    for row in rows:
        stage = row["phase"]
        start = events[stage + "-begin"] + 200
        end = events[stage + "-end"] - 100
        use = [s for s in cpus if start <= int(s["wallMs"]) <= end]
        assert len(use) >= 10, (folder, stage, len(use))
        procs = {s["seq"]: [p for p in counters if p["seq"] == s["seq"]] for s in use}
        ram = []
        pdh = []
        for i, children in procs.items():
            assert {int(p["pid"]) for p in children} == ids, (i, children, ids)
            assert all(p["error"] == "0" for p in children)
            ram.append(sum(int(p["privateWS"]) for p in children) / 2**20)
            pdh.append(sum(int(p["pdhPrivateWS"]) for p in children) / 2**20)
        near(statistics.median(ram), float(row["RAM_private_MiB"]))
        near(max(ram), float(row["max_observed_RAM_private_MiB"]))
        total_cpu = total_time = total_gpu = 0
        no_engine = 0
        for a, b in zip(use, use[1:]):
            dt = (int(b["qpc"]) - int(a["qpc"])) / int(b["freq"])
            assert dt > 0 and int(b["cpus"]) == 6
            total_time += dt
            first = {int(p["pid"]): int(p["cpu100ns"]) for p in procs[a["seq"]]}
            last = {int(p["pid"]): int(p["cpu100ns"]) for p in procs[b["seq"]]}
            assert all(last[pid] >= first[pid] for pid in ids)
            total_cpu += sum(last[pid] - first[pid] for pid in ids) / 1e7
            active = defaultdict(float)
            for e in engines:
                if e["seq"] != b["seq"] or e["metric"] != "busy":
                    continue
                assert int(e["pid"]) in ids
                key = e["instance"].split("_luid_")[1].lower()
                active[key] += float(e["value"])
            if not active:
                assert stage == "tray" and not electron
                no_engine += 1
            total_gpu += dt * max(active.values(), default=0)
        near(total_cpu / total_time / 6 * 100, float(row["CPU_pct_of_VM"]))
        near(total_gpu / total_time, float(row["GPU_pct_busiest_engine"]))
        near(total_time, float(row["measured_seconds"]))
        near(statistics.median(abs(a - b) for a, b in zip(ram, pdh)), float(row["median_PDH_diff_MiB"]))
        assert abs(statistics.median(ram) - statistics.median(pdh)) < 2.0
        assert abs(total_time - (int(use[-1]["wallMs"]) - int(use[0]["wallMs"])) / 1000) < 0.15
        if stage in ("move", "pan"):
            assert int(row["updates"]) == 400
            assert int(row["zoom_changes"]) == (4 if stage == "move" else 0)
        assert int(row["intervals"]) == len(use) - 1
        assert int(row["intervals_without_GPU_engine"]) == no_engine
    print(folder.name, "OK", len(rows), "phases", len(ids), "processes",
          sum(int(r["intervals"]) for r in rows), "intervals")


def main(root):
    rows = parse_csv(root / "trials.csv")
    assert len(rows) == 48, "Expected six pairs of four measured phases"
    trials = {r["trial"] for r in rows}
    assert len(trials) == 12
    directories = [d for d in (root / "evidence").glob("*-output/*-*") if d.is_dir() and d.name in trials]
    assert len(directories) == len(trials) and {d.name for d in directories} == trials
    for folder in sorted(directories):
        check_trial(folder, [r for r in rows if r["trial"] == folder.name])
    print("All", len(rows), "phase summaries reconciled against raw PID, time, RAM and GPU records.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Run python check_readings.py RESULTS-DIR with assertions enabled")
    main(Path(sys.argv[1]))
