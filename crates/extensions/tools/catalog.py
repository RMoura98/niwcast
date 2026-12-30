# Makes the store's list from a checkout of raycast/extensions: catalog.py <checkout> <commit> <out>
import json, glob, gzip, sys, os
root, commit, out = sys.argv[1:]
rows = []
for f in sorted(glob.glob(root + '/extensions/*/package.json')):
    try: d = json.load(open(f, encoding='utf-8'))
    except Exception: continue
    if 'Windows' not in (d.get('platforms') or []): continue
    commands = [c for c in d.get('commands', []) if 'Windows' in c.get('platforms', ['Windows']) and c.get('mode') != 'menu-bar']
    if not commands: continue
    rows.append({'folder': os.path.basename(os.path.dirname(f)), 'name': d['name'], 'title': d.get('title') or d['name'],
        'description': d.get('description', ''), 'author': d.get('owner') or d.get('author', ''), 'license': d.get('license', ''),
        'icon': d.get('icon', ''), 'commands': [c.get('title', c['name']) for c in commands], 'categories': d.get('categories', [])})
data = json.dumps({'commit': commit, 'extensions': rows}, ensure_ascii=False, separators=(',', ':')).encode()
with open(out, 'wb') as f: f.write(gzip.compress(data, 9, mtime=0))
from collections import Counter
print(len(rows), len(data), os.path.getsize(out), Counter(r['license'] for r in rows).most_common(8))
