"""Usage: python tools/check_previous.py /path/to/old/snap-pair/src/pair.rs"""
import pathlib
import re
import sys
src=pathlib.Path(sys.argv[1]).read_text()
names=['Idle','Left','Right','BothLeft','BothRight']
rows=re.findall(r'^    \[(\(.*)\],$',src,re.M)
table=[[(names.index(n),a) for n,a in re.findall(r'\((\w+), (\w+)\)',row)] for row in rows]
assert len(table)==5 and all(len(row)==4 for row in table)
count=0
def check(state,held,out,depth):
    global count
    if depth==0:return
    for event in range(4):
        side,up=divmod(event,2)
        keys=tuple(k for k in held if k!=side) if up else held if side in held else held+(side,)
        after,action=table[state][event]
        bits=out
        if action=='Forward':
            bits=(bits & ~(1<<side)) if up else bits|(1<<side)
        elif action=='Swap':
            old=0 if state in (1,3) else 1
            new=0 if after in (1,3) else 1
            bits &= ~(1<<old)
            assert bits==0
            bits |= 1<<new
        else: assert action=='Block'
        assert bits==(1<<keys[-1] if keys else 0)
        count+=1
        check(after,keys,bits,depth-1)
check(0,(),0,10)
print('original-table transitions checked:',count)
