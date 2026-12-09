#!/usr/bin/env python3
"""Append a sorometer JSON report to a commit history file and render a static
GitHub Pages HTML dashboard charting each call's CPU instructions and fee over
commits (one line per call, zero external JS/CDN dependencies).
"""
from __future__ import annotations

import argparse
import html
import json
from pathlib import Path
from typing import Any

PALETTE = [
    "#2563eb",
    "#dc2626",
    "#16a34a",
    "#d97706",
    "#7c3aed",
    "#0891b2",
    "#db2777",
    "#4f46e5",
]


def load_history(path: Path) -> list[dict[str, Any]]:
    if not path.exists():
        return []
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, list):
        raise ValueError(f"Expected JSON list in {path}")
    return data


def append_report(
    history: list[dict[str, Any]],
    report: dict[str, Any],
    commit: str,
    timestamp: str,
) -> list[dict[str, Any]]:
    calls: dict[str, dict[str, int]] = {}
    for m in report.get("measurements", []):
        outcome = m.get("outcome", {})
        if isinstance(outcome, dict) and outcome.get("status") != "ok":
            continue
        name = str(m["name"])
        instructions = int(m.get("resources", {}).get("instructions", 0))
        fee = int(m.get("fee", {}).get("total", 0))
        calls[name] = {"instructions": instructions, "fee": fee}

    entry = {
        "commit": commit[:12],
        "timestamp": timestamp,
        "calls": calls,
    }
    filtered = [h for h in history if h.get("commit") != entry["commit"]]
    filtered.append(entry)
    return filtered


