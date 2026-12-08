"""Nearest-rank percentiles. A row is a stimulus, delivery ends at its last message."""
import csv, math
from collections import defaultdict
from pathlib import Path
p = Path('evidence')
groups = defaultdict(list)
with (p/'selftest.csv').open() as f:
    for row in csv.DictReader(f):
        if int(row['trial']) >= 32:
            groups[row['case'], row['step']].append(row)
with (p/'percentiles.csv').open('w', newline='') as f:
    w = csv.writer(f)
    w.writerow(['case','step','measurement_us','samples','missing','failed','p50','p95','p99','p99.9','max'])
    for (case,step), rows in groups.items():
        for key in ('delivery_us','callback_us'):
            values = sorted(float(r[key]) for r in rows if r[key])
            if not values:
                continue
            w.writerow([case,step,key,len(values),len(rows)-len(values),sum(r['ok']!='true' for r in rows),*[values[math.ceil(q*len(values))-1] for q in (.5,.95,.99,.999,1)]])
