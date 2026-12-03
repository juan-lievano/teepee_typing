"""Writes a copy of the kanata config in which every tap-hold letter and space
announces its press over kanata's TCP server (push-msg, named after its alias).

    python3 make_cfg.py ~/.config/kanata/kanata.kbd /tmp/test.kbd && kanata --check --cfg /tmp/test.kbd
"""
import re
import sys

src, dst = sys.argv[1:3]
text, n = re.subn(
    r"^(\s+)((?:hm|cm)\w+|spck?)(\s+)(\((?:tap-hold-tap-keys|tap-hold) .*\))\s*$",
    lambda m: f'{m[1]}{m[2]}{m[3]}(multi (push-msg "{m[2]}") {m[4]})',
    open(src).read(),
    flags=re.M,
)
open(dst, "w").write(text)
print(f"{n} keys announce their press", file=sys.stderr)
