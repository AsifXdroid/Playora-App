#!/usr/bin/env python3
"""Human-readable real-provider audit (run JSON already has redacted releases)."""
import json,sys
from collections import Counter

def print_run(path):
    run=json.load(open(path))
    print('fixture:',run['fixture'],'at epoch:',run['epoch_s'])
    for title in run['titles']:
        t=title['title']; print(f"\n{t['id']} — {t['title']} ({t['year']}) {t['media_type']} S{t['season']:02}E{t['episode']:02}")
        print(f"{'Provider':14} {'Outcome':16} {'#':>5} {'Quality':19} {'Languages':20} {'Sizes (MiB)':24} {'D/T':7} {'ms':>6} Error")
        for r in title['providers']:
            sizes=','.join(str(round(s/1048576)) for s in r['sizes_bytes'][:5])
            if len(r['sizes_bytes'])>5:sizes+=f"+{len(r['sizes_bytes'])-5}"
            print(f"{r['provider']:14} {r['status']:16} {r['count']:5} {','.join(r['qualities']):19.19} {','.join(r['languages']):20.20} {sizes:24.24} {r['direct']}/{r['torrent']:5} {r['latency_ms']:6} {r['error'] or ''}")
        b=title['best'];print('Best:',b['provider']+' · '+b['filename']+' · '+b['why'] if b else 'None (not proof of title absence if some providers failed)')
        print('First source upper bound:',title['time_to_first_source_upper_ms'],'ms')
    allrows=[r for t in run['titles'] for r in t['providers']]
    print('\nTotals:',Counter(r['status'] for r in allrows),'sources',sum(r['count'] for r in allrows))
if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('usage: python scripts/print-source-audit.py RUN.json')
    print_run(sys.argv[1])
