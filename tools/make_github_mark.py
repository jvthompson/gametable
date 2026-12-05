"""Writes assets/github_mark.png: the GitHub mark (Octicons mark-github path), white on
transparent, for the Home screen GitHub button, which tints it the icon colour.

Usage: python tools/make_github_mark.py [output_path] [size]
"""
import math, re, sys
from PIL import Image, ImageDraw
PATH = "M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.06-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8z"
tokens = re.findall(r"[MCcAz]|-?(?:\d+\.?\d*|\.\d+)", PATH)
points = []; cx = cy = 0.0; i = 0; cmd = None
def cubic(p0, p1, p2, p3):
    for step in range(1, 21):
        t = step / 20; u = 1 - t
        points.append((u**3*p0[0]+3*u*u*t*p1[0]+3*u*t*t*p2[0]+t**3*p3[0], u**3*p0[1]+3*u*u*t*p1[1]+3*u*t*t*p2[1]+t**3*p3[1]))
def arc(x1, y1, r, large, sweep, x2, y2):
    # Circular arc, endpoint parameterisation (SVG F.6.5) with rx == ry.
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    r = max(r, math.hypot(dx, dy))
    factor = math.sqrt(max(0.0, (r*r - dx*dx - dy*dy) / (dx*dx + dy*dy)))
    if large == sweep: factor = -factor
    centre = (factor * dy + (x1 + x2) / 2, -factor * dx + (y1 + y2) / 2)
    a1 = math.atan2(y1 - centre[1], x1 - centre[0]); a2 = math.atan2(y2 - centre[1], x2 - centre[0])
    delta = a2 - a1
    if sweep and delta < 0: delta += 2 * math.pi
    if not sweep and delta > 0: delta -= 2 * math.pi
    for step in range(1, 61):
        a = a1 + delta * step / 60
        points.append((centre[0] + r * math.cos(a), centre[1] + r * math.sin(a)))
while i < len(tokens):
    if tokens[i] in "MCcAz": cmd = tokens[i]; i += 1
    if cmd == "z": break
    if cmd == "M":
        cx, cy = float(tokens[i]), float(tokens[i+1]); i += 2; points.append((cx, cy))
    elif cmd in "Cc":
        v = [float(t) for t in tokens[i:i+6]]; i += 6
        if cmd == "c": v = [v[k] + (cx if k % 2 == 0 else cy) for k in range(6)]
        cubic((cx, cy), (v[0], v[1]), (v[2], v[3]), (v[4], v[5])); cx, cy = v[4], v[5]
    elif cmd == "A":
        r, _, _, large, sweep, x, y = [float(t) for t in tokens[i:i+7]]; i += 7
        arc(cx, cy, r, int(large), int(sweep), x, y); cx, cy = x, y
output_path = sys.argv[1] if len(sys.argv) > 1 else "assets/github_mark.png"
size, supersample = (int(sys.argv[2]) if len(sys.argv) > 2 else 128), 8
big = size * supersample; scale = big / 16
mask = Image.new("L", (big, big), 0)
ImageDraw.Draw(mask).polygon([(x * scale, y * scale) for x, y in points], fill=255)
mask = mask.resize((size, size), Image.LANCZOS)
image = Image.new("RGBA", (size, size), (255, 255, 255, 0)); image.putalpha(mask)
image.save(output_path)
