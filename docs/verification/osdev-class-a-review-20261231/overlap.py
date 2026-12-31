"""Share of the 12-word sequences of each active wiki record that also occur in an excluded record.

Reads the last commit that held every record; fetch it first:
  git fetch --depth 1 origin 68a1c0f45de5e698bce5f4a9088c74c6193a70e0
Run on the main commit before this change to get overlap.txt again.
"""
import json,re,subprocess
from collections import Counter
from pathlib import Path
p='.agents/skills/os-dev/references/'
first='68a1c0f45de5e698bce5f4a9088c74c6193a70e0'
def show(f): return subprocess.run(['git','show',f'{first}:{f}'],capture_output=True).stdout
ix=json.loads(show(p+'source-index.json')); ix=ix if isinstance(ix,list) else ix['records']
vol={}
def txt(r):
    f='.agents/skills/os-dev/'+r['local_path']
    if f not in vol: vol[f]=show(f)
    return vol[f][r['start_byte']:r['start_byte']+r['length_bytes']].decode('utf8','replace')
O={r['source_id']:r for r in ix if r['source_id'][0]=='W'}
x={r['source_id'] for r in json.loads(Path(p+'exclusions.json').read_text())}
c=json.loads(Path('docs/verification/osdev-corpus-rights-20261119/classification.json').read_text())
chk=set(i for v in c['flags'].values() for i in v)-x | set(c['cc0_statement_window']['records'])
def words(s): return re.findall(r'\w+',s.lower())
K=12
sh={}
for i in x:
    if i in O and O[i]['length_bytes']>200:
        w=words(txt(O[i]))
        for k in range(len(w)-K+1): sh.setdefault(hash(tuple(w[k:k+K])),i)
allr=[]
for i,r in O.items():
    if i in x or r['kind']!='wiki': continue
    w=words(txt(r)); n=max(1,len(w)-K+1)
    if n<30: continue
    h=[sh[g] for k in range(n) if (g:=hash(tuple(w[k:k+K]))) in sh]
    if len(h)/n>.1 or i in chk and h: 
        s,m=Counter(h).most_common(1)[0]; allr.append((round(len(h)/n,2),i,r['title'],r['length_bytes'],O[s]['title'],i in chk))
for a in sorted(allr,reverse=True): print(a)
