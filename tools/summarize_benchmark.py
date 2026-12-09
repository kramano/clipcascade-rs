"""Validate raw observations and regenerate aggregate CSV/Markdown tables."""
import argparse
from collections import defaultdict
import csv
import gzip
import json
import math
from pathlib import Path
import statistics


def read_csv(path):
    opener = path.open if path.exists() else Path(str(path) + ".gz").open
    if not path.exists():
        with gzip.open(str(path) + ".gz", "rt") as f:
            return list(csv.DictReader(f))
    with opener() as f:
        return list(csv.DictReader(f))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory", type=Path)
    args = p.parse_args()
    identity = json.loads((args.directory / "identity.json").read_text())
    folders = sorted(args.directory.glob("[1-5]-*"))
    assert {f.name for f in folders} == {f"{i}-{impl}" for i in range(1, identity["repeats"] + 1)
                                       for impl in ("java", "rust")}
    expected_phases = {"first_delivery", "idle_0", "idle_4", "idle_32",
                       "step_200", "step_800", "step_2000", "recovery_0", "recovery_1", "recovery_2"}
    expected_phases |= {f"{prefix}_{codec}_{kind}" for prefix in ("warm", "fixed")
                        for codec in ("json", "ccb1") for kind in ("text", "image", "files")}
    groups, stats, totals, stability = defaultdict(list), [], defaultdict(int), []
    for folder in folders:
        run = json.loads((folder / "run.json").read_text())
        phases = json.loads((folder / "phases.json").read_text())
        assert len(phases) == len(expected_phases) and {x["phase"] for x in phases} == expected_phases
        assert run["shutdown_clean"] and run["generator_exit_code"] == 0, folder
        impl = run["implementation"]
        raw = defaultdict(list)
        for row in read_csv(folder / "deliveries.csv"):
            raw[row["phase"]].append(row)
        resource_rows = read_csv(folder / "resources.csv")
        for phase in phases:
            if not phase["phase"].startswith("fixed_"):
                continue
            samples = sorted((r for r in resource_rows if r["phase"] == phase["phase"]),
                             key=lambda r: float(r["time"]))
            mid = (float(samples[0]["time"]) + float(samples[-1]["time"])) / 2
            for half, selection in ((1, [r for r in samples if float(r["time"]) < mid]),
                                    (2, [r for r in samples if float(r["time"]) >= mid])):
                first, last = selection[0], selection[-1]
                seconds = float(last["time"]) - float(first["time"])
                cpu = float(last["server_cpu_s"]) - float(first["server_cpu_s"])
                stability.append({"run": folder.name, "phase": phase["phase"], "half": half,
                                  "wall_s": seconds, "cpu_pct_one_core": 100 * cpu / seconds,
                                  "rss_start": first["server_rss_bytes"], "rss_end": last["server_rss_bytes"]})
        for phase in phases:
            name = phase["phase"]
            samples = [r for r in resource_rows if r["phase"] == name]
            for who in ("server", "generator"):
                values = [float(r[who + "_footprint_bytes"]) for r in samples]
                phase[who + "_footprint_median_bytes"] = statistics.median(values)
                phase[who + "_footprint_sampled_peak_bytes"] = max(values)
            groups[(name, impl)].append(phase)
            assert not phase.get("errors") and not phase.get("missing"), (folder, name)
            if "deliveries" in phase:
                rows = raw.pop(name)
                expected = round(phase["requested_publish_s"] * phase["requested_seconds"])
                keys = {(int(r["recipient"]), int(r["seq"])) for r in rows}
                assert len(rows) == len(keys) == phase["deliveries"] == expected * phase["fanout"]
                assert keys == {(recipient, seq) for recipient in range(1, phase["fanout"] + 1)
                                for seq in range(expected)}, (folder, name)
                for r in rows:
                    assert float(r["arrived"]) >= float(r["sent"]) >= float(r["due"])
                for prefix, clock in (("latency", "sent"), ("scheduled_latency", "due")):
                    times = sorted((float(r["arrived"]) - float(r[clock])) * 1000 for r in rows)
                    for pct in (50, 95, 99):
                        q = times[math.ceil(len(times) * pct / 100) - 1]
                        assert math.isclose(q, phase[f"{prefix}_p{pct}_ms"], abs_tol=1e-6)
                totals[impl] += len(rows)
        assert not raw
        first = phases[0]
        assert first["process_to_first_delivery_s"] > run["health_s"] > 0
        assert math.isclose(first["process_to_first_delivery_s"] - run["health_s"],
                            first["health_to_first_delivery_s"], abs_tol=1e-6)
        groups[("startup", impl)].append({"health_s": run["health_s"],
                       "first_delivery_s": first["process_to_first_delivery_s"]})
    # Each requested implementation/repeat must exist; never silently aggregate partial runs.
    for name, impl in groups:
        assert len(groups[(name, impl)]) == identity["repeats"], (name, impl)
        assert (name, "java") in groups and (name, "rust") in groups
        rows = groups[(name, "java")] + groups[(name, "rust")]
        for setting in ("codec", "kind", "payload_bytes", "connections", "fanout",
                        "requested_publish_s", "requested_seconds"):
            assert len({r.get(setting) for r in rows}) == 1, (name, setting)
    for (phase, impl), rows in groups.items():
        for metric in rows[0]:
            if metric in ("phase", "codec", "kind", "errors") or not isinstance(rows[0][metric], (float, int)):
                continue
            values = [row[metric] for row in rows]
            stats.append({"phase": phase, "implementation": impl, "metric": metric,
                          "n": len(values), "median": statistics.median(values),
                          "min": min(values), "max": max(values)})
    with (args.directory / "aggregate.csv").open("w") as f:
        writer = csv.DictWriter(f, fieldnames=stats[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(stats)
    with (args.directory / "stability.csv").open("w") as f:
        writer = csv.DictWriter(f, fieldnames=stability[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(stability)
    index = {(s["phase"], s["implementation"], s["metric"]): s for s in stats}
    def cell(phase, impl, metric, scale=1):
        s = index[(phase, impl, metric)]
        return f'{s["median"]/scale:.3f} [{s["min"]/scale:.3f}–{s["max"]/scale:.3f}]'
    def ratio(phase, metric):
        j, r = (index[(phase, impl, metric)]["median"] for impl in ("java", "rust"))
        return f"{r / j:.3f}" if j else "—"
    def label(metric, scale):
        return metric.replace("_bytes_s", "_MiB_s").replace("_bytes", "_MiB") if scale == 1048576 else metric
    tables = ["# Generated benchmark tables", "", "Median [min–max], three fresh processes per server.",
              "MiB = 2^20 bytes; CPU 100% = one core. RSS peaks are sampled at 5 Hz.", "",
              "| Phase / metric | Java | Rust | Rust/Java |", "|---|---:|---:|---:|"]
    selected = [("startup", "health_s", 1), ("startup", "first_delivery_s", 1)]
    for phase in ("idle_0", "idle_4", "idle_32", "recovery_0", "recovery_1", "recovery_2"):
        selected += [(phase, "server_rss_median_bytes", 1048576), (phase, "server_cpu_pct_one_core", 1)]
        selected += [(phase, "server_footprint_median_bytes", 1048576)]
    for phase, metric, scale in selected:
        tables.append(f"| {phase} / {label(metric, scale)} | {cell(phase, 'java', metric, scale)} | "
                      f"{cell(phase, 'rust', metric, scale)} | {ratio(phase, metric)} |")
    for phase, impl in groups:
        if impl != "java" or not phase.startswith(("fixed_", "step_")):
            continue
        tables += ["", f"## {phase}", "", "| Metric | Java | Rust | Rust/Java |", "|---|---:|---:|---:|"]
        for metric, scale in [("server_cpu_s", 1), ("server_cpu_pct_one_core", 1),
            ("server_rss_median_bytes", 1048576), ("server_rss_sampled_peak_bytes", 1048576),
            ("server_footprint_median_bytes", 1048576),
            ("deliveries_s", 1), ("payload_bytes_s", 1048576), ("body_bytes_s", 1048576),
            ("latency_p50_ms", 1), ("latency_p95_ms", 1), ("latency_p99_ms", 1),
            ("scheduled_latency_p99_ms", 1), ("generator_cpu_pct_one_core", 1),
            ("generator_rss_sampled_peak_bytes", 1048576), ("generator_send_lag_p99_ms", 1)]:
            tables.append(f"| {label(metric, scale)} | {cell(phase, 'java', metric, scale)} | "
                          f"{cell(phase, 'rust', metric, scale)} | {ratio(phase, metric)} |")
    (args.directory / "tables.md").write_text("\n".join(tables) + "\n")
    print(json.dumps({"validated_deliveries": totals, "aggregate_rows": len(stats)}, indent=2))


if __name__ == "__main__":
    main()
