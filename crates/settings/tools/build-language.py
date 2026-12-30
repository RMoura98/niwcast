#!/usr/bin/env python3
"""Makes ui/lang/<code>.js from Tinycast's translations (AGPL-3.0) and tools/own-words.json.

    python3 -I tools/build-language.py <tinycast folder> <niwcast source folder>...

Only wording that the given sources use is kept. Prints what has no translation yet with --missing.
"""
import json, re, sys
from pathlib import Path

CODES = ["de", "es", "fr", "ja", "ko", "pt", "ru", "zh-Hans"]
HERE = Path(__file__).resolve().parent.parent
missing = "--missing" in sys.argv
tinycast, *sources = [Path(a) for a in sys.argv[1:] if not a.startswith("--")]

def plain(text):
    return text.replace("’", "'").replace("‘", "'").replace("\u00a0", " ").replace("Tinycast", "Niwcast")

def slots(text):
    """%@, %lld and %1$@ become {0}, {1}…"""
    n = -1
    def one(m):
        nonlocal n
        n += 1
        return "{%d}" % (int(m[1]) - 1 if m[1] else n)
    return re.sub(r"%(?:(\d)\$)?(?:@|l*[du]|\.?\d*f)", one, text).replace("%%", "%")

catalog = {}
for file in tinycast.rglob("*.xcstrings"):
    if "InfoPlist" in file.name:
        continue
    for key, entry in json.loads(file.read_text("utf8"))["strings"].items():
        words = entry.get("localizations", {})
        found = [words.get(c, {}).get("stringUnit", {}).get("value") for c in CODES]
        # A Mac's keys and names would be wrong here.
        if all(found) and not re.search(r"\bMac\b|macOS|Finder|iCloud|[⌘⌥⌃]", key):
            catalog[plain(slots(key))] = [slots(v).replace("Tinycast", "Niwcast") for v in found]

used = set()
for folder in sources:
    for file in [folder] if folder.is_file() else folder.rglob("*"):
        if file.suffix not in (".js", ".html", ".rs") or {"target", "lang", "node_modules"} & set(file.parts):
            continue
        text = file.read_text("utf8", "replace")
        for m in re.finditer(r'"((?:[^"\\\n]|\\.)*)"' + r"|'((?:[^'\\\n]|\\.)*)'|`((?:[^`\\]|\\.)*)`|>([^<>\n]+)<", text):
            word = next(g for g in m.groups() if g is not None)
            word = re.sub(r"^button:", "", word.replace("\\'", "'").replace('\\"', '"').replace("\\\\", "\\"))
            count = -1
            def one(_):
                global count
                count += 1
                return "{%d}" % count
            used.add(plain(re.sub(r"\$?\{[^{}]*\}", one, word)))

own = {k.replace("’", "'"): v for k, v in json.loads((HERE / "tools/own-words.json").read_text("utf8")).items()}
for key, words in own.items():
    assert len(words) == len(CODES), key
    for w in words:
        assert set(re.findall(r"\{\d\}", w)) == set(re.findall(r"\{\d\}", key)), (key, w)
both = {**{k: v for k, v in catalog.items() if k in used}, **own}
if missing:
    print("\n".join(sorted(w for w in used if w not in both and re.match(r"[A-Z{“]", w) and re.search(r"[a-z]{2}", w))))
    sys.exit()
for i, code in enumerate(CODES):
    words = {k: v[i] for k, v in sorted(both.items()) if v[i] != k}
    body = json.dumps(words, ensure_ascii=False, indent=0, separators=(",", ":"))
    (HERE / f"ui/lang/{code}.js").write_text(
        "// Made by tools/build-language.py, mostly from Tinycast's translations (AGPL-3.0).\n"
        f"niwcast.language.add('{code}', {body});\n", "utf8")
print(len(both), "texts,", len(both) - len(own), "from Tinycast")
