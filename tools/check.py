"""Independent, executable specification check of the actual Rust transition tables."""
import ast
import pathlib
import random
import re

src = (pathlib.Path(__file__).resolve().parents[1] / "src/engine.rs").read_text()
def table(name):
    expr = re.search(r"pub const " + name + r":[^=]+=(.*?);\n", src, re.S).group(1)
    return ast.literal_eval(expr.strip())

transitions, physical, last, neutral = map(table, ("LAST","PHYSICAL","OUTPUT_LAST","OUTPUT_NEUTRAL"))
count = 0
def step(state, order, event, out):
    global count
    side, up = divmod(event, 2)
    if up:
        order = tuple(k for k in order if k != side)
    elif side not in order:
        order = order + (side,)
    state = transitions[state][event]
    expected = 0 if not order or (out is neutral and len(order)==2) else 1 << order[-1]
    assert out[state] == expected
    assert physical[state] == sum(1 << k for k in order)
    assert out[0] == 0 and physical[0] == 0
    count += 1
    return state, order

def walk(state, order, depth, out):
    if depth:
        for e in range(4):
            new, held = step(state,order,e,out)
            walk(new,held,depth-1,out)

for out in (last, neutral):
    walk(0,(),9,out)
print("exhaustive edges", count)
rng = random.Random(0x926f1458)
resets = 0
for out in (last, neutral):
    state, order = 0, ()
    for i in range(100000):
        if rng.randrange(83)==0:
            state, order = 0, ()
            resets += 1
        else:
            state, order = step(state,order,rng.randrange(4),out)
print("random stream steps", 200000, "reset boundaries", resets, "total tested edges", count)
