#!/usr/bin/env python3
"""Makes ui/lang/<code>.js from Tinycast's translations (AGPL-3.0) and tools/own-words.json.

    python3 -I crates/settings/tools/build-language.py <tinycast folder> [--missing]

Only wording that Niwcast's sources use is kept. With --missing it prints what has no translation yet instead, which
also lists text that no one sees, such as a test's.
"""
import json, re, sys
from pathlib import Path

CODES = ["de", "es", "fr", "ja", "ko", "pt", "ru", "zh-Hans"]
HERE = Path(__file__).resolve().parent.parent
REPO = HERE.parent.parent
missing = "--missing" in sys.argv
tinycast = Path(next(a for a in sys.argv[1:] if not a.startswith("--")))

def straight(text):
    return text.replace("’", "'").replace("‘", "'").replace("\u00a0", " ")

def plain(text):
    return straight(text).replace("Tinycast", "Niwcast")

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
        # A Mac's keys and names would be wrong here, and plural forms (%#@…@) have no place in these lists.
        if all(found) and not any("#@" in v for v in found) and not re.search(r"\bMac\b|macOS|Finder|iCloud|[⌘⌥⌃]", key):
            catalog[plain(slots(key))] = [slots(v).replace("Tinycast", "Niwcast") for v in found]

used = set()

def add(word):
    word = re.sub(r"\\u\{?([0-9a-fA-F]{4})\}?", lambda m: chr(int(m[1], 16)), word)
    word = word.replace("\\'", "'").replace('\\"', '"').replace("\\\\", "\\")
    used.update([plain(word), straight(word)])

def numbered(text):
    """`{name}` and `{}` become {0}, {1}… in the order they come."""
    count = iter(range(100))
    return re.sub(r"\{[^{}]*\}", lambda _: "{%d}" % next(count), text)

def template(text, at):
    """The JavaScript template that starts behind `at`, with {0} for each value. Returns where it ends."""
    word, count = "", 0
    while at < len(text) and text[at] != "`":
        if text.startswith("${", at):
            at, depth = at + 2, 1
            while at < len(text) and depth:
                if text[at] == "`":
                    at = template(text, at + 1)
                    continue
                if text[at] in "'\"":
                    m = re.compile(r"'(?:[^'\\\n]|\\.)*'|\"(?:[^\"\\\n]|\\.)*\"").match(text, at)
                    if m:
                        add(m[0][1:-1])
                        at = m.end()
                        continue
                depth += {"{": 1, "}": -1}.get(text[at], 0)
                at += 1
            word, count = word + "{%d}" % count, count + 1
        else:
            step = 2 if text[at] == "\\" else 1
            word, at = word + text[at:at + step], at + step
    add(word)
    return at + 1

# A Rust string may go on on the next line, behind a backslash.
STRING = r'"((?:[^"\\\n]|\\.|\\\n)*)"'
for file in [*REPO.glob("ui/**/*"), *REPO.glob("crates/*/src/**/*.rs"), *REPO.glob("src-tauri/src/**/*.rs")]:
    parts = {*file.relative_to(REPO).parts}
    if file.suffix not in (".js", ".html", ".rs") or parts & {"lang", "vendor", "extensions"}:
        continue
    text = file.read_text("utf8", "replace")
    if file.suffix == ".html":
        for m in re.finditer(STRING + r"|>([^<>]+)<", text):
            add((m[1] or m[2] or "").strip())
    elif file.suffix == ".rs":
        for m in re.finditer(STRING, text.split("#[cfg(test)]\nmod tests {")[0]):
            add(numbered(re.sub(r"\\\n\s*", "", m[1])))
    else:
        text = re.sub(r"(?m)^\s*(//|/?\*).*$|(?<=[\s;,{])// .*$", "", text)
        at = 0
        for m in iter(lambda: re.compile(STRING + r"|'((?:[^'\\\n]|\\.)*)'|`|/(?:[^/\\\n*\s]|\\.)(?:[^/\\\n]|\\.)*/[a-z]*(?=[.,;)\s])").search(text, at), None):
            at = m.end()
            if m[0] == "`":
                at = template(text, at)
            elif m[1] is not None or m[2] is not None:
                add(re.sub(r"^button:", "", m[1] or m[2] or ""))

own = {k.replace("’", "'"): v for k, v in json.loads((HERE / "tools/own-words.json").read_text("utf8")).items()}
for key, words in own.items():
    assert len(words) == len(CODES), key
    for w in words:
        assert set(re.findall(r"\{\d\}", w)) == set(re.findall(r"\{\d\}", key)), (key, w)
unused = sorted(own.keys() - used)
both = {**{k: v for k, v in catalog.items() if k in used}, **{k: v for k, v in own.items() if k in used}}
if missing:
    print("\n".join(sorted(w for w in used if w not in both and re.match(r"[A-Z0-9{“]", w) and re.search(r"[a-z]{2}", w))))
    print("\nNo longer used:", *unused, sep="\n")
    sys.exit()
for i, code in enumerate(CODES):
    words = {k: v[i] for k, v in sorted(both.items()) if v[i] != k}
    body = json.dumps(words, ensure_ascii=False, indent=0, separators=(",", ":"))
    (REPO / f"ui/lang/{code}.js").write_text(
        "// Made by crates/settings/tools/build-language.py, partly from Tinycast's translations (AGPL-3.0).\n"
        f"niwcast.language.add('{code}', {body});\n", "utf8")
print(len(both), "texts,", len(both) - len(own) + len(unused), "from Tinycast")
