#!/usr/bin/env python3
"""Compare fixed-fixture core runs; no network, no secrets, no app build."""
import json, sys
from collections import Counter

def load(path):
    d=json.load(open(path))
    return d, {t['title']['id']:t for t in d['titles']}

def stats(rows):
    flat=[r for t in rows.values() for r in t['providers']]
    return {'statuses':dict(Counter(r['status'] for r in flat)),
            'sources':sum(r['count'] for r in flat),
            'hindi_rows':sum('Hindi' in r['languages'] for r in flat),
            'known_errors':sum(bool(r.get('error')) for r in flat),
            'first_source_upper_ms':{k:t['time_to_first_source_upper_ms'] for k,t in rows.items()}}

def compare(a,b):
    d0,x=load(a);d1,y=load(b)
    assert d0['fixture']==d1['fixture'] and list(x)==list(y), 'fixture mismatch'
    print('BEFORE',json.dumps(stats(x),sort_keys=True))
    print('AFTER ',json.dumps(stats(y),sort_keys=True))
    for key in x:
        prev={r['provider']:r for r in x[key]['providers']}
        curr={r['provider']:r for r in y[key]['providers']}
        for p,r in curr.items():
            old=prev[p]
            changes=[]
            for field in ('status','count','languages','qualities','error'):
                if old[field]!=r[field]:changes.append(f'{field}:{old[field]} -> {r[field]}')
            if old['latency_ms']!=r['latency_ms']:
                changes.append(f"latency:{old['latency_ms']} -> {r['latency_ms']}ms")
            if changes: print(key,p,' | '.join(changes))
        if x[key].get('best')!=y[key].get('best'):
            print(key,'BEST',x[key].get('best'),'->',y[key].get('best'))
if __name__=='__main__':
    if len(sys.argv)!=3:raise SystemExit('usage: python scripts/source-audit-diff.py BEFORE.json AFTER.json')
    compare(*sys.argv[1:])
