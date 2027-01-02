#!/usr/bin/env python3
"""Automated play.log health & regression auditor for Tequila-FPS v1.0.0.

Scans every play.log in one or more batch/run directories and extracts silent
health counters (errors, warnings, guard/journal locks, Streamline waitCPUFence,
Out of order frames, RSYNC mismatches, mutex skips, PSO counts & longest compile,
deferred draws, waits for room, VRAM governor max level, jobs wake latency,
RenoDX.4 status, FG pictures/frame, max frame ms).
"""
from __future__ import annotations

import argparse
import glob
import json
import os
import re
import sys
from pathlib import Path
from typing import Any


def parse_play_log(log_path: Path) -> dict[str, Any]:
    text = log_path.read_text(encoding="utf-8", errors="replace")
    lines = text.splitlines()

    def count(pat: str) -> int:
        rx = re.compile(pat, re.IGNORECASE)
        return sum(1 for l in lines if rx.search(l))

    guard_locks = sum(
        1 for l in lines
        if "tequila-fps: master" not in l
        and re.search(r"guard or journal lock|journal\s+lock|database is locked", l, re.IGNORECASE)
    )
    wait_cpu_fence = count(r"waitCPUFence|Wait on gpu fence timed out")
    out_of_order = count(r"Out of order frame")
    rsync_mismatch = count(r"RSYNC: Rendered ID mismatch")
    mutex_skip = count(r"Couldn't lock the mutex on sync present")
    sl_100ms_reset = count(r"dlfgPresent\.cpp:1323|>100\.00ms|resetting.*100")
    rearms = count(r"DLSS's pictures are turned on anew|dlssg_rearm")
    false_1x = count(r"2x is asked for, and DLSS shows 1x")
    errors = count(r"\bERROR\b")
    renodx4 = count(r"RenoDX\.4 mapper") > 0

    # Pipelines tail
    pipe_lines = [l for l in lines if "PC renderer: pipelines:" in l]
    pso_made = 0
    pso_longest_ms = 0
    pso_deferred = 0
    if pipe_lines:
        tail = pipe_lines[-1]
        m = re.search(r"(\d+) made in \d+ ms of threads \(longest (\d+) ms\)", tail)
        if m:
            pso_made = int(m.group(1))
            pso_longest_ms = int(m.group(2))
        m2 = re.search(r"(\d+) deferred by wait budget", tail)
        if m2:
            pso_deferred = int(m2.group(1))

    # Files waits for room
    file_lines = [l for l in lines if "PC renderer: files:" in l]
    waits_for_room = 0
    if file_lines:
        m = re.search(r"(\d+) waits? for room", file_lines[-1])
        if m:
            waits_for_room = int(m.group(1))

    # VRAM governor max level
    gov_levels = [int(m.group(1)) for l in lines for m in [re.search(r"vram guard: level (\d+) of", l, re.IGNORECASE)] if m]
    vram_gov_max = max(gov_levels) if gov_levels else 0

    # Jobs wake latency max us
    wake_us = [float(m.group(1)) for l in lines for m in [re.search(r"up ([0-9.]+) us", l)] if m]
    jobs_wake_max_us = round(max(wake_us), 1) if wake_us else 0.0

    # FG pictures per frame samples
    fg_pics = [float(m.group(1)) for l in lines for m in [re.search(r"showed ([0-9.]+) pictures to each", l)] if m]
    fg_pics_min = round(min(fg_pics), 2) if fg_pics else None
    fg_pics_max = round(max(fg_pics), 2) if fg_pics else None

    # Recording median/p99
    rec_lines = [l for l in lines if "recording: 300 frames" in l]
    rec_meds = [float(m.group(1)) for l in rec_lines for m in [re.search(r"all done ([0-9.]+) ms", l)] if m]
    rec_p99s = [float(m.group(1)) for l in rec_lines for m in [re.search(r"99 of 100 ([0-9.]+)", l)] if m]

    # Tick-hold GPU dry ms/frame mean
    dry_vals = [
        float(m.group(1))
        for l in lines
        for m in [re.search(r"the card without work in \d+ frames,\s*([0-9.]+) ms per frame", l)]
        if m
    ]
    dry_ms = round(sum(dry_vals) / len(dry_vals), 2) if dry_vals else None

    # Busy-window page faults/frame mean & post-warmup background CPU max (%)
    pf_vals = [
        int(m.group(1))
        for l in lines
        for m in [re.search(r"per frame (\d+) page faults", l)]
        if m
    ]
    pf = round(sum(pf_vals) / len(pf_vals), 1) if pf_vals else None

    bg_vals = [
        max(0, int(m.group(2)) - int(m.group(1)))
        for l in lines
        for m in [re.search(r"this process (\d+)%, the PC (\d+)%", l)]
        if m
    ]
    bg_max = max(bg_vals[2:]) if len(bg_vals) > 2 else (max(bg_vals) if bg_vals else None)

    # Streamed memory pool lock peak wait (us)
    pool_us_vals = [
        int(m.group(1))
        for l in lines
        for m in [re.search(r"pool_lock_max_us=(\d+)", l)]
        if m
    ]
    pool_us = max(pool_us_vals) if pool_us_vals else None

    # Summary.json frame stats if alongside play.log
    summary_path = log_path.parent / "summary.json"
    avg_fps = None
    max_ms = None
    ge33 = None
    ge50 = None
    tag = log_path.parent.name
    if summary_path.is_file():
        try:
            s = json.loads(summary_path.read_text(encoding="utf-8"))
            tag = s.get("tag", tag)
            pooled = s.get("frames", {}).get("pooled", {})
            avg_fps = pooled.get("avg_fps")
            max_ms = pooled.get("max_ms")
            ge33 = pooled.get("hitches_ge33")
            ge50 = pooled.get("hitches_ge50")
        except Exception:
            pass

    return {
        "run_dir": str(log_path.parent),
        "tag": tag,
        "avg_fps": round(avg_fps, 2) if avg_fps is not None else None,
        "max_ms": round(max_ms, 2) if max_ms is not None else None,
        "ge33": ge33,
        "ge50": ge50,
        "errors": errors,
        "guard_locks": guard_locks,
        "wait_cpu_fence": wait_cpu_fence,
        "out_of_order": out_of_order,
        "rsync_mismatch": rsync_mismatch,
        "mutex_skip": mutex_skip,
        "sl_100ms_reset": sl_100ms_reset,
        "rearms": rearms,
        "false_1x": false_1x,
        "fg_pics_min": fg_pics_min,
        "fg_pics_max": fg_pics_max,
        "renodx4": renodx4,
        "pso_made": pso_made,
        "pso_longest_ms": pso_longest_ms,
        "pso_deferred": pso_deferred,
        "waits_for_room": waits_for_room,
        "vram_gov_max": vram_gov_max,
        "jobs_wake_max_us": jobs_wake_max_us,
        "rec_med_avg_ms": round(sum(rec_meds) / len(rec_meds), 2) if rec_meds else None,
        "rec_p99_max_ms": round(max(rec_p99s), 2) if rec_p99s else None,
        "dry_ms": dry_ms,
        "pf": pf,
        "bg_max": bg_max,
        "pool_us": pool_us,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Audit play.log health across Tequila benchmark runs.")
    ap.add_argument("paths", nargs="+", help="Batch dirs, run dirs, or play.log paths")
    ap.add_argument("--out-json", type=Path, default=None)
    args = ap.parse_args()

    logs: list[Path] = []
    for raw in args.paths:
        p = Path(raw)
        if p.is_file() and p.name == "play.log":
            logs.append(p)
        elif p.is_dir():
            direct = p / "play.log"
            if direct.is_file():
                logs.append(direct)
            else:
                logs.extend(sorted(p.glob("*/play.log")))

    if not logs:
        print("No play.log files found.", file=sys.stderr)
        return 1

    results = [parse_play_log(lp) for lp in logs]
    hdr = (
        f"{'tag':16s} {'fps':>5s} {'maxms':>6s} {'err':>3s} {'glk':>3s} {'wcf':>3s} "
        f"{'ooo':>3s} {'rsy':>3s} {'rm':>2s} {'1x':>2s} {'pso':>5s} {'def':>3s} "
        f"{'wrm':>3s} {'gov':>3s} {'rec':>5s} {'dry_ms':>6s} {'pf':>5s} {'bg_max':>6s} {'pool_us':>7s} {'fg'}"
    )
    print(hdr)
    print("-" * len(hdr))
    bad = 0
    for r in results:
        fps_s = f"{r['avg_fps']:5.2f}" if r["avg_fps"] is not None else "  n/a"
        max_s = f"{r['max_ms']:6.1f}" if r["max_ms"] is not None else "   n/a"
        rec_s = f"{r['rec_med_avg_ms']:5.2f}" if r["rec_med_avg_ms"] is not None else "  n/a"
        dry_s = f"{r['dry_ms']:6.2f}" if r["dry_ms"] is not None else "   n/a"
        pf_s = f"{r['pf']:5.1f}" if r["pf"] is not None else "  n/a"
        bg_s = f"{r['bg_max']:5d}%" if r["bg_max"] is not None else "   n/a"
        pool_s = f"{r['pool_us']:7d}" if r["pool_us"] is not None else "    n/a"
        fg_s = f"{r['fg_pics_min']}-{r['fg_pics_max']}" if r["fg_pics_min"] is not None else "-"
        print(
            f"{r['tag']:16s} {fps_s} {max_s} {r['errors']:3d} {r['guard_locks']:3d} "
            f"{r['wait_cpu_fence']:3d} {r['out_of_order']:3d} {r['rsync_mismatch']:3d} "
            f"{r['rearms']:2d} {r['false_1x']:2d} {r['pso_made']:5d} {r['pso_deferred']:3d} "
            f"{r['waits_for_room']:3d} {r['vram_gov_max']:3d} {rec_s} "
            f"{dry_s} {pf_s} {bg_s} {pool_s} {fg_s}"
        )
        if (
            r["errors"] > 0
            or r["guard_locks"] > 0
            or r["wait_cpu_fence"] > 0
            or r["out_of_order"] > 0
            or r["rsync_mismatch"] > 0
            or r["rearms"] > 0
            or r["false_1x"] > 0
        ):
            bad += 1

    if args.out_json:
        args.out_json.parent.mkdir(parents=True, exist_ok=True)
        args.out_json.write_text(json.dumps(results, indent=2), encoding="utf-8")
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main())
