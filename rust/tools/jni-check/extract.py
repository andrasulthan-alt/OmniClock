"""List every JNI call in droid.rs for Check.java, and check that each result is read
with the accessor its signature returns (.l() for objects, .i() for int, ...).

Usage: python extract.py ../../app/src/droid.rs calls.json
"""
import json
import re
import sys

src = open(sys.argv[1], encoding="utf-8").read()
calls = []
problems = 0
for m in re.finditer(r"\b(call|scall|new|field|sfield)!\(", src):
    kind = m.group(1)
    i, depth, in_str, args, cur = m.end(), 1, False, [], ""
    while depth:
        c = src[i]
        if in_str:
            cur += c
            if c == "\\":
                cur += src[i + 1]
                i += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
            cur += c
        elif c in "([{":
            depth += 1
            cur += c
        elif c in ")]}":
            depth -= 1
            if depth:
                cur += c
        elif c == "," and depth == 1:
            args.append(cur.strip())
            cur = ""
        else:
            cur += c
        i += 1
    if cur.strip():
        args.append(cur.strip())
    line = src[: m.start()].count("\n") + 1
    if kind in ("call", "field"):
        cls, name, sig = args[2:5]
    elif kind in ("scall", "sfield"):
        cls, name, sig = args[1:4]
    else:
        cls, sig = args[1:3]
        name = '"<init>"'
    cls, name, sig = cls.strip('"'), name.strip('"'), sig.strip('"')
    calls.append({"kind": kind, "cls": cls, "name": name, "sig": sig, "line": line})
    if kind != "new":
        ret = sig[sig.index(")") + 1 :] if sig.startswith("(") else sig
        acc = re.match(r"\s*\?\s*\.\s*(\w)\(\)", src[i : i + 16])
        want = {"L": "l", "[": "l", "I": "i", "Z": "z", "J": "j", "F": "f", "V": "v"}[ret[0]]
        if acc and acc.group(1) != want:
            print(f"line {line}: {name}{sig} is read with .{acc.group(1)}() instead of .{want}()")
            problems += 1

with open(sys.argv[2], "w", encoding="utf-8") as f:
    json.dump(calls, f, indent=1)
print(f"{len(calls)} calls, {problems} problems")
sys.exit(1 if problems else 0)
