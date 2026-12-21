"""Intact and damaged instrument case seen on the indicator-window side (+Y)."""
import os
import sys

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relay_kit as rk  # noqa: E402

out = sys.argv[sys.argv.index("--") + 1]
bpy.ops.wm.read_factory_settings(use_empty=True)
col = rk.kit.fresh_collection()
rk.cpu_render(32, (960, 540))
rk.sky((0.35, 0.36, 0.4), (55, 160), 3.0, (1, 0.95, 0.9), (0.3, 0.31, 0.34))
rk.kit.place("content/home_run/cases", "case_instrument", -0.3, 0, 0.25, 0, col)
rk.kit.place("content/home_run/cases", "case_instrument_damaged", 0.3, 0, 0.25, 0, col)
rk.shoot(f"{out}/cases_window_intact_vs_damaged.png", (0.0, 1.6, 0.45), (0.0, 0.0, 0.3), 45)
