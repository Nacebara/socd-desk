"""Reproducible ZIP metadata for a given executable and documentation."""
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
import hashlib
import re
import sys
out = Path('delivery')
out.mkdir(exist_ok=True)
signed = sys.argv[1:] == ['--signed']
manifest = Path('Cargo.toml').read_text(encoding='utf-8')
match = re.search(r'^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?)"\s*$', manifest, re.M)
if match is None:
    raise SystemExit('Missing package version in Cargo.toml')
version = match[1]
name = f"SOCD-Desk-{version}-{'signed' if signed else 'unsigned'}-Windows-x64.zip"
with ZipFile(out / name, 'w') as archive:
    for item in ('socd-desk.exe', 'README-RU.md', 'README-EN.md', 'LICENSE.txt', 'CHANGELOG.md'):
        info = ZipInfo(item)
        info.compress_type = ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        data = Path(item).read_bytes()
        if signed and item.startswith('README-'):
            data = data.decode('utf-8').replace('Эта сборка без подписи Authenticode.', 'Эта сборка подписана Authenticode.').replace('This package is unsigned.', 'This executable is Authenticode-signed.').encode()
        archive.writestr(info, data)
(out / 'SHA256SUMS.txt').write_bytes(''.join(
    f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n'
    for p in (out / name, Path('socd-desk.exe'))
).encode('ascii'))
