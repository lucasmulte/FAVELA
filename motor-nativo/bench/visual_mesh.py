#!/usr/bin/env python3
"""Visual Mesh QA analyzer for Tequila Native benchmarks (Burst + Single-Shot).

Supports:
  * Burst Mode (>= 4 consecutive frames per zone):
      - 32x18 tile-grid ABA Temporal Flicker Energy:
            aba(t) = max(0, min(|I_t - I_{t-1}|, |I_t - I_{t+1}|) - |I_{t+1} - I_{t-1}|)
        producing mean_aba, p99_aba, worst_tile_aba, and cand_vs_stock_ratio.
      - Pixelwise Temporal-Median background extraction (erases passing traffic,
        birds, planes) followed by full 32x18 Pixelmesh parity analysis.
  * Single-Shot Mode (1 PNG per zone, e.g. stock-v1.0.0 vs candidate):
      - 32x18 tile SSIM, luma/chroma drift, contrast ratio, Sobel sharpness ratio,
        10%-outlier-trimmed tile diff/SSIM (ignoring top 10% transient actor tiles),
        and 8x8 pixel black-tile detector (black_tiles == 0).
  * Zero-Token Escalation Output:
      - Always writes compact JSON summary (`PASS` | `FAIL`, per-zone metrics,
        worst tile coordinates, defect classification).
      - Only renders a 3-panel diff PNG (`Stock | Candidate | Diff/ABA Heatmap`
        with red bounding box on the worst tile) when `status == "FAIL"` or
        `--always-render-diff` is passed.

Uses only Python stdlib + numpy + Pillow (PIL).
"""
from __future__ import annotations

import argparse
import json
import math
import re
import sys
import tempfile
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image, ImageDraw

GRID_COLS = 32
GRID_ROWS = 18
BLACK_TILE_PX = 8
MIN_BURST_FRAMES = 4

# Pass/fail thresholds calibrated against real 4K Tequila Native v0.8.2/v1.0.0 shots.
THRESHOLDS: dict[str, float] = {
    "min_trimmed_ssim": 0.85,
    "max_trimmed_tile_mad": 0.045,
    "max_luma_drift": 0.045,
    "max_abs_luma_drift": 0.055,
    "max_chroma_drift": 0.045,
    "min_contrast_ratio": 0.72,
    "min_contrast_ratio_hard": 0.65,
    "min_sobel_sharpness_ratio": 0.80,
    "min_sobel_p10_ratio": 0.65,
    "max_sobel_sharpness_ratio": 1.35,
    "black_tile_cand_p90_rgb": 0.025,      # p90 < ~6.4 / 255 across 8x8x3 block values
    "black_tile_stock_min_luma": 0.04,     # > ~10 / 255 mean luma in stock
    "black_tile_min_luma_drop": 0.035,     # stock_mean_y - cand_mean_y > 0.035
    "aba_min_worst_tile": 0.025,
    "aba_min_mean": 0.008,
    "aba_ratio_fail": 2.0,
    "aba_worst_delta_floor": 0.015,
    "aba_mean_delta_floor": 0.004,
    "cluster_tile_max_ssim": 0.45,
    "cluster_tile_severe_max_ssim": 0.30,
    "cluster_tile_min_mad_floor": 0.02,
    "cluster_tile_min_mad_rel_luma": 0.35,
    "cluster_min_tiles": 3,
    "cluster_severe_min_tiles": 2,
    "burst_trim_frac": 0.02,
    "single_shot_trim_frac": 0.10,
}

_ZONE_INDEX_RE = re.compile(r"^(?:zone|z)?0*([1-9]\d*)(?:$|[_\-].*)", re.IGNORECASE)
_ZONE_SLUG_RE = re.compile(r"^(?:zone|z)?\d+[_\-].+", re.IGNORECASE)


def _natural_key(text: str) -> list[Any]:
    return [int(tok) if tok.isdigit() else tok.lower() for tok in re.split(r"(\d+)", text)]


def _canonical_zone_index(zone_key: str) -> int | None:
    """Extract leading 1-based zone index from keys like `zone01` or `01_downtown-end-day`."""
    m = _ZONE_INDEX_RE.match(zone_key.strip())
    return int(m.group(1)) if m else None


def _match_zone_keys(
    stock_zones: dict[str, list[Path]],
    cand_zones: dict[str, list[Path]],
) -> tuple[list[tuple[str, str, str]], list[str], list[str]]:
    """Match zone keys between stock and candidate directories.

    Exact matches are preserved verbatim (keeping same-format runs intuitive).
    Remaining unmatched keys are canonicalized by their leading 1-based zone index
    so single-shot (`zone01`) and burst (`01_<name>`) directories match cleanly.
    Returns `(matched_triples, missing_in_cand, extra_in_cand)` where each matched
    triple is `(display_label, stock_key, cand_key)`.
    """
    stock_keys = set(stock_zones)
    cand_keys = set(cand_zones)

    exact = stock_keys & cand_keys
    used_labels: set[str] = set(exact)
    matched: list[tuple[str, str, str]] = [(k, k, k) for k in exact]

    rem_stock = stock_keys - exact
    rem_cand = cand_keys - exact

    stock_by_idx: dict[int, list[str]] = {}
    for sk in rem_stock:
        idx = _canonical_zone_index(sk)
        if idx is not None:
            stock_by_idx.setdefault(idx, []).append(sk)

    cand_by_idx: dict[int, list[str]] = {}
    for ck in rem_cand:
        idx = _canonical_zone_index(ck)
        if idx is not None:
            cand_by_idx.setdefault(idx, []).append(ck)

    matched_stock: set[str] = set(exact)
    matched_cand: set[str] = set(exact)

    for idx in sorted(set(stock_by_idx) & set(cand_by_idx)):
        s_list = stock_by_idx[idx]
        c_list = cand_by_idx[idx]
        if len(s_list) != 1 or len(c_list) != 1:
            continue
        sk, ck = s_list[0], c_list[0]
        s_has_slug = bool(_ZONE_SLUG_RE.match(sk))
        c_has_slug = bool(_ZONE_SLUG_RE.match(ck))
        if c_has_slug and not s_has_slug:
            label = ck
        elif s_has_slug and not c_has_slug:
            label = sk
        elif len(ck) > len(sk):
            label = ck
        else:
            label = sk
        if label in used_labels:
            label = f"zone{idx:02d}"
        used_labels.add(label)
        matched.append((label, sk, ck))
        matched_stock.add(sk)
        matched_cand.add(ck)

    def _sort_key(item: tuple[str, str, str]) -> tuple[int, list[Any]]:
        lbl, sk, ck = item
        idx = _canonical_zone_index(lbl)
        if idx is None:
            idx = _canonical_zone_index(sk)
        if idx is None:
            idx = _canonical_zone_index(ck)
        return (idx if idx is not None else 10**9, _natural_key(lbl))

    matched.sort(key=_sort_key)
    missing_in_cand = sorted(stock_keys - matched_stock, key=_natural_key)
    extra_in_cand = sorted(cand_keys - matched_cand, key=_natural_key)
    return matched, missing_in_cand, extra_in_cand


def resolve_shots_dir(path: Path) -> Path:
    """Accept either a run directory containing `shots/` or a direct PNG directory."""
    if not path.is_dir():
        raise FileNotFoundError(f"directory not found: {path}")
    direct_pngs = list(path.glob("*.png"))
    if direct_pngs:
        return path
    sub = path / "shots"
    if sub.is_dir():
        return sub
    return path


def discover_zones(root: Path, burst_size: int = 16) -> dict[str, list[Path]]:
    """Group PNG files under `root` into `{zone_name: [sorted_frame_paths]}`."""
    shots_dir = resolve_shots_dir(root)

    # Case 1: per-zone subdirectories containing PNGs (e.g. shots/zone01/f000.png).
    subdirs = sorted(
        (d for d in shots_dir.iterdir() if d.is_dir()),
        key=lambda p: _natural_key(p.name),
    )
    subdir_zones: dict[str, list[Path]] = {}
    for d in subdirs:
        pngs = sorted(d.glob("*.png"), key=lambda p: _natural_key(p.name))
        if pngs:
            subdir_zones[d.name] = pngs[:burst_size] if burst_size > 0 else pngs
    if subdir_zones:
        return subdir_zones

    # Case 2: flat PNGs in shots_dir.
    pngs = sorted(shots_dir.glob("*.png"), key=lambda p: _natural_key(p.name))
    if not pngs:
        return {}

    # Pattern A: explicit burst/frame token, e.g. zone01_f000.png, downtown_frame03.png, z1-burst05.png
    explicit_pat = re.compile(r"^(?P<zone>.+?)[_-](?:f|frame|burst|b|shot)(?P<idx>\d+)$", re.IGNORECASE)
    # Pattern B: zoneNN_<digits> or zoneNN-<digits>, e.g. zone01_000.png, zone01_downtown_004.png
    zone_num_pat = re.compile(r"^(?P<zone>zone\d+(?:[_-][a-zA-Z][a-zA-Z0-9-]*)?)[_-](?P<idx>\d+)$", re.IGNORECASE)
    # Pattern C: generic <prefix>_<digits> (only promoted to burst if a prefix has >= MIN_BURST_FRAMES)
    generic_pat = re.compile(r"^(?P<zone>.+?)[_-](?P<idx>\d+)$")

    grouped: dict[str, list[tuple[int, Path]]] = {}
    unmatched: list[Path] = []
    for p in pngs:
        m = explicit_pat.match(p.stem) or zone_num_pat.match(p.stem)
        if m:
            grouped.setdefault(m.group("zone"), []).append((int(m.group("idx")), p))
        else:
            unmatched.append(p)

    # Check if unmatched files follow generic `<prefix>_<digits>` bursts.
    generic_buckets: dict[str, list[tuple[int, Path]]] = {}
    leftovers: list[Path] = []
    for p in unmatched:
        mg = generic_pat.match(p.stem)
        if mg and mg.group("zone").lower() != "zone":
            generic_buckets.setdefault(mg.group("zone"), []).append((int(mg.group("idx")), p))
        else:
            leftovers.append(p)

    for prefix, items in generic_buckets.items():
        if len(items) >= MIN_BURST_FRAMES:
            grouped.setdefault(prefix, []).extend(items)
        else:
            leftovers.extend(p for _, p in items)

    zones: dict[str, list[Path]] = {}
    for z, items in grouped.items():
        items.sort(key=lambda t: (t[0], _natural_key(t[1].name)))
        paths = [p for _, p in items]
        zones[z] = paths[:burst_size] if burst_size > 0 else paths

    for p in leftovers:
        zones[p.stem] = [p]

    return dict(sorted(zones.items(), key=lambda kv: _natural_key(kv[0])))


