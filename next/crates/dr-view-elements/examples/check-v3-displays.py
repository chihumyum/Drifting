#!/usr/bin/env python3
"""Check the real-window coordinates saved by k4-g2-displays.json.

The scenario language's $sum accepts integers only; AX coordinates are floats.
No result JSON is committed: this checks the freshly generated bridge report.

The filled board is a section for each level, top to bottom (2026-12-05, the
author, the left-column prototype's question 6, 甲): on 「构想」's board the
two groups' heads stand one under the other, at the same indent. It checked
the board's free places (40 × 80 px apart) until then.
"""
import json
import math
import sys
from pathlib import Path


def check(path):
    report = json.loads(Path(path).read_text(encoding="utf-8"))
    assert report["pending"] == 0, report["pending"]
    assert "app app.quit: ok" in report["steps"][-1], "scenario did not finish"
    heads = []
    for key in ("boardANode", "boardBNode"):
        answer = report["saved"][key]
        assert answer["count"] == 1, (key, answer["count"])
        heads.append(answer["nodes"][0]["bounds"])
    a, b = heads
    dx = b["x"] - a["x"]
    dy = b["y"] - a["y"]
    assert math.isclose(dx, 0, abs_tol=0.5), ("the same indent", dx)
    assert b["y"] >= a["y"] + a["height"], ("one section under the other", dy)
    print(f"v3 board sections: dx={dx:.1f}, dy={dy:.1f}; passed")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: check-v3-displays.py <scenario-result.json>")
    check(sys.argv[1])
