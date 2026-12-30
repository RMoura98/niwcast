"""Builds data/dictionary.bin from Open English WordNet's YAML sources.

  python3 -I tools/build-dictionary.py <english-wordnet>/src/yaml data/dictionary.bin

Needs PyYAML. See README.md for the format and data/NOTICE.txt for the licence.
"""
import glob, json, multiprocessing, os, struct, sys, unicodedata, zlib
import yaml

BLOCK = 48 * 1024
# "e" marks proper names.
POS = {"n": "noun", "e": "noun", "v": "verb", "a": "adjective", "s": "adjective", "r": "adverb"}


def load(path):
    with open(path, encoding="utf-8") as f:
        return os.path.basename(path), yaml.load(f, Loader=yaml.CSafeLoader)


def fold(word):
    """Must match `fold` in src/dictionary.rs."""
    plain = "".join(c for c in unicodedata.normalize("NFD", word) if not unicodedata.combining(c))
    return plain.lower()


def text(example):
    return example if isinstance(example, str) else example.get("text", "")


def main(source, out):
    entries, synsets = {}, {}
    with multiprocessing.Pool() as pool:
        for name, data in pool.imap_unordered(load, sorted(glob.glob(source + "/*.yaml"))):
            if name.startswith("entries-"):
                for word, body in data.items():
                    entries.setdefault(str(word), {}).update(body)
            elif name != "frames.yaml":
                synsets.update(data)

    owner = {s["id"]: w for w, body in entries.items() for part in body.values() for s in part.get("sense", [])}
    records, forms = [], {}
    for word, body in entries.items():
        senses, spoken = [], ""
        for part, value in body.items():
            spoken = spoken or next((p["value"] for p in value.get("pronunciation", [])), "")
            for form in value.get("form", []):
                forms.setdefault(fold(str(form)), set()).add(fold(word))
            for sense in value.get("sense", []):
                s = synsets[sense["synset"]]
                same = [str(m) for m in s.get("members", []) if str(m) != word]
                opposite = sorted({owner[a] for a in sense.get("antonym", []) if a in owner})
                senses.append([POS[part[0]], s["definition"][0], [text(e) for e in s.get("example", [])][:3], same, opposite])
        if senses:
            records.append((fold(word), word, json.dumps([word, spoken, senses], ensure_ascii=False, separators=(",", ":"))))
    records.sort()

    index, blobs, offset = [], [], 0
    lines, size, first = [], 0, None

    def flush():
        nonlocal lines, size, first, offset
        if lines:
            blob = zlib.compress("".join(lines).encode(), 9)
            index.append([first, offset, len(blob)])
            blobs.append(blob)
            offset += len(blob)
        lines, size, first = [], 0, None

    previous = None
    for key, _, record in records:
        # Entries with one key ("may", "May") stay in one block.
        if size > BLOCK and key != previous:
            flush()
        first = first if first is not None else key
        lines.append(f"{key}\t{record}\n")
        size += len(record)
        previous = key
    flush()

    known = {r[0] for r in records}
    irregular = {f: sorted(w)[0:3] for f, w in sorted(forms.items()) if f not in known}
    head = zlib.compress(json.dumps({"blocks": index, "forms": irregular}, ensure_ascii=False, separators=(",", ":")).encode(), 9)
    with open(out, "wb") as f:
        f.write(b"NWD1" + struct.pack("<I", len(head)) + head + b"".join(blobs))
    print(len(records), "words", len(irregular), "forms", len(index), "blocks", os.path.getsize(out), "bytes")


main(*sys.argv[1:])
