"""Summarize sanitized routing A/B phases; retains medians, ranges and pair ratios."""
import argparse
import csv
import gzip
import json
from pathlib import Path
import statistics


def audit_boundaries(directory, phases):
    path = directory / "resources.csv"
    stream = path.open() if path.exists() else gzip.open(str(path) + ".gz", "rt")
    with stream:
        rows = list(csv.DictReader(stream))
    by_time = {float(row["time"]): row for row in rows}
    for phase in phases:
        matches = []
        for first in rows:
            if first["phase"] != phase["phase"]:
                continue
            last = by_time.get(float(first["time"]) + phase["wall_s"])
            if last is not None and all(abs(float(last[w + "_cpu_s"]) - float(first[w + "_cpu_s"]) - phase[w + "_cpu_s"]) < 1e-10 for w in ("server", "generator")):
                matches.append((first, last))
        assert len(matches) == 1, (directory, phase["phase"], "ambiguous/missing phase boundaries")
        first, last = matches[0]
        for who in ("server", "generator"):
            for counter in ("instructions", "cycles"):
                field = who + "_" + counter
                assert int(last[field]) - int(first[field]) == phase[field], (directory, phase["phase"], field)


def summarize(root):
    rows = []
    for path in sorted(root.glob("*-*-*/phases.json")):
        repeat, level, variant = path.parent.name.split("-")
        meta = json.loads((path.parent / "run.json").read_text())
        assert meta["generator_exit_code"] == 0 and meta["shutdown_clean"]
        phases = json.loads(path.read_text())
        audit_boundaries(path.parent, phases)
        for phase in phases:
            if phase["phase"].startswith("warm_"):
                continue
            if phase["phase"] != "idle":
                assert phase["missing"] == 0 and not phase["errors"] and not phase["foreign_errors"]
                assert phase["deliveries"] == phase["attempted"] * 3
            rows.append({"repeat": int(repeat), "connections": int(level), "variant": variant, **phase})
    metrics = ["server_cpu_us_per_delivery", "server_cpu_us_per_delivery_idle_adjusted",
               "server_instructions_per_delivery", "server_instructions_per_delivery_idle_adjusted",
               "server_cpu_pct_one_core", "latency_p50_ms", "latency_p99_ms",
               "server_rss_median_bytes", "server_footprint_median_bytes",
               "generator_cpu_pct_one_core", "generator_rss_median_bytes", "generator_footprint_median_bytes",
               "generator_send_lag_p99_ms", "delivered_body_bytes", "deliveries", "control_messages"]
    groups = []
    for level in sorted({r["connections"] for r in rows}):
        for phase in sorted({r["phase"] for r in rows}):
            for variant in ("a", "b"):
                selected = [r for r in rows if r["connections"] == level and r["phase"] == phase and r["variant"] == variant]
                if not selected:
                    continue
                result = {"connections": level, "phase": phase, "variant": variant, "runs": len(selected)}
                for metric in metrics:
                    values = [r[metric] for r in selected if metric in r]
                    if values:
                        result[metric] = {"median": statistics.median(values), "min": min(values), "max": max(values)}
                groups.append(result)
    pairs = []
    for a in rows:
        if a["variant"] != "a" or a["phase"] == "idle":
            continue
        matches = [b for b in rows if b["variant"] == "b" and all(b[k] == a[k] for k in ("repeat", "connections", "phase"))]
        assert len(matches) == 1
        b = matches[0]
        pairs.append({k: a[k] for k in ("repeat", "connections", "phase")} | {
            metric + "_b_over_a": b[metric] / a[metric] for metric in (
                "server_cpu_us_per_delivery", "server_instructions_per_delivery", "latency_p99_ms")})
    return {"groups": groups, "pairs": pairs, "rows": rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    result = summarize(args.directory)
    (args.directory / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    rows = result["rows"]
    with (args.directory / "phases.csv").open("w") as f:
        writer = csv.DictWriter(f, fieldnames=list(dict.fromkeys(k for row in rows for k in row)), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    for group in result["groups"]:
        if group["phase"] != "idle":
            print(group["connections"], group["phase"], group["variant"],
                  {k: group[k] for k in ("server_cpu_us_per_delivery", "server_instructions_per_delivery", "latency_p99_ms")})


if __name__ == "__main__":
    main()