def _render_svg_chart(
    history: list[dict[str, Any]],
    call_names: list[str],
    metric_key: str,
    title: str,
    unit: str,
) -> str:
    width, height = 820, 300
    pad_l, pad_r, pad_t, pad_b = 76, 24, 30, 44
    plot_w = width - pad_l - pad_r
    plot_h = height - pad_t - pad_b

    values: list[int] = []
    for entry in history:
        for name in call_names:
            val = entry.get("calls", {}).get(name, {}).get(metric_key)
            if val is not None:
                values.append(int(val))

    max_val = max(values) if values else 1
    if max_val <= 0:
        max_val = 1

    n = len(history)
    def x_for(idx: int) -> float:
        if n <= 1:
            return pad_l + plot_w / 2.0
        return pad_l + (plot_w * idx) / (n - 1)

    def y_for(val: int) -> float:
        return pad_t + plot_h - (plot_h * val) / max_val

    lines_svg: list[str] = []
    legend_items: list[str] = []

    # Horizontal gridlines (0%, 50%, 100%)
    for frac in (0.0, 0.5, 1.0):
        y = pad_t + plot_h * (1.0 - frac)
        label_val = int(round(max_val * frac))
        lines_svg.append(
            f'<line x1="{pad_l}" y1="{y:.1f}" x2="{width - pad_r}" y2="{y:.1f}" '
            f'stroke="#e5e7eb" stroke-width="1" />'
        )
        lines_svg.append(
            f'<text x="{pad_l - 8}" y="{y + 4:.1f}" text-anchor="end" '
            f'font-size="11" fill="#6b7280">{label_val:,}</text>'
        )

    # X-axis commit labels (first, middle, last)
    label_indices = sorted({0, n // 2, max(0, n - 1)}) if n > 0 else []
    for idx in label_indices:
        x = x_for(idx)
        commit_lbl = html.escape(str(history[idx].get("commit", ""))[:7])
        lines_svg.append(
            f'<text x="{x:.1f}" y="{height - 14}" text-anchor="middle" '
            f'font-size="11" fill="#6b7280">{commit_lbl}</text>'
        )

    # One polyline per call
    for i, name in enumerate(call_names):
        color = PALETTE[i % len(PALETTE)]
        pts: list[str] = []
        circles: list[str] = []
        for idx, entry in enumerate(history):
            c_data = entry.get("calls", {}).get(name)
            if c_data is None or metric_key not in c_data:
                continue
            x = x_for(idx)
            y = y_for(int(c_data[metric_key]))
            pts.append(f"{x:.1f},{y:.1f}")
            circles.append(
                f'<circle cx="{x:.1f}" cy="{y:.1f}" r="3.5" fill="{color}">'
                f'<title>{html.escape(name)} @ {html.escape(str(entry.get("commit", "")))}: '
                f'{int(c_data[metric_key]):,} {html.escape(unit)}</title></circle>'
            )
        if pts:
            lines_svg.append(
                f'<polyline data-call="{html.escape(name)}" fill="none" stroke="{color}" '
                f'stroke-width="2" points="{" ".join(pts)}" />'
            )
            lines_svg.extend(circles)
        legend_items.append(
            f'<span class="legend-item"><span class="swatch" style="background:{color}"></span>'
            f'{html.escape(name)}</span>'
        )

    return (
        f'<section class="card"><h2>{html.escape(title)}</h2>'
        f'<div class="legend">{"".join(legend_items)}</div>'
        f'<svg viewBox="0 0 {width} {height}" width="100%" role="img" aria-label="{html.escape(title)}">'
        f'{"".join(lines_svg)}'
        f'</svg></section>'
    )


def render_html(history: list[dict[str, Any]]) -> str:
    call_names = sorted({name for entry in history for name in entry.get("calls", {}).keys()})
    inst_chart = _render_svg_chart(history, call_names, "instructions", "CPU Instructions per Call", "instructions")
    fee_chart = _render_svg_chart(history, call_names, "fee", "Estimated Fee per Call (stroops)", "stroops")
    latest = history[-1] if history else None
    latest_note = (
        f'Latest commit: <code>{html.escape(str(latest["commit"]))}</code> '
        f'({html.escape(str(latest["timestamp"]))}) — {len(history)} snapshot(s) recorded.'
        if latest
        else "No measurements recorded yet."
    )
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>sorometer — Cost History</title>
  <style>
    body {{ font-family: system-ui, -apple-system, sans-serif; max-width: 900px; margin: 2rem auto; padding: 0 1rem; color: #111827; background: #f9fafb; }}
    h1 {{ margin-bottom: 0.25rem; }}
    .meta {{ color: #4b5563; margin-bottom: 1.5rem; }}
    .card {{ background: #fff; border: 1px solid #e5e7eb; border-radius: 8px; padding: 1rem 1.25rem; margin-bottom: 1.5rem; }}
    .legend {{ display: flex; flex-wrap: wrap; gap: 0.75rem; margin-bottom: 0.5rem; font-size: 0.875rem; }}
    .legend-item {{ display: inline-flex; align-items: center; gap: 0.35rem; }}
    .swatch {{ width: 10px; height: 10px; border-radius: 2px; display: inline-block; }}
  </style>
</head>
<body>
  <h1>sorometer Cost History</h1>
  <p class="meta">{latest_note}</p>
  {inst_chart}
  {fee_chart}
</body>
</html>
"""


def main() -> None:
    parser = argparse.ArgumentParser(description="Update sorometer cost history and render HTML page.")
    parser.add_argument("--report", required=True, type=Path, help="Path to sorometer JSON report")
    parser.add_argument("--history", required=True, type=Path, help="Path to history.json")
    parser.add_argument("--out-html", required=True, type=Path, help="Path to output index.html")
    parser.add_argument("--commit", required=True, help="Git commit SHA")
    parser.add_argument("--timestamp", required=True, help="ISO-8601 UTC timestamp")
    args = parser.parse_args()

    history = load_history(args.history)
    report = json.loads(args.report.read_text(encoding="utf-8"))
    updated = append_report(history, report, args.commit, args.timestamp)

    args.history.parent.mkdir(parents=True, exist_ok=True)
    args.history.write_text(json.dumps(updated, indent=2) + "\n", encoding="utf-8")

    args.out_html.parent.mkdir(parents=True, exist_ok=True)
    args.out_html.write_text(render_html(updated), encoding="utf-8")


if __name__ == "__main__":
    main()
