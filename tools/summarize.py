"""Summarize tagged fixture input by case and step with nearest-rank percentiles."""

import csv
import math
from collections import defaultdict
from pathlib import Path

EVIDENCE = Path("evidence")
WARMUP = 32
MIN_TRIALS = 1000
PERCENTILES = (0.50, 0.95, 0.99, 0.999, 1)
CASE_STEPS = {
    "no_hook": 2,
    "no_hook_conflict": 4,
    "single": 2,
    "conflict": 4,
    "reverse": 4,
    "vertical": 4,
    "vertical_reverse": 4,
    "both_pairs": 8,
    "repeat_held": 6,
    "held_before_off": 2,
    "disable_release": 1,
    "off_releases": 2,
    "off": 4,
    "neutral": 4,
    "focus_change": 1,
    "session_messages": 1,
    "missing_release_press": 1,
    "missing_release_rearm": 1,
    "hook_reinstall": 1,
}
CONTROL_CASES = {"focus_change", "session_messages", "hook_reinstall"}
NO_CALLBACK = {"no_hook", "no_hook_conflict", "disable_release", "off_releases", "off"}


def summarize(source, output):
    groups = defaultdict(list)
    failed = False
    for row in csv.DictReader(source):
        failed |= row["ok"] != "true"
        if int(row["trial"]) >= WARMUP:
            groups[row["case"], int(row["step"])].append(row)

    writer = csv.writer(output)
    writer.writerow(
        ["case", "step", "measurement_us", "samples", "missing", "failed",
         "p50", "p95", "p99", "p99.9", "max"]
    )
    for case, steps in CASE_STEPS.items():
        if case == "repeat_held" and (case, 0) not in groups and ("rapid", 0) in groups:
            case, steps = "rapid", 4  # Older reports used the repeated conflict fixture.
        fields = ["control_us"] if case in CONTROL_CASES else ["delivery_us"]
        if case not in CONTROL_CASES | NO_CALLBACK:
            fields.append("callback_us")
        for step in range(steps):
            rows = groups[case, step]
            trials = {int(row["trial"]) for row in rows}
            failures = sum(row["ok"] != "true" for row in rows)
            failed |= len(trials) < MIN_TRIALS or len(trials) != len(rows)
            for field in fields:
                values = sorted(float(row[field]) for row in rows if row["ok"] == "true" and row[field])
                missing = len(rows) - len(values)
                percentiles = [values[math.ceil(q * len(values)) - 1] for q in PERCENTILES] if values else [""] * 5
                writer.writerow([case, step, field, len(values), missing, failures, *percentiles])
                failed |= missing != 0
    return not failed


if __name__ == "__main__":
    with (EVIDENCE / "selftest.csv").open(newline="", encoding="utf-8-sig") as source:
        with (EVIDENCE / "percentiles.csv").open("w", newline="", encoding="utf-8") as output:
            if not summarize(source, output):
                raise SystemExit("Self-test failed or the retained sample is incomplete")
