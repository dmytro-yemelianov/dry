# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The trial vase of stage 1 as code: a spiral bottom and one rippled, twisting wall that climbs without a seam.

    python3 conformance/stage1/vase.py > vase.json      the design, as `dry compile` takes it
"""
import json
import math

CX, CY = 100.0, 100.0  # centre
R, A, LOBES = 15.0, 1.2, 10  # mean radius, ripple amplitude, ripples per turn
H = 0.2  # layer height
W = 0.5  # bead width, for a 0.4 mm nozzle
TURNS = 100  # of the wall, so it is 20 mm high
PITCH = 0.45  # of the bottom spiral
V_FIRST, V_WALL = 1200.0, 1800.0  # mm/min
N = 120  # moves in a turn of the wall


def radius(theta, z):
    return R + A * math.sin(LOBES * theta + math.pi * z / 20.0)


def move(x, y, z):
    return {"op": "move", "x": round(x, 4), "y": round(y, 4), "z": round(z, 4)}


def design():
    ops = [{"op": "temperature", "nozzle": 215.0}, {"op": "fan", "speed": 0.0},
           {"op": "geometry", "width": W, "height": H}, {"op": "speed", "print": V_FIRST},
           {"op": "extruder", "on": False}, move(CX + 0.3, CY, 0.6),
           # Not before that move: after homing `dry compile` does not know where the head is (F111).
           {"op": "retract", "distance": 0.8, "speed": 1800.0}, move(CX + 0.3, CY, H),
           {"op": "unretract", "distance": 0.8, "speed": 1800.0}, {"op": "extruder", "on": True}]
    # The bottom: one spiral from the centre out, whose outline becomes that of the wall. It has a whole number of
    # turns, so it ends where the wall begins.
    turns, theta = round(R / PITCH), 0.0
    while theta < 2 * math.pi * turns:
        s = theta / (2 * math.pi * turns)
        r = max(0.3, s * radius(theta, H))
        ops.append(move(CX + r * math.cos(theta), CY + r * math.sin(theta), H))
        theta += min(0.5, 0.8 / r)
    ops.append(move(CX + radius(0.0, H), CY, H))
    # The wall: the bead grows over the first turn and shrinks over one more at the top, which stays at one height.
    ops += [{"op": "fan", "speed": 1.0}, {"op": "speed", "print": V_WALL}]
    for i in range(1, (TURNS + 1) * N + 1):
        t = i / N
        theta, z = 2 * math.pi * t, H + min(t, TURNS) * H
        h = max(0.02, H * min(1.0, t) if t <= TURNS else H * (TURNS + 1 - t))
        ops.append({"op": "geometry", "width": W, "height": round(h, 4)})
        ops.append(move(CX + radius(theta, z) * math.cos(theta), CY + radius(theta, z) * math.sin(theta), z))
    return [*ops, {"op": "extruder", "on": False}]


if __name__ == "__main__":
    print(json.dumps({"ops": design()}))