def load_rgb_u8(path: Path) -> np.ndarray:
    with Image.open(path) as im:
        return np.asarray(im.convert("RGB"), dtype=np.uint8)


def _tile_bounds(length: int, count: int) -> list[tuple[int, int]]:
    return [(i * length // count, (i + 1) * length // count) for i in range(count)]


def _tile_means_2d(arr: np.ndarray, rows: int = GRID_ROWS, cols: int = GRID_COLS) -> np.ndarray:
    """Compute (rows, cols) mean grid over a 2D float32 array of shape (H, W)."""
    h, w = arr.shape
    if h % rows == 0 and w % cols == 0:
        return arr.reshape(rows, h // rows, cols, w // cols).mean(axis=(1, 3), dtype=np.float64)
    out = np.empty((rows, cols), dtype=np.float64)
    yb = _tile_bounds(h, rows)
    xb = _tile_bounds(w, cols)
    for r, (y0, y1) in enumerate(yb):
        for c, (x0, x1) in enumerate(xb):
            out[r, c] = float(arr[y0:y1, x0:x1].mean())
    return out


def _rgb_to_luma(rgb: np.ndarray) -> np.ndarray:
    return (
        0.2126 * rgb[..., 0]
        + 0.7152 * rgb[..., 1]
        + 0.0722 * rgb[..., 2]
    ).astype(np.float32, copy=False)


def _sobel_magnitude(luma: np.ndarray) -> np.ndarray:
    """Pure-NumPy 3x3 Sobel gradient magnitude, padded to match (H, W)."""
    if luma.shape[0] < 3 or luma.shape[1] < 3:
        return np.zeros_like(luma, dtype=np.float32)
    gx = (
        -luma[:-2, :-2] + luma[:-2, 2:]
        - 2.0 * luma[1:-1, :-2] + 2.0 * luma[1:-1, 2:]
        - luma[2:, :-2] + luma[2:, 2:]
    )
    gy = (
        -luma[:-2, :-2] - 2.0 * luma[:-2, 1:-1] - luma[:-2, 2:]
        + luma[2:, :-2] + 2.0 * luma[2:, 1:-1] + luma[2:, 2:]
    )
    mag = np.hypot(gx, gy).astype(np.float32, copy=False)
    return np.pad(mag, 1, mode="edge")


def _tile_ssim_grid(
    y_stock: np.ndarray,
    y_cand: np.ndarray,
    rows: int = GRID_ROWS,
    cols: int = GRID_COLS,
) -> np.ndarray:
    """Compute per-tile SSIM on the (rows, cols) grid."""
    c1 = 0.01 ** 2
    c2 = 0.03 ** 2
    h, w = y_stock.shape
    if h % rows == 0 and w % cols == 0:
        th, tw = h // rows, w // cols
        a = y_stock.reshape(rows, th, cols, tw).transpose(0, 2, 1, 3).reshape(rows * cols, th * tw)
        b = y_cand.reshape(rows, th, cols, tw).transpose(0, 2, 1, 3).reshape(rows * cols, th * tw)
        ma = a.mean(axis=1, dtype=np.float64)
        mb = b.mean(axis=1, dtype=np.float64)
        da = a - ma[:, None]
        db = b - mb[:, None]
        va = (da * da).mean(axis=1, dtype=np.float64)
        vb = (db * db).mean(axis=1, dtype=np.float64)
        cov = (da * db).mean(axis=1, dtype=np.float64)
        num = (2.0 * ma * mb + c1) * (2.0 * cov + c2)
        den = (ma * ma + mb * mb + c1) * (va + vb + c2)
        return (num / den).reshape(rows, cols)

    out = np.empty((rows, cols), dtype=np.float64)
    yb = _tile_bounds(h, rows)
    xb = _tile_bounds(w, cols)
    for r, (y0, y1) in enumerate(yb):
        for c, (x0, x1) in enumerate(xb):
            a = y_stock[y0:y1, x0:x1].astype(np.float64)
            b = y_cand[y0:y1, x0:x1].astype(np.float64)
            ma, mb = a.mean(), b.mean()
            da, db = a - ma, b - mb
            va, vb = (da * da).mean(), (db * db).mean()
            cov = (da * db).mean()
            out[r, c] = ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / (
                (ma * ma + mb * mb + c1) * (va + vb + c2)
            )
    return out


def compute_burst_aba_and_median(
    frames_u8: list[np.ndarray],
) -> tuple[np.ndarray, np.ndarray, np.ndarray, dict[str, float]]:
    """From a sequence of uint8 RGB frames, compute:
      1. `median_f32`:  pixelwise temporal median in float32 [0, 1], shape (H, W, 3)
      2. `aba_map`:     combined stride-1 / stride-2 per-pixel ABA flicker energy in float32 [0, 1], shape (H, W)
      3. `aba_tiles`:   32x18 tile means of `aba_map`, shape (18, 32)
      4. `burst_stats`: dict with `stride1_mean_aba`, `stride2_mean_aba`,
                        `stride2_worst_tile_aba`, and `firefly_p999`

    Uses horizontal strip partitioning for temporal median and peak deviation so
    4K 16-frame bursts stay fast and memory-bounded.
    """
    n = len(frames_u8)
    if n == 0:
        raise ValueError("empty frame sequence")
    h, w, ch = frames_u8[0].shape
    if ch != 3:
        raise ValueError(f"expected 3-channel RGB frames, got shape {frames_u8[0].shape}")

    inv255 = np.float32(1.0 / 255.0)

    # 1a. Stride-1 ABA Temporal Flicker Energy across consecutive triplets (t-1, t, t+1).
    aba1_accum = np.zeros((h, w), dtype=np.float32)
    triplets_s1 = max(0, n - 2)
    if triplets_s1 > 0:
        prev_f = frames_u8[0].astype(np.float32) * inv255
        curr_f = frames_u8[1].astype(np.float32) * inv255
        for t in range(1, n - 1):
            next_f = frames_u8[t + 1].astype(np.float32) * inv255
            d_prev = np.abs(curr_f - prev_f)
            d_next = np.abs(curr_f - next_f)
            d_span = np.abs(next_f - prev_f)
            aba_t = np.maximum(0.0, np.minimum(d_prev, d_next) - d_span)
            aba1_accum += aba_t.mean(axis=-1, dtype=np.float32)
            prev_f = curr_f
            curr_f = next_f
        aba1_map = aba1_accum / np.float32(triplets_s1)
    else:
        aba1_map = aba1_accum

    # 1b. Stride-2 ABA Temporal Flicker Energy across (t-2, t, t+2) to catch 2-frame AABB flicker.
    aba2_accum = np.zeros((h, w), dtype=np.float32)
    triplets_s2 = max(0, n - 4)
    if triplets_s2 > 0:
        for parity in (0, 1):
            idxs = list(range(parity, n, 2))
            if len(idxs) < 3:
                continue
            prev_f = frames_u8[idxs[0]].astype(np.float32) * inv255
            curr_f = frames_u8[idxs[1]].astype(np.float32) * inv255
            for k in range(1, len(idxs) - 1):
                next_f = frames_u8[idxs[k + 1]].astype(np.float32) * inv255
                d_prev = np.abs(curr_f - prev_f)
                d_next = np.abs(curr_f - next_f)
                d_span = np.abs(next_f - prev_f)
                aba_t = np.maximum(0.0, np.minimum(d_prev, d_next) - d_span)
                aba2_accum += aba_t.mean(axis=-1, dtype=np.float32)
                prev_f = curr_f
                curr_f = next_f
        aba2_map = aba2_accum / np.float32(triplets_s2)
    else:
        aba2_map = aba2_accum

    aba_map = np.maximum(aba1_map, aba2_map)
    aba_tiles = _tile_means_2d(aba_map, GRID_ROWS, GRID_COLS)
    aba1_tiles = _tile_means_2d(aba1_map, GRID_ROWS, GRID_COLS)
    aba2_tiles = _tile_means_2d(aba2_map, GRID_ROWS, GRID_COLS)

    # 2. Pixelwise Temporal Median + pre-erasure firefly peak deviation in horizontal strips.
    median_f32 = np.empty((h, w, 3), dtype=np.float32)
    peak_dev_map = np.empty((h, w), dtype=np.float32)
    strip_h = max(1, (h + GRID_ROWS - 1) // GRID_ROWS)
    mid = n // 2
    half_inv255 = np.float32(0.5 / 255.0)
    for y0 in range(0, h, strip_h):
        y1 = min(h, y0 + strip_h)
        stack = np.stack([f[y0:y1] for f in frames_u8], axis=0)  # (N, sh, W, 3) uint8
        if n % 2 == 1:
            part = np.partition(stack, mid, axis=0)
            med_strip = part[mid].astype(np.float32) * inv255
        else:
            part = np.partition(stack, (mid - 1, mid), axis=0)
            med_strip = (
                part[mid - 1].astype(np.float32) + part[mid].astype(np.float32)
            ) * half_inv255
        median_f32[y0:y1] = med_strip
        dev_strip = np.abs(stack.astype(np.float32) * inv255 - med_strip[None, ...]).mean(
            axis=-1, dtype=np.float32
        )
        peak_dev_map[y0:y1] = dev_strip.max(axis=0)

    firefly_p999 = float(np.percentile(peak_dev_map, 99.9))
    burst_stats = {
        "stride1_mean_aba": float(aba1_tiles.mean()),
        "stride2_mean_aba": float(aba2_tiles.mean()),
        "stride2_worst_tile_aba": float(aba2_tiles.max()),
        "firefly_p999": firefly_p999,
    }
    return median_f32, aba_map, aba_tiles, burst_stats


def detect_black_tiles_8x8(
    stock_f32: np.ndarray,
    cand_f32: np.ndarray,
    y_stock: np.ndarray,
    y_cand: np.ndarray | None = None,
) -> tuple[int, np.ndarray, list[list[int]]]:
    """Detect 8x8 pixel blocks that collapsed near-black in candidate while lit in stock.

    Uses p90 < 0.025 over the block's 8x8x3 RGB values, stock_mean_y > 0.04, and
    stock_mean_y - cand_mean_y > 0.035 so fog/tonemap black-floor lifts cannot hide dead tiles.
    Returns `(count, mask_8x8_bool, sample_tile_coords_xy)`.
    """
    h, w, _ = stock_f32.shape
    bh = h // BLACK_TILE_PX
    bw = w // BLACK_TILE_PX
    if bh == 0 or bw == 0:
        return 0, np.zeros((0, 0), dtype=bool), []

    if y_cand is None:
        y_cand = _rgb_to_luma(cand_f32)

    ch = bh * BLACK_TILE_PX
    cw = bw * BLACK_TILE_PX
    n_vals = BLACK_TILE_PX * BLACK_TILE_PX * 3
    cand_flat = (
        cand_f32[:ch, :cw]
        .reshape(bh, BLACK_TILE_PX, bw, BLACK_TILE_PX, 3)
        .transpose(0, 2, 1, 3, 4)
        .reshape(bh, bw, n_vals)
    )
    pos = 0.90 * (n_vals - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    frac = np.float32(pos - lo)
    part = np.partition(cand_flat, (lo, hi), axis=-1)
    cand_p90 = part[..., lo] * (np.float32(1.0) - frac) + part[..., hi] * frac

    stock_mean_y = (
        y_stock[:ch, :cw]
        .reshape(bh, BLACK_TILE_PX, bw, BLACK_TILE_PX)
        .mean(axis=(1, 3))
    )
    cand_mean_y = (
        y_cand[:ch, :cw]
        .reshape(bh, BLACK_TILE_PX, bw, BLACK_TILE_PX)
        .mean(axis=(1, 3))
    )
    mask = (
        (cand_p90 < THRESHOLDS["black_tile_cand_p90_rgb"])
        & (stock_mean_y > THRESHOLDS["black_tile_stock_min_luma"])
        & ((stock_mean_y - cand_mean_y) > THRESHOLDS["black_tile_min_luma_drop"])
    )
    count = int(mask.sum())
    if count == 0:
        return 0, mask, []

    ys, xs = np.nonzero(mask)
    samples = [[int(x * BLACK_TILE_PX), int(y * BLACK_TILE_PX)] for y, x in zip(ys[:16], xs[:16])]
    return count, mask, samples


def detect_localized_corruption_clusters(
    ssim_grid: np.ndarray,
    mad_grid: np.ndarray,
    stock_luma_grid: np.ndarray,
) -> tuple[list[list[list[int]]], np.ndarray, list[list[int]]]:
    """Detect localized corruption using relative MAD (`mad > max(0.02, 0.35 * stock_tile_luma)`):
      1. 8-connected clusters of >= 3 tiles with `ssim < 0.45` and relative MAD exceeded.
      2. Severely corrupted tiles with `ssim < 0.30` and relative MAD exceeded (flagged when >= 2 tiles).

    Returns `(clusters_col_row, highlight_mask_bool, severe_tiles_col_row)`.
    """
    rows, cols = ssim_grid.shape
    rel_mad_thresh = np.maximum(
        THRESHOLDS["cluster_tile_min_mad_floor"],
        THRESHOLDS["cluster_tile_min_mad_rel_luma"] * stock_luma_grid,
    )
    mad_exceeded = mad_grid > rel_mad_thresh
    flagged = (ssim_grid < THRESHOLDS["cluster_tile_max_ssim"]) & mad_exceeded
    severe_flagged = (ssim_grid < THRESHOLDS["cluster_tile_severe_max_ssim"]) & mad_exceeded

    cluster_mask = np.zeros((rows, cols), dtype=bool)
    clusters_cr: list[list[list[int]]] = []

    if flagged.any():
        min_tiles = int(THRESHOLDS["cluster_min_tiles"])
        visited = np.zeros((rows, cols), dtype=bool)
        components: list[tuple[int, float, list[tuple[int, int]]]] = []

        for r in range(rows):
            for c in range(cols):
                if not flagged[r, c] or visited[r, c]:
                    continue
                stack = [(r, c)]
                visited[r, c] = True
                comp: list[tuple[int, int]] = []
                while stack:
                    cr, cc = stack.pop()
                    comp.append((cr, cc))
                    for dr in (-1, 0, 1):
                        nr = cr + dr
                        if nr < 0 or nr >= rows:
                            continue
                        for dc in (-1, 0, 1):
                            if dr == 0 and dc == 0:
                                continue
                            nc = cc + dc
                            if 0 <= nc < cols and flagged[nr, nc] and not visited[nr, nc]:
                                visited[nr, nc] = True
                                stack.append((nr, nc))
                if len(comp) >= min_tiles:
                    comp.sort()
                    mean_ssim = float(np.mean([ssim_grid[tr, tc] for tr, tc in comp]))
                    components.append((len(comp), mean_ssim, comp))

        if components:
            components.sort(key=lambda item: (-item[0], item[1], item[2][0]))
            for _size, _mean_ssim, comp in components:
                for tr, tc in comp:
                    cluster_mask[tr, tc] = True
                clusters_cr.append([[int(tc), int(tr)] for tr, tc in comp])

    severe_rc = [(int(r), int(c)) for r, c in zip(*np.nonzero(severe_flagged))]
    severe_rc.sort(key=lambda rc: (float(ssim_grid[rc[0], rc[1]]), -float(mad_grid[rc[0], rc[1]]), rc[0], rc[1]))
    severe_tiles_cr = [[int(c), int(r)] for r, c in severe_rc]
    if len(severe_rc) >= int(THRESHOLDS["cluster_severe_min_tiles"]):
        for tr, tc in severe_rc:
            cluster_mask[tr, tc] = True

    return clusters_cr, cluster_mask, severe_tiles_cr


def analyze_pixelmesh(
    stock_f32: np.ndarray,
    cand_f32: np.ndarray,
    *,
    is_burst: bool = False,
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Run full 32x18 Pixelmesh + 8x8 black-tile analysis on float32 RGB [0, 1] pair.

    Uses 2% outlier trim in stationary-camera Burst Mode and 10% trim in Single-Shot Mode.
    Returns `(metrics_dict, aux_visuals_dict)`.
    """
    y_s = _rgb_to_luma(stock_f32)
    y_c = _rgb_to_luma(cand_f32)

    # 32x18 tile SSIM
    ssim_grid = _tile_ssim_grid(y_s, y_c, GRID_ROWS, GRID_COLS)
    ssim_flat = np.sort(ssim_grid.ravel())
    n_tiles = len(ssim_flat)
    if is_burst:
        drop_n = max(1, int(round(THRESHOLDS["burst_trim_frac"] * n_tiles)))
    else:
        drop_n = int(math.floor(THRESHOLDS["single_shot_trim_frac"] * n_tiles))
    drop_n = min(drop_n, max(0, n_tiles - 1))
    keep_n = max(1, n_tiles - drop_n)
    trimmed_ssim = float(ssim_flat[drop_n:].mean())
    mean_ssim = float(ssim_flat.mean())
    p10_ssim = float(np.percentile(ssim_flat, 10))
    worst_ssim_idx = int(np.argmin(ssim_grid))
    worst_ssim_r, worst_ssim_c = divmod(worst_ssim_idx, GRID_COLS)
    worst_tile_ssim = float(ssim_grid[worst_ssim_r, worst_ssim_c])

    # 32x18 tile MAD (2% trimmed in Burst Mode, 10% trimmed in Single-Shot Mode)
    abs_diff_rgb = np.abs(cand_f32 - stock_f32)
    abs_diff_px = abs_diff_rgb.mean(axis=-1, dtype=np.float32)
    mad_grid = _tile_means_2d(abs_diff_px, GRID_ROWS, GRID_COLS)
    mad_flat = np.sort(mad_grid.ravel())
    trimmed_tile_mad = float(mad_flat[:keep_n].mean())
    trim_cutoff_mad = float(mad_flat[keep_n - 1])
    p90_tile_mad = float(np.percentile(mad_flat, 90))
    worst_mad_idx = int(np.argmax(mad_grid))
    worst_mad_r, worst_mad_c = divmod(worst_mad_idx, GRID_COLS)
    worst_tile_mad = float(mad_grid[worst_mad_r, worst_mad_c])

    # Luma & Chroma drift (trimmed across tiles, keeping lowest-MAD background tiles)
    bg_mask = mad_grid <= trim_cutoff_mad + 1e-12
    ys_tile = _tile_means_2d(y_s, GRID_ROWS, GRID_COLS)
    yc_tile = _tile_means_2d(y_c, GRID_ROWS, GRID_COLS)
    tile_luma_diff = yc_tile - ys_tile
    luma_drift = float(tile_luma_diff[bg_mask].mean()) if bg_mask.any() else float(tile_luma_diff.mean())
    abs_luma_drift = float(np.abs(tile_luma_diff[bg_mask]).mean()) if bg_mask.any() else float(np.abs(tile_luma_diff).mean())

    cb_s, cr_s = stock_f32[..., 2] - y_s, stock_f32[..., 0] - y_s
    cb_c, cr_c = cand_f32[..., 2] - y_c, cand_f32[..., 0] - y_c
    dcb = _tile_means_2d(cb_c - cb_s, GRID_ROWS, GRID_COLS)
    dcr = _tile_means_2d(cr_c - cr_s, GRID_ROWS, GRID_COLS)
    tile_chroma_drift = np.hypot(dcb, dcr)
    chroma_drift = float(tile_chroma_drift[bg_mask].mean()) if bg_mask.any() else float(tile_chroma_drift.mean())

    # Contrast ratio (global std ratio + background-tile std ratio)
    std_s = float(y_s.std(dtype=np.float64))
    std_c = float(y_c.std(dtype=np.float64))
    contrast_ratio = float(std_c / std_s) if std_s > 1e-4 else 1.0

    # Sobel sharpness ratio (median & p10 across textured background tiles + global)
    sob_s = _sobel_magnitude(y_s)
    sob_c = _sobel_magnitude(y_c)
    sob_s_tile = _tile_means_2d(sob_s, GRID_ROWS, GRID_COLS)
    sob_c_tile = _tile_means_2d(sob_c, GRID_ROWS, GRID_COLS)
    global_sobel_mean_s = float(sob_s.mean(dtype=np.float64))
    global_sobel_mean_c = float(sob_c.mean(dtype=np.float64))
    global_sobel_ratio = float(global_sobel_mean_c / global_sobel_mean_s) if global_sobel_mean_s > 1e-5 else 1.0

    tex_mask = bg_mask & (sob_s_tile > 0.02)
    if tex_mask.any():
        tile_sobel_ratios = sob_c_tile[tex_mask] / sob_s_tile[tex_mask]
        sobel_sharpness_ratio = float(np.median(tile_sobel_ratios))
        p10_sobel_sharpness_ratio = float(np.percentile(tile_sobel_ratios, 10))
    else:
        sobel_sharpness_ratio = global_sobel_ratio
        p10_sobel_sharpness_ratio = global_sobel_ratio

    # 8x8 black-tile check
    black_tiles, black_mask_8x8, black_samples = detect_black_tiles_8x8(stock_f32, cand_f32, y_s, y_c)

    # Localized corruption check (relative MAD + >=3 8-connected tiles + >=2 severe tiles)
    corrupted_clusters, corrupted_cluster_mask, severe_tiles_cr = detect_localized_corruption_clusters(
        ssim_grid, mad_grid, ys_tile
    )

    metrics = {
        "mean_ssim": round(mean_ssim, 5),
        "trimmed_ssim": round(trimmed_ssim, 5),
        "p10_ssim": round(p10_ssim, 5),
        "worst_tile_ssim": round(worst_tile_ssim, 5),
        "trimmed_tile_mad": round(trimmed_tile_mad, 5),
        "p90_tile_mad": round(p90_tile_mad, 5),
        "worst_tile_mad": round(worst_tile_mad, 5),
        "trim_drop_tiles": int(drop_n),
        "luma_drift": round(luma_drift, 5),
        "abs_luma_drift": round(abs_luma_drift, 5),
        "chroma_drift": round(chroma_drift, 5),
        "contrast_ratio": round(contrast_ratio, 4),
        "sobel_sharpness_ratio": round(sobel_sharpness_ratio, 4),
        "p10_sobel_sharpness_ratio": round(p10_sobel_sharpness_ratio, 4),
        "global_sobel_ratio": round(global_sobel_ratio, 4),
        "black_tiles": black_tiles,
        "corrupted_cluster_count": len(corrupted_clusters),
        "corrupted_cluster_max_tiles": len(corrupted_clusters[0]) if corrupted_clusters else 0,
        "severe_corrupted_tiles": len(severe_tiles_cr),
    }
    if black_samples:
        metrics["black_tile_samples_xy"] = black_samples
    if corrupted_clusters:
        metrics["corrupted_clusters_cr"] = corrupted_clusters
    if len(severe_tiles_cr) >= int(THRESHOLDS["cluster_severe_min_tiles"]):
        metrics["severe_corrupted_tiles_cr"] = severe_tiles_cr

    aux = {
        "ssim_grid": ssim_grid,
        "mad_grid": mad_grid,
        "abs_diff_px": abs_diff_px,
        "black_mask_8x8": black_mask_8x8,
        "corrupted_clusters": corrupted_clusters,
        "corrupted_cluster_mask": corrupted_cluster_mask,
        "severe_corrupted_tiles_cr": severe_tiles_cr,
        "worst_ssim_rc": (worst_ssim_r, worst_ssim_c),
        "worst_mad_rc": (worst_mad_r, worst_mad_c),
    }
    return metrics, aux


def classify_defects(
    pixelmesh: dict[str, Any],
    aba: dict[str, Any] | None,
    aux: dict[str, Any],
) -> tuple[str, list[str], dict[str, Any]]:
    """Evaluate PASS/FAIL, defect labels, and worst-tile location."""
    defects: list[str] = []
    worst_tile: dict[str, Any] | None = None

    # 1. Temporal flicker (Burst Mode)
    if aba is not None:
        c_mean = aba["mean_aba"]
        c_worst = aba["worst_tile_aba"]
        s_mean = aba["stock_mean_aba"]
        s_worst = aba["stock_worst_tile_aba"]
        ratio = aba["cand_vs_stock_ratio"]
        worst_hit = (
            c_worst >= THRESHOLDS["aba_min_worst_tile"]
            and c_worst >= s_worst * THRESHOLDS["aba_ratio_fail"] + THRESHOLDS["aba_worst_delta_floor"]
        )
        mean_hit = (
            c_mean >= THRESHOLDS["aba_min_mean"]
            and c_mean >= s_mean * THRESHOLDS["aba_ratio_fail"] + THRESHOLDS["aba_mean_delta_floor"]
            and ratio >= THRESHOLDS["aba_ratio_fail"]
        )
        if worst_hit or mean_hit:
            defects.append("temporal_flicker")
            wt = aba["worst_tile"]
            worst_tile = {
                "col": wt["col"],
                "row": wt["row"],
                "reason": "temporal_flicker",
                "worst_tile_aba": c_worst,
            }

    # 2. 8x8 Black-tile detector
    if pixelmesh["black_tiles"] > 0:
        defects.append("black_tile")
        if worst_tile is None:
            bmask = aux["black_mask_8x8"]
            bh, bw = bmask.shape
            # Find which 32x18 grid tile contains the most 8x8 black blocks.
            counts = np.zeros((GRID_ROWS, GRID_COLS), dtype=np.int32)
            ys, xs = np.nonzero(bmask)
            for by, bx in zip(ys, xs):
                tr = min(GRID_ROWS - 1, int(by * GRID_ROWS // max(1, bh)))
                tc = min(GRID_COLS - 1, int(bx * GRID_COLS // max(1, bw)))
                counts[tr, tc] += 1
            idx = int(np.argmax(counts))
            r, c = divmod(idx, GRID_COLS)
            worst_tile = {
                "col": c,
                "row": r,
                "reason": "black_tile",
                "black_tiles_in_tile": int(counts[r, c]),
            }

    # 2b. Localized corruption detector:
    #   - >= 3 8-connected tiles with ssim < 0.45 and relative MAD exceeded, OR
    #   - >= 2 severely corrupted tiles with ssim < 0.30 and relative MAD exceeded.
    has_cluster = pixelmesh.get("corrupted_cluster_count", 0) > 0
    has_severe = pixelmesh.get("severe_corrupted_tiles", 0) >= int(THRESHOLDS["cluster_severe_min_tiles"])
    if has_cluster or has_severe:
        defects.append("localized_corruption")
        if worst_tile is None:
            if has_cluster:
                top_cluster = aux["corrupted_clusters"][0]
                best_c, best_r = min(
                    top_cluster,
                    key=lambda cr_xy: (float(aux["ssim_grid"][cr_xy[1], cr_xy[0]]), -float(aux["mad_grid"][cr_xy[1], cr_xy[0]])),
                )
                worst_tile = {
                    "col": int(best_c),
                    "row": int(best_r),
                    "reason": "localized_corruption",
                    "cluster_tiles": len(top_cluster),
                    "ssim": round(float(aux["ssim_grid"][best_r, best_c]), 5),
                    "mad": round(float(aux["mad_grid"][best_r, best_c]), 5),
                }
            else:
                best_c, best_r = aux["severe_corrupted_tiles_cr"][0]
                worst_tile = {
                    "col": int(best_c),
                    "row": int(best_r),
                    "reason": "localized_corruption",
                    "severe_tiles": int(pixelmesh["severe_corrupted_tiles"]),
                    "ssim": round(float(aux["ssim_grid"][best_r, best_c]), 5),
                    "mad": round(float(aux["mad_grid"][best_r, best_c]), 5),
                }

    # 3. Fog / contrast drop
    cr = pixelmesh["contrast_ratio"]
    luma_d = pixelmesh["luma_drift"]
    t_ssim = pixelmesh["trimmed_ssim"]
    if cr < THRESHOLDS["min_contrast_ratio_hard"] or (
        cr < THRESHOLDS["min_contrast_ratio"]
        and (abs(luma_d) > 0.035 or t_ssim < 0.90)
    ):
        defects.append("fog_contrast_drop")

    # 4. Luma / chroma shift (check both signed luma_drift and abs_luma_drift)
    if (
        abs(luma_d) > THRESHOLDS["max_luma_drift"]
        or pixelmesh.get("abs_luma_drift", 0.0) > THRESHOLDS["max_abs_luma_drift"]
        or pixelmesh["chroma_drift"] > THRESHOLDS["max_chroma_drift"]
    ):
        defects.append("luma_shift")

    # 5. Sharpness loss (median & p10 tile Sobel) and upper Sobel cap (excess noise/ringing)
    if (
        pixelmesh["sobel_sharpness_ratio"] < THRESHOLDS["min_sobel_sharpness_ratio"]
        or pixelmesh.get("p10_sobel_sharpness_ratio", 1.0) < THRESHOLDS["min_sobel_p10_ratio"]
    ):
        defects.append("sharpness_loss")
    if pixelmesh["sobel_sharpness_ratio"] > THRESHOLDS["max_sobel_sharpness_ratio"]:
        defects.append("sharpness_noise")

    # 6. Overall trimmed structural parity
    if (
        t_ssim < THRESHOLDS["min_trimmed_ssim"]
        or pixelmesh["trimmed_tile_mad"] > THRESHOLDS["max_trimmed_tile_mad"]
    ):
        if not defects:
            # Classify toward closest physical cause when possible, else luma_shift if luma moved.
            if abs(luma_d) > 0.025:
                defects.append("luma_shift")
            elif cr < 0.82:
                defects.append("fog_contrast_drop")
            elif pixelmesh["sobel_sharpness_ratio"] < 0.88:
                defects.append("sharpness_loss")
            else:
                defects.append("structural_diff")

    if worst_tile is None:
        mr, mc = aux["worst_mad_rc"]
        sr, sc = aux["worst_ssim_rc"]
        # Pick worst SSIM tile if SSIM is notably degraded, else worst MAD tile.
        if pixelmesh["worst_tile_ssim"] < 0.70:
            r, c = sr, sc
            reason = "ssim"
        else:
            r, c = mr, mc
            reason = "mad"
        worst_tile = {
            "col": int(c),
            "row": int(r),
            "reason": reason,
            "ssim": round(float(aux["ssim_grid"][r, c]), 5),
            "mad": round(float(aux["mad_grid"][r, c]), 5),
        }

    status = "FAIL" if defects else "PASS"
    return status, defects, worst_tile


def _heat_colormap(norm: np.ndarray) -> np.ndarray:
    """Map [0, 1] float32 array (H, W) to uint8 RGB turbo/inferno-like heatmap."""
    x = np.clip(norm, 0.0, 1.0)
    r = np.clip(1.6 * x - 0.1, 0.0, 1.0)
    g = np.clip(2.0 * x - 0.5, 0.0, 1.0) * (1.0 - 0.4 * np.clip(x - 0.8, 0.0, 0.2) / 0.2)
    b = np.clip(0.8 - 1.6 * np.abs(x - 0.25), 0.0, 1.0) * (x > 0.02)
    # Bright white-yellow peak for extreme values (>0.85)
    hot = np.clip((x - 0.82) / 0.18, 0.0, 1.0)
    r = np.maximum(r, hot)
    g = np.maximum(g, hot)
    b = np.maximum(b, hot * 0.7)
    rgb = np.stack([r, g, b], axis=-1)
    return (np.clip(rgb, 0.0, 1.0) * 255.0 + 0.5).astype(np.uint8)


def render_diff_panel(
    out_path: Path,
    zone_name: str,
    zone_result: dict[str, Any],
    stock_f32: np.ndarray,
    cand_f32: np.ndarray,
    abs_diff_px: np.ndarray,
    aba_map: np.ndarray | None,
    black_mask_8x8: np.ndarray,
    corrupted_cluster_mask: np.ndarray | None = None,
) -> Path:
    """Render a 3-panel PNG (`Stock | Candidate | Diff or ABA Heatmap`) with red worst-tile box."""
    h, w, _ = stock_f32.shape
    max_panel_w = 960
    if w > max_panel_w:
        scale = max_panel_w / float(w)
        pw = max_panel_w
        ph = max(1, int(round(h * scale)))
    else:
        pw, ph = w, h

    def to_panel(arr_f32: np.ndarray) -> Image.Image:
        u8 = (np.clip(arr_f32, 0.0, 1.0) * 255.0 + 0.5).astype(np.uint8)
        im = Image.fromarray(u8, mode="RGB")
        if (pw, ph) != (w, h):
            im = im.resize((pw, ph), Image.Resampling.BILINEAR)
        return im

    p_stock = to_panel(stock_f32)
    p_cand = to_panel(cand_f32)

    defects = zone_result.get("defects", [])
    use_aba = aba_map is not None and (
        "temporal_flicker" in defects
        or (zone_result.get("aba") or {}).get("worst_tile_aba", 0.0) >= 0.015
    )

    if use_aba and aba_map is not None:
        heat_rgb = _heat_colormap(aba_map * 6.0)
        base_gray = (_rgb_to_luma(cand_f32) * 0.35 * 255.0).astype(np.uint8)
        base_rgb = np.stack([base_gray, base_gray, base_gray], axis=-1)
        alpha = np.clip(aba_map * 12.0, 0.0, 0.92)[..., None]
        blended = (base_rgb * (1.0 - alpha) + heat_rgb * alpha).astype(np.uint8)
        panel3_title = "ABA Flicker Heatmap (6x)"
    else:
        heat_rgb = _heat_colormap(abs_diff_px * 6.0)
        base_gray = (_rgb_to_luma(cand_f32) * 0.25 * 255.0).astype(np.uint8)
        base_rgb = np.stack([base_gray, base_gray, base_gray], axis=-1)
        alpha = np.clip(abs_diff_px * 10.0, 0.0, 0.95)[..., None]
        blended = (base_rgb * (1.0 - alpha) + heat_rgb * alpha).astype(np.uint8)
        # Highlight any 8x8 black tiles in bright magenta so they jump out immediately.
        if black_mask_8x8.size > 0 and black_mask_8x8.any():
            bh, bw = black_mask_8x8.shape
            up = np.repeat(np.repeat(black_mask_8x8, BLACK_TILE_PX, axis=0), BLACK_TILE_PX, axis=1)
            blended[: bh * BLACK_TILE_PX, : bw * BLACK_TILE_PX][up] = (255, 0, 255)
        panel3_title = "Amplified Diff (6x)"

    p_heat = Image.fromarray(blended, mode="RGB")
    if (pw, ph) != (w, h):
        p_heat = p_heat.resize((pw, ph), Image.Resampling.BILINEAR)

    header_h = 40
    gap = 4
    canvas_w = pw * 3 + gap * 2
    canvas_h = ph + header_h
    canvas = Image.new("RGB", (canvas_w, canvas_h), (18, 20, 24))
    canvas.paste(p_stock, (0, header_h))
    canvas.paste(p_cand, (pw + gap, header_h))
    canvas.paste(p_heat, (2 * (pw + gap), header_h))

    draw = ImageDraw.Draw(canvas)
    # Highlight every tile belonging to an 8-connected >=3-tile corrupted cluster in bright amber.
    if corrupted_cluster_mask is not None and corrupted_cluster_mask.size > 0 and corrupted_cluster_mask.any():
        c_rows, c_cols = np.nonzero(corrupted_cluster_mask)
        for tr_i, tc_i in zip(c_rows, c_cols):
            tr, tc = int(tr_i), int(tc_i)
            x0 = tc * pw // GRID_COLS
            x1 = max(x0 + 1, (tc + 1) * pw // GRID_COLS - 1)
            y0 = header_h + tr * ph // GRID_ROWS
            y1 = header_h + max(tr * ph // GRID_ROWS + 1, (tr + 1) * ph // GRID_ROWS - 1)
            for ox in (pw + gap, 2 * (pw + gap)):
                for pad in range(2):
                    draw.rectangle(
                        [ox + x0 - pad, y0 - pad, ox + x1 + pad, y1 + pad],
                        outline=(255, 220, 0),
                    )

    # Draw red bounding box around worst 32x18 tile on Candidate and Heatmap panels.
    wt = zone_result.get("worst_tile")
    if wt is not None:
        tc, tr = int(wt["col"]), int(wt["row"])
        x0 = tc * pw // GRID_COLS
        x1 = max(x0 + 1, (tc + 1) * pw // GRID_COLS - 1)
        y0 = header_h + tr * ph // GRID_ROWS
        y1 = header_h + max(tr * ph // GRID_ROWS + 1, (tr + 1) * ph // GRID_ROWS - 1)
        for ox in (pw + gap, 2 * (pw + gap)):
            for pad in range(3):
                draw.rectangle(
                    [ox + x0 - pad, y0 - pad, ox + x1 + pad, y1 + pad],
                    outline=(255, 32, 32),
                )

    status = zone_result["status"]
    badge_color = (235, 64, 52) if status == "FAIL" else (64, 200, 100)
    pm = zone_result["pixelmesh"]
    aba_info = zone_result.get("aba")
    aba_str = (
        f" | ABA mean={aba_info['mean_aba']:.4f} worst={aba_info['worst_tile_aba']:.4f} ratio={aba_info['cand_vs_stock_ratio']:.2f}x"
        if aba_info
        else ""
    )
    defect_str = ",".join(defects) if defects else "none"
    cluster_max = pm.get("corrupted_cluster_max_tiles", 0)
    cl_str = f" CL={cluster_max}" if cluster_max > 0 else ""
    summary_line = (
        f"{zone_name} [{status}] mode={zone_result['mode']} defects={defect_str} | "
        f"tSSIM={pm['trimmed_ssim']:.4f} tMAD={pm['trimmed_tile_mad']:.4f} "
        f"luma={pm['luma_drift']:+.4f} ctr={pm['contrast_ratio']:.3f} "
        f"sharp={pm['sobel_sharpness_ratio']:.3f} BT={pm['black_tiles']}{cl_str}{aba_str}"
    )
    draw.text((8, 4), summary_line, fill=badge_color)

    mode_tag = " (Median)" if zone_result["mode"] == "burst" else ""
    draw.text((8, 22), f"Stock{mode_tag}", fill=(210, 215, 220))
    draw.text((pw + gap + 8, 22), f"Candidate{mode_tag}", fill=(210, 215, 220))
    wt_label = f" | worst=({wt['col']},{wt['row']})" if wt else ""
    draw.text((2 * (pw + gap) + 8, 22), f"{panel3_title}{wt_label}", fill=(255, 180, 120))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(out_path, format="PNG", optimize=False)
    return out_path


def evaluate_zone(
    zone_name: str,
    stock_paths: list[Path],
    cand_paths: list[Path],
    *,
    out_diff_dir: Path | None = None,
    always_render_diff: bool = False,
) -> dict[str, Any]:
    """Analyze a single matched zone (either Burst Mode or Single-Shot Mode)."""
    is_burst = len(stock_paths) >= MIN_BURST_FRAMES and len(cand_paths) >= MIN_BURST_FRAMES
    mode = "burst" if is_burst else "single_shot"

    if is_burst:
        stock_stack = [load_rgb_u8(p) for p in stock_paths]
        stock_bg, _stock_aba_map, stock_aba_tiles, stock_burst_stats = compute_burst_aba_and_median(stock_stack)
        del stock_stack

        cand_stack = [load_rgb_u8(p) for p in cand_paths]
        cand_bg, cand_aba_map, cand_aba_tiles, cand_burst_stats = compute_burst_aba_and_median(cand_stack)
        del cand_stack

        s_mean_aba = float(stock_aba_tiles.mean())
        s_p99_aba = float(np.percentile(stock_aba_tiles, 99))
        s_worst_aba = float(stock_aba_tiles.max())

        c_mean_aba = float(cand_aba_tiles.mean())
        c_p99_aba = float(np.percentile(cand_aba_tiles, 99))
        c_worst_idx = int(np.argmax(cand_aba_tiles))
        c_worst_r, c_worst_c = divmod(c_worst_idx, GRID_COLS)
        c_worst_aba = float(cand_aba_tiles[c_worst_r, c_worst_c])

        if c_mean_aba < 1e-4 and s_mean_aba < 1e-4:
            mean_ratio = 1.0
        else:
            mean_ratio = c_mean_aba / max(s_mean_aba, 1e-4)
        if c_worst_aba < 1e-4 and s_worst_aba < 1e-4:
            worst_ratio = 1.0
        else:
            worst_ratio = c_worst_aba / max(s_worst_aba, 1e-4)

        aba_result: dict[str, Any] | None = {
            "stock_mean_aba": round(s_mean_aba, 6),
            "stock_p99_aba": round(s_p99_aba, 6),
            "stock_worst_tile_aba": round(s_worst_aba, 6),
            "mean_aba": round(c_mean_aba, 6),
            "p99_aba": round(c_p99_aba, 6),
            "worst_tile_aba": round(c_worst_aba, 6),
            "stride1_mean_aba": round(cand_burst_stats["stride1_mean_aba"], 6),
            "stride2_mean_aba": round(cand_burst_stats["stride2_mean_aba"], 6),
            "stride2_worst_tile_aba": round(cand_burst_stats["stride2_worst_tile_aba"], 6),
            "firefly_p999": round(cand_burst_stats["firefly_p999"], 6),
            "stock_firefly_p999": round(stock_burst_stats["firefly_p999"], 6),
            "worst_tile": {"col": int(c_worst_c), "row": int(c_worst_r)},
            "cand_vs_stock_ratio": round(float(mean_ratio), 4),
            "worst_tile_ratio": round(float(worst_ratio), 4),
        }
    else:
        stock_bg = load_rgb_u8(stock_paths[0]).astype(np.float32) / 255.0
        cand_bg = load_rgb_u8(cand_paths[0]).astype(np.float32) / 255.0
        cand_aba_map = None
        aba_result = None

    res_mismatch = stock_bg.shape != cand_bg.shape
    if res_mismatch:
        sh, sw, _ = stock_bg.shape
        cand_u8 = (np.clip(cand_bg, 0.0, 1.0) * 255.0 + 0.5).astype(np.uint8)
        cand_resized = Image.fromarray(cand_u8, mode="RGB").resize((sw, sh), Image.Resampling.BILINEAR)
        cand_bg = np.asarray(cand_resized, dtype=np.float32) / 255.0

    pixelmesh, aux = analyze_pixelmesh(stock_bg, cand_bg, is_burst=is_burst)
    status, defects, worst_tile = classify_defects(pixelmesh, aba_result, aux)
    if res_mismatch:
        defects.insert(0, "resolution_mismatch")
        status = "FAIL"

    zone_result: dict[str, Any] = {
        "status": status,
        "mode": mode,
        "stock_frames": len(stock_paths),
        "cand_frames": len(cand_paths),
        "resolution": [int(stock_bg.shape[1]), int(stock_bg.shape[0])],
        "defects": defects,
        "worst_tile": worst_tile,
        "pixelmesh": pixelmesh,
        "aba": aba_result,
        "diff_image": None,
    }

    if out_diff_dir is not None and (status == "FAIL" or always_render_diff):
        safe_zone = re.sub(r"[^A-Za-z0-9._-]+", "_", zone_name)
        diff_path = out_diff_dir / f"{safe_zone}_diff.png"
        render_diff_panel(
            diff_path,
            zone_name,
            zone_result,
            stock_bg,
            cand_bg,
            aux["abs_diff_px"],
            cand_aba_map,
            aux["black_mask_8x8"],
            aux["corrupted_cluster_mask"],
        )
        zone_result["diff_image"] = str(diff_path)

    return zone_result


def compare_directories(
    stock_dir: Path,
    cand_dir: Path,
    *,
    burst_size: int = 16,
    out_diff_dir: Path | None = None,
    always_render_diff: bool = False,
) -> dict[str, Any]:
    """Compare all matched zones between `stock_dir` and `cand_dir`."""
    stock_zones = discover_zones(stock_dir, burst_size=burst_size)
    cand_zones = discover_zones(cand_dir, burst_size=burst_size)

    matched, missing_in_cand, extra_in_cand = _match_zone_keys(stock_zones, cand_zones)

    zones_out: dict[str, Any] = {}
    failed_zones: list[str] = []
    all_defects: set[str] = set()
    rendered_diffs: list[str] = []
    modes_seen: set[str] = set()

    for zone_label, s_key, c_key in matched:
        zr = evaluate_zone(
            zone_label,
            stock_zones[s_key],
            cand_zones[c_key],
            out_diff_dir=out_diff_dir,
            always_render_diff=always_render_diff,
        )
        if s_key != c_key:
            zr["stock_zone_key"] = s_key
            zr["cand_zone_key"] = c_key
        zones_out[zone_label] = zr
        modes_seen.add(zr["mode"])
        if zr["status"] != "PASS":
            failed_zones.append(zone_label)
            all_defects.update(zr["defects"])
        if zr["diff_image"]:
            rendered_diffs.append(zr["diff_image"])

    overall_fail = bool(failed_zones) or bool(missing_in_cand) or (len(matched) == 0)
    if len(modes_seen) == 1:
        overall_mode = next(iter(modes_seen))
    elif len(modes_seen) > 1:
        overall_mode = "mixed"
    else:
        overall_mode = "empty"

    return {
        "schema": "lmb-visual-mesh/1",
        "status": "FAIL" if overall_fail else "PASS",
        "mode": overall_mode,
        "stock_dir": str(stock_dir),
        "cand_dir": str(cand_dir),
        "grid": {"cols": GRID_COLS, "rows": GRID_ROWS, "black_tile_px": BLACK_TILE_PX},
        "summary": {
            "zones_total": len(matched),
            "zones_passed": len(matched) - len(failed_zones),
            "zones_failed": len(failed_zones),
            "failed_zones": failed_zones,
            "defects": sorted(all_defects),
            "missing_in_cand": missing_in_cand,
            "extra_in_cand": extra_in_cand,
            "rendered_diffs": rendered_diffs,
        },
        "zones": zones_out,
    }


def _make_synthetic_bg(w: int = 320, h: int = 180) -> np.ndarray:
    """Deterministic textured RGB uint8 background with edges, sky/road gradient."""
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    r = 0.25 + 0.35 * (xx / w) + 0.12 * np.sin(xx * 0.25) * np.cos(yy * 0.20)
    g = 0.30 + 0.30 * (yy / h) + 0.10 * np.cos(xx * 0.18 + yy * 0.12)
    b = 0.45 - 0.20 * (yy / h) + 0.08 * np.sin((xx + yy) * 0.15)
    # Add crisp architectural stripes for strong Sobel texture
    r[(yy.astype(np.int32) % 16) == 0] += 0.12
    g[(xx.astype(np.int32) % 20) == 0] += 0.12
    rgb = np.stack([r, g, b], axis=-1)
    return (np.clip(rgb, 0.05, 0.95) * 255.0).astype(np.uint8)


def _save_png(arr: np.ndarray, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(arr, mode="RGB").save(path, format="PNG")


def run_self_test() -> int:
    """Run built-in verification suite covering ABA, temporal median, and single-shot checks."""
    w, h = 320, 180
    n_frames = 16
    bg = _make_synthetic_bg(w, h)
    checks: list[tuple[str, bool, str]] = []

    with tempfile.TemporaryDirectory(prefix="visual_mesh_selftest_") as tmp:
        root = Path(tmp)

        # (a) Monotonic moving rectangle -> ABA == 0.0 and PASS
        s_a = root / "case_a_stock" / "shots"
        c_a = root / "case_a_cand" / "shots"
        d_a = root / "case_a_diff"
        for t in range(n_frames):
            frame = bg.copy()
            x0 = 20 + t * 8  # width 48px, step 8px -> every pixel covered for 6 consecutive frames
            frame[70:110, x0 : x0 + 48] = (235, 220, 60)
            _save_png(frame, s_a / f"zone01_f{t:03d}.png")
            _save_png(frame, c_a / f"zone01_f{t:03d}.png")
        res_a = compare_directories(s_a.parent, c_a.parent, burst_size=n_frames, out_diff_dir=d_a)
        za = res_a["zones"]["zone01"]
        ok_a = (
            res_a["status"] == "PASS"
            and za["mode"] == "burst"
            and za["aba"]["mean_aba"] == 0.0
            and za["aba"]["p99_aba"] == 0.0
            and za["aba"]["worst_tile_aba"] == 0.0
            and za["diff_image"] is None
            and not d_a.exists()
        )
        checks.append((
            "a_monotonic_moving_rect_aba_zero",
            ok_a,
            f"status={res_a['status']} aba={za['aba']}",
        ))

        # (b) Alternating dark/light flickering rectangle -> high ABA and FAIL + diff PNG rendered
        s_b = root / "case_b_stock" / "shots"
        c_b = root / "case_b_cand" / "shots"
        d_b = root / "case_b_diff"
        for t in range(n_frames):
            _save_png(bg, s_b / f"zone01_f{t:03d}.png")
            frame = bg.copy()
            val = 30 if (t % 2 == 0) else 230
            frame[60:110, 120:190] = (val, val, val)
            _save_png(frame, c_b / f"zone01_f{t:03d}.png")
        res_b = compare_directories(s_b.parent, c_b.parent, burst_size=n_frames, out_diff_dir=d_b)
        zb = res_b["zones"]["zone01"]
        diff_exists = zb["diff_image"] is not None and Path(zb["diff_image"]).is_file()
        ok_b = (
            res_b["status"] == "FAIL"
            and "temporal_flicker" in zb["defects"]
            and zb["aba"]["worst_tile_aba"] > 0.5
            and zb["aba"]["cand_vs_stock_ratio"] > 10.0
            and diff_exists
        )
        checks.append((
            "b_alternating_flicker_fails_with_diff",
            ok_b,
            f"status={res_b['status']} defects={zb['defects']} worst_aba={zb['aba']['worst_tile_aba']} diff={diff_exists}",
        ))

        # (c) Identical frames + 1 passing car -> PASS via temporal median (car erased, ABA == 0)
        s_c = root / "case_c_stock" / "shots"
        c_c = root / "case_c_cand" / "shots"
        d_c = root / "case_c_diff"
        for t in range(n_frames):
            _save_png(bg, s_c / f"zone01_f{t:03d}.png")
            frame = bg.copy()
            # Car width 40px, moves 10px/frame -> each pixel occluded for 4 < 8 frames -> erased by median!
            x0 = 10 + t * 10
            frame[110:134, x0 : min(w, x0 + 40)] = (220, 40, 40)
            _save_png(frame, c_c / f"zone01_f{t:03d}.png")
        res_c = compare_directories(s_c.parent, c_c.parent, burst_size=n_frames, out_diff_dir=d_c)
        zc = res_c["zones"]["zone01"]
        ok_c = (
            res_c["status"] == "PASS"
            and zc["aba"]["mean_aba"] == 0.0
            and zc["pixelmesh"]["trimmed_ssim"] >= 0.9999
            and zc["pixelmesh"]["trimmed_tile_mad"] == 0.0
            and zc["pixelmesh"]["black_tiles"] == 0
            and zc["diff_image"] is None
        )
        checks.append((
            "c_passing_car_erased_by_temporal_median",
            ok_c,
            f"status={res_c['status']} aba={zc['aba']['mean_aba']} tSSIM={zc['pixelmesh']['trimmed_ssim']} tMAD={zc['pixelmesh']['trimmed_tile_mad']}",
        ))

        # (d) Single-shot 8x8 black-tile detector -> FAIL with black_tile
        s_d = root / "case_d_stock"
        c_d = root / "case_d_cand"
        d_d = root / "case_d_diff"
        _save_png(bg, s_d / "zone01.png")
        bad_bt = bg.copy()
        bad_bt[40:48, 80:88] = 0
        _save_png(bad_bt, c_d / "zone01.png")
        res_d = compare_directories(s_d, c_d, out_diff_dir=d_d)
        zd = res_d["zones"]["zone01"]
        ok_d = (
            res_d["status"] == "FAIL"
            and zd["mode"] == "single_shot"
            and "black_tile" in zd["defects"]
            and zd["pixelmesh"]["black_tiles"] == 1
            and zd["diff_image"] is not None
            and Path(zd["diff_image"]).is_file()
        )
        checks.append((
            "d_single_shot_black_tile_8x8_fails",
            ok_d,
            f"status={res_d['status']} defects={zd['defects']} black_tiles={zd['pixelmesh']['black_tiles']}",
        ))

        # (e) Single-shot with small transient actor (<3 tiles, <10% tiles) -> PASS via 10%-trimmed diff/SSIM
        s_e = root / "case_e_stock"
        c_e = root / "case_e_cand"
        _save_png(bg, s_e / "zone01.png")
        car_single = bg.copy()
        car_single[120:130, 140:160] = (230, 50, 50)  # small car (2 tiles out of 576)
        _save_png(car_single, c_e / "zone01.png")
        res_e = compare_directories(s_e, c_e)
        ze = res_e["zones"]["zone01"]
        ok_e = (
            res_e["status"] == "PASS"
            and ze["pixelmesh"]["trimmed_ssim"] >= 0.99
            and ze["pixelmesh"]["trimmed_tile_mad"] == 0.0
            and ze["pixelmesh"]["black_tiles"] == 0
            and ze["pixelmesh"]["corrupted_cluster_count"] == 0
        )
        checks.append((
            "e_single_shot_transient_actor_trimmed_pass",
            ok_e,
            f"status={res_e['status']} tSSIM={ze['pixelmesh']['trimmed_ssim']} tMAD={ze['pixelmesh']['trimmed_tile_mad']}",
        ))

        # (f) Single-shot luma_shift + fog_contrast_drop detection
        s_f = root / "case_f_stock"
        c_f = root / "case_f_cand"
        _save_png(bg, s_f / "zone01.png")
        fogged = np.clip(bg.astype(np.float32) * 0.45 + 115.0, 0, 255).astype(np.uint8)
        _save_png(fogged, c_f / "zone01.png")
        res_f = compare_directories(s_f, c_f)
        zf = res_f["zones"]["zone01"]
        ok_f = (
            res_f["status"] == "FAIL"
            and "fog_contrast_drop" in zf["defects"]
            and "luma_shift" in zf["defects"]
        )
        checks.append((
            "f_fog_contrast_drop_and_luma_shift_fail",
            ok_f,
            f"status={res_f['status']} defects={zf['defects']} ctr={zf['pixelmesh']['contrast_ratio']} luma={zf['pixelmesh']['luma_drift']}",
        ))

        # (g) 8-connected >=3-tile localized corruption cluster -> FAIL + localized_corruption + diff PNG
        s_g = root / "case_g_stock"
        c_g = root / "case_g_cand"
        d_g = root / "case_g_diff"
        _save_png(bg, s_g / "zone01.png")
        corrupt = bg.copy()
        # High-contrast corrupted patch (checkerboard 30/240 -> ssim < 0.45, mad > 0.06, black_tiles == 0)
        patch = np.full((10, 10, 3), 240, dtype=np.uint8)
        patch[::2, ::2] = 30
        patch[1::2, 1::2] = 30
        # 3 diagonally/8-connected tiles: (r=5,c=10), (r=6,c=11), (r=7,c=12), each 10x10 px
        for tr, tc in ((5, 10), (6, 11), (7, 12)):
            corrupt[tr * 10 : (tr + 1) * 10, tc * 10 : (tc + 1) * 10] = patch
        _save_png(corrupt, c_g / "zone01.png")
        res_g = compare_directories(s_g, c_g, out_diff_dir=d_g)
        zg = res_g["zones"]["zone01"]
        ok_g = (
            res_g["status"] == "FAIL"
            and "localized_corruption" in zg["defects"]
            and zg["pixelmesh"]["corrupted_cluster_count"] == 1
            and zg["pixelmesh"]["corrupted_cluster_max_tiles"] == 3
            and zg["pixelmesh"]["black_tiles"] == 0
            and zg["diff_image"] is not None
            and Path(zg["diff_image"]).is_file()
        )
        checks.append((
            "g_localized_corruption_8conn_cluster_fails_with_diff",
            ok_g,
            f"status={res_g['status']} defects={zg['defects']} clusters={zg['pixelmesh']['corrupted_cluster_count']} max={zg['pixelmesh']['corrupted_cluster_max_tiles']}",
        ))

        # (h) 2-tile severe corruption (ssim < 0.30 and relative MAD exceeded) -> FAIL;
        #     1-tile isolated severe patch (<2 tiles) -> PASS
        s_h = root / "case_h_stock"
        c_h = root / "case_h_cand"
        _save_png(bg, s_h / "zone01.png")
        two_severe = bg.copy()
        for tr, tc in ((2, 4), (6, 12)):
            two_severe[tr * 10 : (tr + 1) * 10, tc * 10 : (tc + 1) * 10] = patch
        _save_png(two_severe, c_h / "zone01.png")
        res_h = compare_directories(s_h, c_h)
        zh = res_h["zones"]["zone01"]

        c_h1 = root / "case_h1_cand"
        one_severe = bg.copy()
        one_severe[20:30, 40:50] = patch
        _save_png(one_severe, c_h1 / "zone01.png")
        res_h1 = compare_directories(s_h, c_h1)
        zh1 = res_h1["zones"]["zone01"]

        ok_h = (
            res_h["status"] == "FAIL"
            and "localized_corruption" in zh["defects"]
            and zh["pixelmesh"]["corrupted_cluster_count"] == 0
            and zh["pixelmesh"]["severe_corrupted_tiles"] == 2
            and res_h1["status"] == "PASS"
            and "localized_corruption" not in zh1["defects"]
            and zh1["pixelmesh"]["severe_corrupted_tiles"] == 1
        )
        checks.append((
            "h_two_tile_severe_corruption_fails_one_tile_passes",
            ok_h,
            f"2tile={res_h['status']}/{zh['defects']} severe={zh['pixelmesh']['severe_corrupted_tiles']} "
            f"1tile={res_h1['status']}/{zh1['pixelmesh']['severe_corrupted_tiles']}",
        ))

        # (i) Dark-zone corruption (stock luma ~0.04 collapsed near-black, caught via relative MAD)
        s_i = root / "case_i_stock"
        c_i = root / "case_i_cand"
        dark_bg = np.full((h, w, 3), 10, dtype=np.uint8)  # ~0.0392 luma (< 0.04 black-tile floor)
        yy_i, xx_i = np.mgrid[0:h, 0:w]
        dark_bg[((yy_i + xx_i) % 2) == 0] = 12
        dark_bg[((yy_i + xx_i) % 2) == 1] = 8  # textured ~0.039 luma so flat collapse drops SSIM < 0.45
        _save_png(dark_bg, s_i / "zone01.png")
        dark_corrupt = dark_bg.copy()
        # Collapse 3 connected tiles near-black (2/255 = 0.0078 -> MAD ~0.031 > max(0.02, 0.35*0.039), < old 0.06)
        for tr, tc in ((5, 10), (5, 11), (5, 12)):
            dark_corrupt[tr * 10 : (tr + 1) * 10, tc * 10 : (tc + 1) * 10] = 2
        _save_png(dark_corrupt, c_i / "zone01.png")
        res_i = compare_directories(s_i, c_i)
        zi = res_i["zones"]["zone01"]
        ok_i = (
            res_i["status"] == "FAIL"
            and "localized_corruption" in zi["defects"]
            and zi["pixelmesh"]["corrupted_cluster_count"] == 1
            and zi["pixelmesh"]["black_tiles"] == 0
        )
        checks.append((
            "i_dark_zone_corruption_caught_via_relative_mad",
            ok_i,
            f"status={res_i['status']} defects={zi['defects']} clusters={zi['pixelmesh']['corrupted_cluster_count']} bt={zi['pixelmesh']['black_tiles']}",
        ))

        # (j) AABB stride-2 flicker -> caught via stride-2 ABA -> temporal_flicker FAIL + diff PNG
        s_j = root / "case_j_stock" / "shots"
        c_j = root / "case_j_cand" / "shots"
        d_j = root / "case_j_diff"
        for t in range(n_frames):
            _save_png(bg, s_j / f"zone01_f{t:03d}.png")
            frame = bg.copy()
            val = 30 if ((t // 2) % 2 == 0) else 230  # A, A, B, B, A, A, B, B...
            frame[60:110, 120:190] = (val, val, val)
            _save_png(frame, c_j / f"zone01_f{t:03d}.png")
        res_j = compare_directories(s_j.parent, c_j.parent, burst_size=n_frames, out_diff_dir=d_j)
        zj = res_j["zones"]["zone01"]
        diff_j_exists = zj["diff_image"] is not None and Path(zj["diff_image"]).is_file()
        ok_j = (
            res_j["status"] == "FAIL"
            and "temporal_flicker" in zj["defects"]
            and zj["aba"]["stride1_mean_aba"] == 0.0
            and zj["aba"]["stride2_mean_aba"] > 0.02
            and zj["aba"]["worst_tile_aba"] > 0.5
            and zj["pixelmesh"]["trim_drop_tiles"] == 12
            and diff_j_exists
        )
        checks.append((
            "j_aabb_stride2_flicker_fails_with_temporal_flicker",
            ok_j,
            f"status={res_j['status']} defects={zj['defects']} s1={zj['aba']['stride1_mean_aba']} s2={zj['aba']['stride2_mean_aba']} worst={zj['aba']['worst_tile_aba']}",
        ))

        # (k) Cross-format canonical zone matching: zone01/zone02 <-> 01_downtown-end-day/02_night
        s_k = root / "case_k_stock" / "shots"
        c_k = root / "case_k_cand" / "shots"
        _save_png(bg, s_k / "zone01.png")
        _save_png(bg, s_k / "zone02.png")
        for t in range(n_frames):
            _save_png(bg, c_k / f"01_downtown-end-day_f{t:02d}.png")
            _save_png(bg, c_k / f"02_downtown-end-night_f{t:02d}.png")
        res_k = compare_directories(s_k.parent, c_k.parent, burst_size=n_frames)
        ok_k = (
            res_k["status"] == "PASS"
            and res_k["summary"]["zones_total"] == 2
            and res_k["summary"]["missing_in_cand"] == []
            and res_k["summary"]["extra_in_cand"] == []
            and set(res_k["zones"]) == {"01_downtown-end-day", "02_downtown-end-night"}
            and res_k["zones"]["01_downtown-end-day"]["stock_zone_key"] == "zone01"
            and res_k["zones"]["02_downtown-end-night"]["stock_zone_key"] == "zone02"
        )
        checks.append((
            "k_cross_format_zone01_to_01_name_matching",
            ok_k,
            f"status={res_k['status']} matched={list(res_k['zones'])} missing={res_k['summary']['missing_in_cand']}",
        ))

        # (l) Signed-luma cancel catch (+delta on left half, -delta on right half -> abs_luma_drift > 0.055 -> FAIL)
        s_l = root / "case_l_stock"
        c_l = root / "case_l_cand"
        mid_bg = np.clip(bg, 30, 225).astype(np.uint8)
        _save_png(mid_bg, s_l / "zone01.png")
        split_luma = mid_bg.astype(np.int16)
        split_luma[:, : w // 2] += 18   # +0.0706
        split_luma[:, w // 2 :] -= 18   # -0.0706
        _save_png(np.clip(split_luma, 0, 255).astype(np.uint8), c_l / "zone01.png")
        res_l = compare_directories(s_l, c_l)
        zl = res_l["zones"]["zone01"]
        ok_l = (
            res_l["status"] == "FAIL"
            and "luma_shift" in zl["defects"]
            and abs(zl["pixelmesh"]["luma_drift"]) < 0.005
            and zl["pixelmesh"]["abs_luma_drift"] > 0.055
        )
        checks.append((
            "l_signed_luma_cancel_caught_by_abs_luma_drift",
            ok_l,
            f"status={res_l['status']} defects={zl['defects']} luma={zl['pixelmesh']['luma_drift']} abs_luma={zl['pixelmesh']['abs_luma_drift']}",
        ))

        # (m) Burst firefly_p999 spike reporting before median erasure + 2% burst trim
        s_m = root / "case_m_stock" / "shots"
        c_m = root / "case_m_cand" / "shots"
        for t in range(n_frames):
            _save_png(bg, s_m / f"zone01_f{t:03d}.png")
            frame = bg.copy()
            if t == 5:
                # 120 bright white firefly pixels (0.21% of 320x180) on a single frame -> erased by median, seen by p99.9
                frame[10:20, 10:22] = (255, 255, 255)
            _save_png(frame, c_m / f"zone01_f{t:03d}.png")
        res_m = compare_directories(s_m.parent, c_m.parent, burst_size=n_frames)
        zm = res_m["zones"]["zone01"]
        ok_m = (
            zm["mode"] == "burst"
            and zm["pixelmesh"]["trim_drop_tiles"] == 12
            and zm["aba"]["stock_firefly_p999"] == 0.0
            and zm["aba"]["firefly_p999"] > 0.3
        )
        checks.append((
            "m_burst_firefly_p999_and_2pct_trim",
            ok_m,
            f"trim_drop={zm['pixelmesh']['trim_drop_tiles']} stock_ff={zm['aba']['stock_firefly_p999']} cand_ff={zm['aba']['firefly_p999']}",
        ))

        # (n) Sobel p10 localized blur catch (< 0.65), upper Sobel cap (> 1.35), and fog-lifted 8x8 black tile
        s_n = root / "case_n_stock"
        c_n_blur = root / "case_n_blur"
        c_n_noise = root / "case_n_noise"
        c_n_lifted_bt = root / "case_n_lifted_bt"
        _save_png(bg, s_n / "zone01.png")
        # Blur ~37.5% of image (cols 0..119) using a 9x9 box average -> median Sobel stays ~1.0, p10 drops < 0.65
        blurred = bg.astype(np.float32)
        pad_b = np.pad(blurred, ((4, 4), (4, 4), (0, 0)), mode="edge")
        acc_b = np.zeros_like(blurred)
        for dy in range(9):
            for dx in range(9):
                acc_b += pad_b[dy : dy + h, dx : dx + w]
        acc_b /= 81.0
        local_blur = bg.copy()
        local_blur[:, :120] = np.clip(acc_b[:, :120], 0, 255).astype(np.uint8)
        _save_png(local_blur, c_n_blur / "zone01.png")
        res_nb = compare_directories(s_n, c_n_blur)
        znb = res_nb["zones"]["zone01"]

        # Deterministic high-frequency grain -> Sobel median ratio > 1.35
        rng_n = np.random.default_rng(42)
        grain_delta = rng_n.integers(-18, 19, size=(h, w, 1), dtype=np.int16)
        grain = np.clip(bg.astype(np.int16) + grain_delta, 0, 255).astype(np.uint8)
        _save_png(grain, c_n_noise / "zone01.png")
        res_nn = compare_directories(s_n, c_n_noise)
        znn = res_nn["zones"]["zone01"]

        # Fog-lifted 8x8 black tile (4/255 = 0.0157 < p90 0.025, > old max 0.008) -> caught as black_tile
        lifted_bt = bg.copy()
        lifted_bt[40:48, 80:88] = 4
        _save_png(lifted_bt, c_n_lifted_bt / "zone01.png")
        res_nbt = compare_directories(s_n, c_n_lifted_bt)
        znbt = res_nbt["zones"]["zone01"]

        ok_n = (
            res_nb["status"] == "FAIL"
            and "sharpness_loss" in znb["defects"]
            and znb["pixelmesh"]["sobel_sharpness_ratio"] >= 0.80
            and znb["pixelmesh"]["p10_sobel_sharpness_ratio"] < 0.65
            and res_nn["status"] == "FAIL"
            and "sharpness_noise" in znn["defects"]
            and znn["pixelmesh"]["sobel_sharpness_ratio"] > 1.35
            and res_nbt["status"] == "FAIL"
            and "black_tile" in znbt["defects"]
            and znbt["pixelmesh"]["black_tiles"] == 1
        )
        checks.append((
            "n_sobel_p10_blur_upper_cap_and_lifted_black_tile",
            ok_n,
            f"blur={res_nb['status']}/{znb['defects']} med={znb['pixelmesh']['sobel_sharpness_ratio']} p10={znb['pixelmesh']['p10_sobel_sharpness_ratio']} | "
            f"noise={res_nn['status']}/{znn['defects']} med={znn['pixelmesh']['sobel_sharpness_ratio']} | "
            f"lifted_bt={res_nbt['status']}/{znbt['pixelmesh']['black_tiles']}",
        ))

    failed = 0
    for name, ok, detail in checks:
        tag = "PASS" if ok else "FAIL"
        print(f"[self-test] {tag} {name}: {detail}")
        if not ok:
            failed += 1
    print(f"[self-test] {len(checks) - failed}/{len(checks)} passed")
    return 0 if failed == 0 else 1


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        description="Tequila Visual Mesh QA (Burst ABA + Temporal-Median Pixelmesh + Single-Shot)"
    )
    p.add_argument("--stock-dir", type=Path, help="stock shots directory or run directory containing shots/")
    p.add_argument("--cand-dir", type=Path, help="candidate shots directory or run directory containing shots/")
    p.add_argument("--out-json", type=Path, help="output compact JSON report path")
    p.add_argument("--out-diff-dir", type=Path, default=None, help="directory for 3-panel diff PNGs (written only on FAIL or --always-render-diff)")
    p.add_argument("--burst-size", type=int, default=16, help="maximum frames per zone burst (default: 16)")
    p.add_argument("--always-render-diff", action="store_true", help="render 3-panel diff PNGs even for PASS zones")
    p.add_argument("--self-test", action="store_true", help="run built-in synthetic verification suite and exit")
    return p


def main(argv: list[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    if not args.stock_dir or not args.cand_dir or not args.out_json:
        parser.error("--stock-dir, --cand-dir, and --out-json are required unless --self-test is set")

    result = compare_directories(
        args.stock_dir,
        args.cand_dir,
        burst_size=args.burst_size,
        out_diff_dir=args.out_diff_dir,
        always_render_diff=args.always_render_diff,
    )

    args.out_json.parent.mkdir(parents=True, exist_ok=True)
    args.out_json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")

    s = result["summary"]
    print(
        f"visual_mesh: {result['status']} ({result['mode']}) "
        f"zones={s['zones_passed']}/{s['zones_total']} "
        f"defects={s['defects'] or 'none'} "
        f"diffs={len(s['rendered_diffs'])} "
        f"json={args.out_json}"
    )
    return 0 if result["status"] == "PASS" else 1


if __name__ == "__main__":
    raise SystemExit(main())
