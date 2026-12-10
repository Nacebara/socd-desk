"""WCAG relative luminance of the actual renderer text and background tokens."""
import csv
import re
import sys
from pathlib import Path
src = Path('src/win/canvas.rs').read_text()
palette = dict(re.findall(r'pub const (\w+): u32 = 0xff([0-9a-f]{6});', src))
palette['SELECTED'] = '2a2e38'
def lum(name):
    value = palette[name]
    def linear(channel):
        return channel/12.92 if channel <= 0.04045 else ((channel+0.055)/1.055)**2.4
    return sum(k*linear(int(value[i:i+2],16)/255) for k,i in zip((.2126,.7152,.0722),(0,2,4)))
out = csv.writer(sys.stdout)
out.writerow(['text','background','ratio'])
for fg,bgs in [('INK',['ORANGE','END']),('TEXT',['BG','PANEL','RAISED','SELECTED','SELECTED_TAB']),('SECOND',['BG','PANEL','RAISED','SELECTED_TAB']),('END',['PANEL']),('ORANGE',['PANEL'])]:
    for bg in bgs:
        a,b = sorted((lum(fg),lum(bg)))
        ratio = (b+.05)/(a+.05)
        out.writerow([fg,bg,f'{ratio:.2f}'])
        assert ratio >= 4.5
